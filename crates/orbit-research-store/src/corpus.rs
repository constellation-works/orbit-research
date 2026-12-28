//! The corpus on disk: finding, reading and checking its Markdown records.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::record::{kebab, parse, parse_record_name};
use crate::validation::{Contract, validate_readable};
use crate::{Error, Result, git};

pub use orbit_research_common::{CorpusIssue, Record, Snapshot};

/// A record's location in an owner directory, named but not yet read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecordEntry {
    pub(crate) id: String,
    pub(crate) kind: String,
    pub(crate) slug: String,
    /// Corpus-relative `/` path of the record's Markdown file.
    pub(crate) path: String,
}

/// The outcome of reading every record without stopping at the first problem.
struct LenientRead {
    records: BTreeMap<String, Record>,
    issues: Vec<CorpusIssue>,
    /// Ids of records that could not be read at all.
    unreadable: BTreeSet<String>,
    /// Ids of records in `records` that break the owner schema.
    flawed: BTreeSet<String>,
}

/// An open corpus: its root directory and the owner schema it is held to.
pub struct Corpus {
    root: PathBuf,
    pub(crate) contract: Contract,
    /// How long a write or request-log open through this corpus waits for its lock.
    pub(crate) lock_deadline: std::time::Duration,
}

impl Corpus {
    /// Open the selected corpus, refusing symlinked schema files or ancestors.
    pub fn open(root: &Path) -> Result<Self> {
        let requested_root = root.to_owned();
        let root = root.canonicalize().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::Invalid(format!(
                    "No research corpus at {path}: the path does not exist. Create one with `orbit-research workspace init {path}`",
                    path = requested_root.display()
                ))
            } else {
                Error::Invalid(format!(
                    "Unable to access corpus path {}: {error}",
                    requested_root.display()
                ))
            }
        })?;
        let schema_path = root.join("_scripts/schema.json");
        let schema_bytes = safe_path(&root, Path::new("_scripts/schema.json"))
            .and_then(|path| Ok(read_regular(&path)?))
            .map_err(|error| match error {
                Error::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Error::Invalid(format!(
                        "No research corpus at {}: {} is missing. To start one, run `orbit-research workspace init {}` (it needs a new or empty directory)",
                        root.display(),
                        schema_path.display(),
                        root.display()
                    ))
                }
                Error::Io(error) => Error::Invalid(format!(
                    "Unable to read the corpus contract at {}: {error}",
                    schema_path.display()
                )),
                error => error,
            })?;
        let contract = Contract::from_bytes(&schema_bytes)
            .map_err(|error| in_file(error, &schema_path.display().to_string()))?;
        let corpus = Self {
            root,
            contract,
            lock_deadline: crate::writer::LOCK_DEADLINE,
        };
        corpus.ensure_repository()?;
        Ok(corpus)
    }

    /// The owner schema the records are checked against.
    pub fn schema(&self) -> &Value {
        &self.contract.schema
    }

    /// The checkout directory of the corpus.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Validated working-tree view. `revision` is its base HEAD, not a content promise.
    pub fn snapshot(&self) -> Result<Snapshot> {
        let revision = self.head_commit()?;
        self.read_snapshot(&self.contract, &revision, None)
    }

    /// Immutable records and owner schema from one pinned commit, for work plans.
    pub fn committed_snapshot(&self) -> Result<Snapshot> {
        git::read::with_head(self.root(), |committed| {
            let bytes = committed.bytes("_scripts/schema.json")?;
            let label = format!("_scripts/schema.json at {}", committed.revision());
            let contract = Contract::from_bytes(&bytes).map_err(|error| in_file(error, &label))?;
            if contract.schema == self.contract.schema {
                self.read_snapshot(&self.contract, committed.revision(), Some(&committed))
            } else {
                self.read_snapshot(&contract, committed.revision(), Some(&committed))
            }
        })
    }

    /// The owner schema and records at `revision`, with a corpus view that
    /// applies that schema to this checkout's files. The delivery gate reads
    /// its rules and its baseline from here, never from the working tree.
    pub(crate) fn pinned(&self, revision: &str) -> Result<(Self, Snapshot)> {
        git::read::with_commit(self.root(), revision, |committed| {
            let bytes = committed.bytes("_scripts/schema.json")?;
            let label = format!("_scripts/schema.json at {}", committed.revision());
            let contract = Contract::from_bytes(&bytes).map_err(|error| in_file(error, &label))?;
            let snapshot = self.read_snapshot(&contract, committed.revision(), Some(&committed))?;
            Ok((
                Self {
                    root: self.root.clone(),
                    contract,
                    lock_deadline: self.lock_deadline,
                },
                snapshot,
            ))
        })
    }

    /// Every file path in HEAD's tree, for checks about what a commit holds
    /// beyond its records (for example a contribution's findings).
    pub fn committed_paths(&self) -> Result<Vec<String>> {
        git::read::with_head(self.root(), |committed| committed.paths())
    }

    /// Every record entry named in the owner directories (working tree, or the
    /// `committed` paths of one revision), without reading its contents, plus
    /// one issue for each name that starts with the kind letter and a digit
    /// but is not a record name and for each missing owner directory; any
    /// other name is not a record and is ignored. The well-named entries come
    /// back beside the issues so a caller can report them and keep going; an
    /// `Err` is only a scan that itself failed.
    pub(crate) fn record_entries(
        &self,
        contract: &Contract,
        committed: Option<&[String]>,
    ) -> Result<(Vec<RecordEntry>, Vec<CorpusIssue>)> {
        let (entries, issues, _) = self.scan_entries(contract, committed)?;
        Ok((entries, issues))
    }

    /// Parse and schema-check every record, without whole-corpus graph checks.
    /// Every unreadable record is reported together, not just the first.
    pub(crate) fn read_records(
        &self,
        contract: &Contract,
        committed: Option<&git::read::CommittedView<'_>>,
    ) -> Result<BTreeMap<String, Record>> {
        let read = self.read_records_lenient(contract, committed, None)?;
        if read.issues.is_empty() {
            Ok(read.records)
        } else {
            Err(Error::Corpus(read.issues))
        }
    }

    /// Working-tree records for an acceptance scope check.
    ///
    /// `pinned` replaces the working copy at its path without reading it: a
    /// missing, invalid or symlinked working copy of that one file is not an
    /// issue, because the caller already checked those bytes. A duplicate id
    /// is still reported, and every other record is still read from the
    /// working tree.
    pub(crate) fn read_records_pinning(
        &self,
        contract: &Contract,
        pinned: &Record,
    ) -> Result<BTreeMap<String, Record>> {
        let read = self.read_records_lenient(contract, None, Some(pinned))?;
        if read.issues.is_empty() {
            Ok(read.records)
        } else {
            Err(Error::Corpus(read.issues))
        }
    }

    /// One record from its bytes: frontmatter, owner schema, ID and frozen slug.
    pub(crate) fn decode_record(
        &self,
        contract: &Contract,
        entry: &RecordEntry,
        bytes: &[u8],
    ) -> Result<Record> {
        let problem = |field: Option<&str>, message: String| {
            Error::Corpus(vec![CorpusIssue {
                path: entry.path.clone(),
                field: field.map(str::to_owned),
                message,
            }])
        };
        let text = std::str::from_utf8(bytes)
            .map_err(|_| problem(None, "the file is not valid UTF-8 text".into()))?;
        let (metadata, body) = parse(&entry.path, text)?;
        contract.validate(&metadata, &entry.path, &entry.kind)?;
        let id = metadata["id"]
            .as_str()
            .ok_or_else(|| problem(Some("id"), "required field is missing".into()))?
            .to_owned();
        if id != entry.id {
            return Err(problem(
                Some("id"),
                format!(
                    "the id is {id} but the file name says {}; make them agree",
                    entry.id
                ),
            ));
        }
        if let Some(declared) = metadata["slug"]
            .as_str()
            .filter(|declared| *declared != entry.slug)
        {
            return Err(problem(
                Some("slug"),
                format!(
                    "the slug is \"{declared}\" but the path uses \"{}\"; the slug is frozen when the record is created, so change the field to match the path",
                    entry.slug
                ),
            ));
        }
        if metadata["slug"].is_null()
            && let Some(title) = metadata["title"].as_str()
            && kebab(title) != entry.slug
        {
            return Err(problem(
                Some("title"),
                format!(
                    "the title gives the path slug \"{}\" but the path uses \"{}\"; keep the path and add `slug: {}` to the frontmatter (the slug is frozen when the record is created)",
                    kebab(title),
                    entry.slug,
                    entry.slug
                ),
            ));
        }
        Ok(Record {
            id,
            kind: entry.kind.clone(),
            path: entry.path.clone(),
            metadata,
            body,
            content_sha256: format!("{:x}", Sha256::digest(bytes)),
            git_blob: self.hash_bytes(bytes)?,
        })
    }

    /// Working-tree bytes at a corpus-relative `/` path, refusing traversal and symlinks.
    pub(crate) fn working_bytes(&self, path: &str) -> Result<Vec<u8>> {
        Ok(read_regular(&self.safe_path(Path::new(path))?)?)
    }

    pub(crate) fn safe_path(&self, relative: &Path) -> Result<PathBuf> {
        safe_path(&self.root, relative)
    }

    fn read_snapshot(
        &self,
        contract: &Contract,
        revision: &str,
        committed: Option<&git::read::CommittedView<'_>>,
    ) -> Result<Snapshot> {
        // Whole-corpus rules run over the records that did read, so a reference
        // or numbering problem is reported in the same pass as record problems.
        let LenientRead {
            records,
            mut issues,
            unreadable,
            flawed,
        } = self.read_records_lenient(contract, committed, None)?;
        if let Err(Error::Corpus(more)) = validate_readable(&records, &unreadable, &flawed) {
            issues.extend(more);
        }
        if !issues.is_empty() {
            return Err(Error::Corpus(issues));
        }
        let tags = records
            .values()
            .flat_map(|record| {
                record.metadata["tags"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        Ok(Snapshot {
            revision: revision.to_owned(),
            records: records.into_values().collect(),
            tags,
        })
    }

    /// The well-named entries, plus one issue for each record candidate whose
    /// name is not a record name or each owner directory that is missing, and the ids such
    /// badly named entries start with (they exist, but cannot be read).
    fn scan_entries(
        &self,
        contract: &Contract,
        committed: Option<&[String]>,
    ) -> Result<(Vec<RecordEntry>, Vec<CorpusIssue>, BTreeSet<String>)> {
        let mut entries = Vec::new();
        let mut issues = Vec::new();
        let mut misnamed = BTreeSet::new();
        let kinds = contract.schema["x-observatory"]["kinds"]
            .as_object()
            .ok_or_else(|| Error::Invalid("Missing record kinds".into()))?;
        for (kind, spec) in kinds {
            let directory = spec["directory"]
                .as_str()
                .ok_or_else(|| Error::Invalid("Missing record directory".into()))?;
            let names: BTreeSet<String> = if let Some(paths) = committed {
                paths
                    .iter()
                    .filter_map(|path| path.strip_prefix(&format!("{directory}/")))
                    .filter_map(|path| path.split('/').next())
                    .map(str::to_owned)
                    .collect()
            } else {
                let listing = self
                    .safe_path(Path::new(directory))
                    .and_then(|path| Ok(fs::read_dir(path)?));
                match listing {
                    Ok(listing) => listing
                        .map(|entry| {
                            entry.map(|entry| entry.file_name().to_string_lossy().into_owned())
                        })
                        .collect::<std::io::Result<_>>()?,
                    Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                        issues.push(CorpusIssue {
                            path: format!("{directory}/"),
                            field: None,
                            message: "the directory is missing; create it (an empty directory \
                                holding a .gitkeep file is enough)"
                                .into(),
                        });
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            };
            for name in names {
                // Only a name that looks like a record (its kind letter and a
                // digit) is a candidate, so an index file such as `README.md`
                // is ignored while a mistyped record name stays an error.
                let candidate = name.strip_prefix(kind.as_str()).is_some_and(|rest| {
                    rest.starts_with(|character: char| character.is_ascii_digit())
                });
                if !candidate {
                    continue;
                }
                let layout_is_directory = spec["layout"] == "directory";
                let (id, slug) = match parse_record_name(kind, &name, layout_is_directory) {
                    Ok(parsed) => parsed,
                    Err(message) => {
                        issues.push(CorpusIssue {
                            path: format!("{directory}/{name}"),
                            field: None,
                            message,
                        });
                        if let Some(id) = name.get(..4).filter(|id| {
                            id.starts_with(kind.as_str())
                                && id[1..].bytes().all(|byte| byte.is_ascii_digit())
                        }) {
                            misnamed.insert(id.to_owned());
                        }
                        continue;
                    }
                };
                let relative = if layout_is_directory {
                    Path::new(directory).join(&name).join("README.md")
                } else {
                    Path::new(directory).join(&name)
                };
                let path = relative
                    .components()
                    .map(|component| component.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                entries.push(RecordEntry {
                    id,
                    kind: kind.clone(),
                    slug,
                    path,
                });
            }
        }
        Ok((entries, issues, misnamed))
    }

    /// Read every record, keeping what could be read when some cannot. A record
    /// whose frontmatter parses but breaks the contract still appears among the
    /// records (and in `flawed`), so its references are checked with the rest;
    /// no caller may use such a record once any problem is returned. When
    /// `pinned` is given, the entry at its path contributes that record
    /// without the working copy being read or decoded; the duplicate-id
    /// check runs against it as against any other record.
    fn read_records_lenient(
        &self,
        contract: &Contract,
        committed: Option<&git::read::CommittedView<'_>>,
        pinned: Option<&Record>,
    ) -> Result<LenientRead> {
        let mut flawed = BTreeSet::new();
        let mut records = BTreeMap::new();
        let mut pinned_substituted = false;
        let paths = committed.map(|view| view.paths()).transpose()?;
        let (entries, mut issues, mut unreadable) =
            self.scan_entries(contract, paths.as_deref())?;
        for entry in entries {
            if let Some(pinned) = pinned.filter(|pinned| pinned.path == entry.path) {
                pinned_substituted = true;
                if let Some(first) = records
                    .get(&pinned.id)
                    .map(|first: &Record| first.path.clone())
                {
                    issues.push(CorpusIssue {
                        path: entry.path,
                        field: Some("id".into()),
                        message: format!(
                            "{} is already used by {first}; ids must be unique",
                            entry.id
                        ),
                    });
                    continue;
                }
                records.insert(pinned.id.clone(), pinned.clone());
                continue;
            }
            let bytes = if let Some(view) = committed {
                view.bytes(&entry.path)?
            } else {
                match self.working_bytes(&entry.path) {
                    Ok(bytes) => bytes,
                    // A result directory without its README, or a plain file
                    // named like one, is one damaged record, not an unreadable
                    // corpus: name it and keep reading the rest.
                    Err(Error::Io(error)) => {
                        issues.push(CorpusIssue {
                            path: entry.path.clone(),
                            field: None,
                            message: unreadable_file(&entry, &error),
                        });
                        unreadable.insert(entry.id);
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            };
            let record = match self.decode_record(contract, &entry, &bytes) {
                Ok(record) => record,
                Err(Error::Corpus(found)) => {
                    issues.extend(found);
                    match partial_record(&entry, &bytes) {
                        Some(partial) if !records.contains_key(&entry.id) => {
                            flawed.insert(entry.id.clone());
                            records.insert(entry.id.clone(), partial);
                        }
                        _ => {
                            unreadable.insert(entry.id);
                        }
                    }
                    continue;
                }
                Err(error) => return Err(error),
            };
            if let Some(first) = records
                .get(&record.id)
                .map(|first: &Record| first.path.clone())
            {
                issues.push(CorpusIssue {
                    path: entry.path,
                    field: Some("id".into()),
                    message: format!(
                        "{} is already used by {first}; ids must be unique",
                        entry.id
                    ),
                });
                continue;
            }
            records.insert(record.id.clone(), record);
        }
        // The scan never named `pinned.path` (for example its directory is
        // gone): substitute it here, under the same duplicate-id check,
        // rather than overwriting a colliding record.
        if let Some(pinned) = pinned.filter(|_| !pinned_substituted) {
            match records.get(&pinned.id) {
                Some(first) => issues.push(CorpusIssue {
                    path: pinned.path.clone(),
                    field: Some("id".into()),
                    message: format!(
                        "{} is already used by {}; ids must be unique",
                        pinned.id, first.path
                    ),
                }),
                None => {
                    records.insert(pinned.id.clone(), pinned.clone());
                }
            }
        }
        Ok(LenientRead {
            records,
            issues,
            unreadable,
            flawed,
        })
    }
}

/// Why a record file named by its directory entry could not be read.
fn unreadable_file(entry: &RecordEntry, error: &std::io::Error) -> String {
    let holder = entry.path.strip_suffix("/README.md");
    match (error.kind(), holder) {
        (std::io::ErrorKind::NotFound, Some(directory)) => format!(
            "the file is missing; `{directory}/` needs its README.md. Restore it, or remove the directory if {} was never written",
            entry.id
        ),
        (std::io::ErrorKind::NotADirectory, Some(directory)) => {
            format!("`{directory}` is a file; a research record is a directory holding README.md")
        }
        _ => format!("the file cannot be read: {error}"),
    }
}

/// What a record that breaks the contract still says: its parsed frontmatter and
/// body, so the references it makes can be checked. `None` when it does not parse.
fn partial_record(entry: &RecordEntry, bytes: &[u8]) -> Option<Record> {
    let (metadata, body) = parse(&entry.path, std::str::from_utf8(bytes).ok()?).ok()?;
    Some(Record {
        id: entry.id.clone(),
        kind: entry.kind.clone(),
        path: entry.path.clone(),
        metadata,
        body,
        content_sha256: String::new(),
        git_blob: String::new(),
    })
}

/// A contract problem tied to the file it came from, so the reader knows which
/// file to fix. Other errors (for example I/O) already carry their own context.
fn in_file(error: Error, file: &str) -> Error {
    match error {
        Error::Invalid(message) => Error::Invalid(format!("{file}: {message}")),
        error => error,
    }
}

/// Resolve working-tree paths before a contract exists as well as after opening.
fn safe_path(root: &Path, relative: &Path) -> Result<PathBuf> {
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err(Error::Invalid(
            "Corpus path must be relative without traversal".into(),
        ));
    }
    let mut path = root.to_owned();
    for component in relative.components() {
        path.push(component);
        if fs::symlink_metadata(&path)?.file_type().is_symlink() {
            return Err(Error::Invalid(format!(
                "Corpus symlink refused: {}",
                relative.display()
            )));
        }
    }
    Ok(path)
}

/// Open the final component without following links and verify the descriptor.
pub(crate) fn open_regular(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "symlink refused",
        ));
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "regular file required",
        ));
    }
    Ok(file)
}

pub(crate) fn read_regular(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    open_regular(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

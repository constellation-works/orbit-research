//! Delivery gate: validate one research record at a checkout path before a run
//! commits it. Everything here reads in-process (no Git or clock subprocess),
//! so the sandboxed plugin can run it; nothing here writes.

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::corpus::{Corpus, Record, RecordEntry, Snapshot, read_regular};
use crate::validation::validate_records;
use crate::worktree::binding_path;
use crate::{Error, Result, edit, git, record};

/// Why a delivered research record fails the gate. Serialized as the plugin
/// error code, so each variant is a stable wire name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// No research record to check: no `research_id` and no worktree binding,
    /// or the named id is not an R at the delivery's base.
    ResearchUnbound,
    /// The record does not parse or fails the owner schema, ID or slug rules.
    RecordInvalid,
    /// A required README section is absent or out of order.
    SectionMissing,
    /// A required README section is empty or still holds the stub's text.
    SectionPlaceholder,
    /// `orbit.task` does not name the run's task.
    OrbitTaskMismatch,
    /// `orbit.run` does not name the run.
    OrbitRunMismatch,
    /// `data/manifest.json` is absent, not JSON or fails the owner schema.
    ManifestInvalid,
    /// A local input's bytes do not match its manifest `sha256` or `size`.
    ArtifactDigestMismatch,
    /// A lineage or reference target does not exist in the checkout.
    DanglingLineage,
    /// The checkout names a record absent from the delivery's base: an
    /// allocated ID.
    IdAllocated,
    /// A record other than the research record changed or disappeared.
    OtherRecordChanged,
    /// The rest of the corpus fails the checker's whole-corpus rules.
    CorpusInvalid,
    /// `_scripts/schema.json` differs from the delivery's base: a run does
    /// not change the rules its result is checked against.
    ContractChanged,
}

impl Reason {
    /// The code a report names this reason by.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ResearchUnbound => "research_unbound",
            Self::RecordInvalid => "record_invalid",
            Self::SectionMissing => "section_missing",
            Self::SectionPlaceholder => "section_placeholder",
            Self::OrbitTaskMismatch => "orbit_task_mismatch",
            Self::OrbitRunMismatch => "orbit_run_mismatch",
            Self::ManifestInvalid => "manifest_invalid",
            Self::ArtifactDigestMismatch => "artifact_digest_mismatch",
            Self::DanglingLineage => "dangling_lineage",
            Self::IdAllocated => "id_allocated",
            Self::OtherRecordChanged => "other_record_changed",
            Self::CorpusInvalid => "corpus_invalid",
            Self::ContractChanged => "contract_changed",
        }
    }
}

/// One thing that keeps a delivery from passing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// The kind of problem.
    pub reason: Reason,
    /// The problem in words.
    pub message: String,
}

/// What the delivered record must name. `research_id` selects the record
/// explicitly; without it, a run worktree's writer binding does.
#[derive(Debug, Clone, Copy)]
pub struct Expected<'a> {
    /// The record to check, when the caller names one.
    pub research_id: Option<&'a str>,
    /// The Orbit task the record must name.
    pub task: &'a str,
    /// The Orbit run the record must name.
    pub run: &'a str,
}

/// The gate's verdict. It passes only when `findings` is empty.
#[derive(Debug, Serialize)]
pub struct DeliveryReport {
    /// The checked research record, when one was identified.
    pub research_id: Option<String>,
    /// The checked record's file, relative to the corpus root.
    pub path: Option<String>,
    /// Git blob of the checked README bytes.
    pub blob: Option<String>,
    /// The checkout's HEAD commit.
    pub revision: String,
    /// Everything that keeps the delivery from passing.
    pub findings: Vec<Finding>,
    /// Manifest inputs that were not verified: a non-shared input with no
    /// declared digest (`sha256` null or omitted), or one whose declared
    /// digest's bytes are not in the checkout (data bytes are never
    /// committed).
    pub unverified_inputs: Vec<String>,
    /// sha256 of each locally-verified manifest input's actual bytes, by
    /// name. A shared input (pointed at `_data/`) carries no entry here: its
    /// own manifest owns that evidence. `accept` persists this alongside the
    /// record id, blob, commit and run id.
    pub artifact_digests: BTreeMap<String, String>,
    /// Manifest-declared digests for local inputs; not proof of byte verification.
    pub declared_input_digests: BTreeMap<String, String>,
}

impl DeliveryReport {
    /// Whether the delivery passes.
    pub fn valid(&self) -> bool {
        self.findings.is_empty()
    }
}

impl DeliveryReport {
    fn fail(&mut self, reason: Reason, message: impl Into<String>) {
        self.findings.push(Finding {
            reason,
            message: message.into(),
        });
    }
}

impl Corpus {
    /// Validate one research record in this checkout's working tree against
    /// the delivery's base: the commit a linked worktree left the primary
    /// checkout's history at, or `HEAD` in the primary checkout. The owner
    /// schema and the other records are read from that base, so neither an
    /// edited schema nor a change the run committed itself can pass. Reads
    /// only this repository; an `Err` means the checkout itself could not be
    /// read, not that the record failed.
    pub fn validate_delivery(&self, expected: &Expected<'_>) -> Result<DeliveryReport> {
        let base = git::read::delivery_base(self.root())?;
        self.validate_at(expected, &base, false)
    }

    /// Validate the accepted record and manifest from the same committed HEAD
    /// that is recorded in the acceptance evidence. The scope check uses that
    /// pinned README, so a malformed or missing working copy of it is not a
    /// finding. Other records are still read from the working tree. Local
    /// input bytes remain optional working-tree evidence, as in delivery
    /// validation.
    pub fn validate_committed_delivery(&self, expected: &Expected<'_>) -> Result<DeliveryReport> {
        let head = self.head_commit()?;
        self.validate_at(expected, &head, true)
    }

    fn validate_at(
        &self,
        expected: &Expected<'_>,
        revision: &str,
        committed_target: bool,
    ) -> Result<DeliveryReport> {
        let (gate, base) = self.pinned(revision)?;
        let mut report = DeliveryReport {
            research_id: None,
            path: None,
            blob: None,
            revision: if committed_target {
                base.revision.clone()
            } else {
                self.head_commit()?
            },
            findings: Vec::new(),
            unverified_inputs: Vec::new(),
            artifact_digests: BTreeMap::new(),
            declared_input_digests: BTreeMap::new(),
        };
        if gate.contract.schema != self.contract.schema {
            report.fail(
                Reason::ContractChanged,
                format!(
                    "_scripts/schema.json differs from the delivery's base {}; a run does not change the corpus schema, and the other checks use the base's. Restore the file; a schema change is its own commit on the primary checkout",
                    short(&base.revision)
                ),
            );
        }
        gate.check_delivery(expected, &base, committed_target, &mut report)?;
        Ok(report)
    }

    /// The record checks, run on a corpus view pinned to the base's schema.
    fn check_delivery(
        &self,
        expected: &Expected<'_>,
        head: &Snapshot,
        committed_target: bool,
        report: &mut DeliveryReport,
    ) -> Result<()> {
        let Some(id) = self.delivered_id(expected, report)? else {
            return Ok(());
        };
        let Some(reserved) = head
            .records
            .iter()
            .find(|record| record.id == id && record.kind == "R")
        else {
            report.fail(
                Reason::ResearchUnbound,
                format!(
                    "{id} is not a research record at the delivery's base {}",
                    short(&head.revision)
                ),
            );
            return Ok(());
        };
        report.research_id = Some(id.clone());
        report.path = Some(reserved.path.clone());

        let (entries, issues) = self.record_entries(&self.contract, None)?;
        // A badly named entry is a finding, not a failed checkout: report it
        // and keep checking so one pass names every problem.
        for issue in &issues {
            report.fail(Reason::CorpusInvalid, issue.to_string());
        }
        let entry = entries
            .iter()
            .find(|entry| entry.path == reserved.path)
            .cloned();
        let target_bytes = |path: &str| {
            if committed_target {
                git::read::committed_bytes(self.root(), &head.revision, path)
            } else {
                self.working_bytes(path)
            }
        };
        let record = match entry.as_ref().map(|entry| {
            target_bytes(&entry.path)
                .and_then(|bytes| self.decode_record(&self.contract, entry, &bytes))
        }) {
            Some(Ok(record)) => record,
            Some(Err(error)) => {
                report.fail(
                    Reason::RecordInvalid,
                    format!(
                        "{error}; the provenance, manifest and reference checks run once the record is valid"
                    ),
                );
                // The sections need only a readable body, so report them in the same pass.
                if let Some(entry) = &entry
                    && let Ok(bytes) = target_bytes(&entry.path)
                    && let Ok(text) = std::str::from_utf8(&bytes)
                    && let Ok((_, body)) = record::parse(&entry.path, text)
                {
                    self.check_sections(&entry.path, &body, report);
                }
                return Ok(());
            }
            None => {
                report.fail(
                    Reason::RecordInvalid,
                    format!("{} is missing from the checkout", reserved.path),
                );
                return Ok(());
            }
        };
        report.blob = Some(record.git_blob.clone());

        self.check_sections(&record.path, &record.body, report);
        check_provenance(&record, expected, report);
        self.check_manifest(
            &record,
            committed_target.then_some(head.revision.as_str()),
            report,
        );
        self.check_lineage(&record, &entries, report);
        self.check_scope(&head.records, &record, &entries, committed_target, report);
        Ok(())
    }

    /// The research ID to check: explicit, else the worktree writer's binding.
    fn delivered_id(
        &self,
        expected: &Expected<'_>,
        report: &mut DeliveryReport,
    ) -> Result<Option<String>> {
        let binding = binding_path(self.root());
        let bound = match read_regular(&binding) {
            Ok(bytes) => Some(
                String::from_utf8(bytes)
                    .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?
                    .trim()
                    .to_owned(),
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        Ok(match (expected.research_id, bound) {
            (Some(id), Some(bound)) if id != bound => {
                report.fail(
                    Reason::ResearchUnbound,
                    format!("This worktree's writer is bound to {bound}, not {id}"),
                );
                None
            }
            (Some(id), _) => Some(id.to_owned()),
            (None, Some(bound)) => Some(bound),
            (None, None) => {
                report.fail(
                    Reason::ResearchUnbound,
                    "No research record was written in this checkout with the worktree-mode writer, and no research_id was given",
                );
                None
            }
        })
    }

    /// The owner schema's README sections, present in order and written.
    fn check_sections(&self, path: &str, body: &str, report: &mut DeliveryReport) {
        let wanted: Vec<&str> = self.contract.schema["x-observatory"]["readme_sections"]
            .as_array()
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_else(|| vec!["Question", "Method", "Result", "Limitations", "Next"]);
        let sections = sections(body);
        let found: Vec<&str> = sections
            .iter()
            .map(|(name, _)| *name)
            .filter(|name| wanted.contains(name))
            .collect();
        if found != wanted {
            report.fail(
                Reason::SectionMissing,
                format!(
                    "{path}: sections must be exactly `## {}` in that order; found {}",
                    wanted.join("`, `## "),
                    if found.is_empty() {
                        "none".into()
                    } else {
                        found.join(", ")
                    }
                ),
            );
        }
        let placeholders: Vec<&str> = sections
            .iter()
            .filter(|(name, text)| wanted.contains(name) && is_placeholder(text))
            .map(|(name, _)| *name)
            .collect();
        if !placeholders.is_empty() {
            report.fail(
                Reason::SectionPlaceholder,
                format!(
                    "{path}: `## {}` still empty or holding the reserved stub's text",
                    placeholders.join("`, `## ")
                ),
            );
        }
    }

    /// `data/manifest.json` is valid and every local input matches its digest.
    fn check_manifest(&self, record: &Record, revision: Option<&str>, report: &mut DeliveryReport) {
        let Some(directory) = record.path.strip_suffix("/README.md") else {
            report.fail(
                Reason::ManifestInvalid,
                format!("{} is not a research directory README", record.path),
            );
            return;
        };
        let manifest_path = format!("{directory}/data/manifest.json");
        let manifest_bytes = match revision {
            Some(revision) => git::read::committed_bytes(self.root(), revision, &manifest_path),
            None => self.working_bytes(&manifest_path),
        };
        let manifest = match manifest_bytes
            .and_then(|bytes| Ok(serde_json::from_slice::<Value>(&bytes)?))
            .and_then(|manifest| edit::check_manifest(&self.contract, &manifest).map(|()| manifest))
        {
            Ok(manifest) => manifest,
            Err(error) => {
                report.fail(Reason::ManifestInvalid, format!("{manifest_path}: {error}"));
                return;
            }
        };
        for (index, input) in manifest["inputs"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            // Shared datasets carry their own manifest under `_data/`.
            let Some(name) = input["name"].as_str() else {
                continue;
            };
            if input["shared"].is_string() {
                continue;
            }
            let unsafe_name = Path::new(name)
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_)));
            if unsafe_name {
                report.fail(
                    Reason::ManifestInvalid,
                    format!("{manifest_path}: inputs[{index}] name `{name}` is not a data path"),
                );
                continue;
            }
            let Some(declared) = input["sha256"].as_str() else {
                // No declared digest (null or omitted, both allowed by the
                // schema): nothing to verify against, so the input is
                // unverified rather than a finding, and no digest is
                // invented for it in either digest map.
                report.unverified_inputs.push(name.to_owned());
                continue;
            };
            let data_path = format!("{directory}/data/{name}");
            report
                .declared_input_digests
                .insert(name.to_owned(), declared.to_owned());
            let bytes = match self.working_bytes(&data_path) {
                Ok(bytes) => bytes,
                Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                    report.unverified_inputs.push(name.to_owned());
                    continue;
                }
                Err(error) => {
                    report.fail(Reason::ManifestInvalid, format!("{data_path}: {error}"));
                    continue;
                }
            };
            let actual = format!("{:x}", Sha256::digest(&bytes));
            report
                .artifact_digests
                .insert(name.to_owned(), actual.clone());
            if !actual.eq_ignore_ascii_case(declared) {
                report.fail(
                    Reason::ArtifactDigestMismatch,
                    format!("{data_path}: sha256 is {actual}; the manifest declares {declared}"),
                );
            } else if let Some(size) = input["size"].as_u64()
                && size != bytes.len() as u64
            {
                report.fail(
                    Reason::ArtifactDigestMismatch,
                    format!(
                        "{data_path}: size is {}; the manifest declares {size}",
                        bytes.len()
                    ),
                );
            }
        }
    }

    /// Every reference the record names exists in the checkout.
    fn check_lineage(&self, record: &Record, entries: &[RecordEntry], report: &mut DeliveryReport) {
        let present: BTreeSet<&str> = entries.iter().map(|entry| entry.id.as_str()).collect();
        let fields: Vec<&str> = self.contract.schema["x-observatory"]["reference_fields"]
            .as_object()
            .map(|fields| fields.keys().map(String::as_str).collect())
            .unwrap_or_else(|| vec!["derived_from", "tests"]);
        for field in fields {
            for target in record.metadata[field]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !present.contains(target) {
                    report.fail(
                        Reason::DanglingLineage,
                        format!("{} {field} references missing {target}", record.id),
                    );
                }
            }
        }
    }

    /// Nothing but the research record changed: no allocated IDs, no other
    /// record edited or removed, and the whole corpus still passes the checker.
    ///
    /// When `committed_target` is set, `record` is the pinned README already
    /// checked above. Scope uses those bytes for that path. Every other record
    /// is still read from the working tree.
    fn check_scope(
        &self,
        head: &[Record],
        record: &Record,
        entries: &[RecordEntry],
        committed_target: bool,
        report: &mut DeliveryReport,
    ) {
        let committed: BTreeMap<&str, &Record> = head
            .iter()
            .map(|record| (record.path.as_str(), record))
            .collect();
        let mut clean = true;
        for entry in entries {
            if !committed.contains_key(entry.path.as_str()) {
                clean = false;
                report.fail(
                    Reason::IdAllocated,
                    format!(
                        "{} ({}) is not in the delivery's base; only primary-mode create allocates IDs",
                        entry.id, entry.path
                    ),
                );
            }
        }
        let present: BTreeSet<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
        for path in committed.keys().filter(|path| !present.contains(*path)) {
            clean = false;
            report.fail(
                Reason::OtherRecordChanged,
                format!("{path} was removed from the checkout"),
            );
        }
        if !clean {
            return;
        }
        let read = match self.read_records_lenient(
            &self.contract,
            None,
            committed_target.then_some(record),
        ) {
            Ok(read) => read,
            Err(error) => {
                report.fail(Reason::CorpusInvalid, error.to_string());
                return;
            }
        };
        if !read.issues.is_empty() {
            // The entry scan already reported badly named entries as
            // corpus findings; do not name them twice.
            let reported: BTreeSet<String> = report
                .findings
                .iter()
                .filter(|finding| finding.reason == Reason::CorpusInvalid)
                .map(|finding| finding.message.clone())
                .collect();
            let unseen: Vec<_> = read
                .issues
                .into_iter()
                .filter(|issue| !reported.contains(&issue.to_string()))
                .collect();
            if !unseen.is_empty() {
                report.fail(Reason::CorpusInvalid, Error::Corpus(unseen).to_string());
            }
        }
        // Skip flawed records: partial reads carry an empty content hash and
        // already reported their corpus issue above.
        for current in read
            .records
            .values()
            .filter(|other| other.id != record.id && !read.flawed.contains(&other.id))
        {
            if committed
                .get(current.path.as_str())
                .is_some_and(|before| before.content_sha256 != current.content_sha256)
            {
                report.fail(
                    Reason::OtherRecordChanged,
                    format!(
                        "{} changed; a run writes only its research record {}",
                        current.path, record.id
                    ),
                );
            }
        }
        // The checker's whole-corpus rules are the catch-all for anything the
        // specific checks above did not already name.
        if report.findings.is_empty()
            && let Err(error) = validate_records(&read.records)
        {
            report.fail(Reason::CorpusInvalid, error.to_string());
        }
    }
}

/// A commit id shortened for a message.
fn short(revision: &str) -> &str {
    revision.get(..12).unwrap_or(revision)
}

fn check_provenance(record: &Record, expected: &Expected<'_>, report: &mut DeliveryReport) {
    for (field, want, reason) in [
        ("task", expected.task, Reason::OrbitTaskMismatch),
        ("run", expected.run, Reason::OrbitRunMismatch),
    ] {
        match record.metadata["orbit"][field].as_str() {
            Some(found) if found == want => (),
            Some(found) => report.fail(
                reason,
                format!(
                    "{} orbit.{field} is `{found}`; expected `{want}`",
                    record.id
                ),
            ),
            None => report.fail(
                reason,
                format!("{} has no orbit.{field}; expected `{want}`", record.id),
            ),
        }
    }
}

/// Level-2 headings (`## Name`, as the checker matches them) and their text.
fn sections(body: &str) -> Vec<(&str, String)> {
    let mut sections: Vec<(&str, String)> = Vec::new();
    for line in body.lines() {
        let heading = line
            .strip_prefix("##")
            .filter(|rest| rest.starts_with(char::is_whitespace))
            .map(str::trim)
            .filter(|name| !name.is_empty());
        match (heading, sections.last_mut()) {
            (Some(name), _) => sections.push((name, String::new())),
            (None, Some((_, text))) => {
                text.push_str(line);
                text.push('\n');
            }
            (None, None) => (),
        }
    }
    sections
}

fn is_placeholder(text: &str) -> bool {
    let text = text.trim();
    text.is_empty()
        || record::RESEARCH_PLACEHOLDERS
            .iter()
            .any(|placeholder| text.eq_ignore_ascii_case(placeholder))
}

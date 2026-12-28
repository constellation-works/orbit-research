//! Worktree mode: an agent's validated, uncommitted write of its reserved R.
//! The run's own commit step publishes the files; this writer never allocates
//! IDs, commits, or touches any other record.

use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

use crate::corpus::{Corpus, read_regular};
use crate::edit::Edit;
use crate::writer::{
    WriteMode, atomic_write, exclusive_lock, refuse_unsafe_path, safe_create_dirs,
};
use crate::{Error, Result, edit, record};

/// Where the writer keeps its lock and binding, relative to the worktree root.
/// An agent's sandbox mounts the worktree's Git directory read-only, so this
/// state lives in the worktree's scratch directory, which Orbit never commits.
const STATE_DIR: &str = ".orbit/tmp/orbit-research";

/// Names the one reserved R this worktree writes, set by its first write.
const BINDING: &str = "reserved";

/// Files written in a run worktree, uncommitted.
#[derive(Debug, Serialize)]
pub struct WorktreeWrite {
    /// The id of the written record.
    pub id: String,
    /// The record file, relative to the worktree root.
    pub path: String,
    /// Git blob of the written record; the expected blob for the next revise.
    pub blob: String,
    /// Every file the write covers, relative to the worktree root.
    pub files: Vec<String>,
    /// Present (false) only when every file already held these exact bytes.
    #[serde(skip_serializing_if = "is_changed")]
    pub changed: bool,
}

impl Corpus {
    pub(crate) fn write_reserved(
        &self,
        id: &str,
        expected_blob: &str,
        edit: &Edit,
    ) -> Result<WorktreeWrite> {
        let state = self.root().join(STATE_DIR);
        safe_create_dirs(self.root(), &state)?;
        // The directory ignores itself, so the checkout stays clean for `git
        // status`, `git add -A` and `git worktree remove`.
        let ignore = state.join(".gitignore");
        if !ignore.exists() {
            atomic_write(&ignore, b"*\n", false)?;
        }
        let _lock = exclusive_lock(
            &state.join("writer.lock"),
            WriteMode::Worktree,
            self.lock_deadline,
        )?;
        self.require_open_schema()?;
        let head = self.committed_snapshot()?;
        let reserved = head
            .records
            .iter()
            .find(|record| record.id == id && record.kind == "R")
            .filter(|record| {
                let status = record.metadata["status"].as_str();
                matches!(status, Some("planned" | "running"))
            })
            .ok_or_else(|| {
                Error::Refused(format!(
                    "Worktree mode writes only this run's reserved research record; {id} is not a reserved R stub at the worktree's HEAD"
                ))
            })?;
        let binding = binding_path(self.root());
        let bound = read_binding(self.root())?;
        if let Some(bound) = &bound
            && bound != id
        {
            return Err(Error::Refused(format!(
                "This worktree writes only its reserved research record {bound}"
            )));
        }

        let snapshot = self.snapshot()?;
        let record = snapshot
            .records
            .iter()
            .find(|record| record.id == id && record.path == reserved.path)
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "{id} is missing from the worktree at {}",
                    reserved.path
                ))
            })?;
        let text = edit::revise(&self.contract, record, edit, &record::utc_date()?)?;
        edit::check_records(&self.contract, &snapshot.records, &record.path, &text)?;
        let mut files = vec![(record.path.clone(), text)];
        if let Some(manifest) = &edit.manifest {
            let directory = Path::new(&record.path)
                .parent()
                .and_then(Path::to_str)
                .ok_or_else(|| Error::Invalid("Invalid research path".into()))?;
            files.push((
                format!("{directory}/data/manifest.json"),
                edit::manifest_text(&self.contract, manifest)?,
            ));
        }
        for (path, _) in &files {
            refuse_unsafe_path(self.root(), path)?;
        }
        // A retry that adopts its own bytes reports the write it completes, not "no change".
        let mut changed = true;
        if record.git_blob != expected_blob {
            // An identical retry finds its own bytes already in place and adopts them.
            let applied = files.iter().all(|(path, text)| {
                read_regular(&self.root().join(path)).ok().as_deref() == Some(text.as_bytes())
            });
            if !applied {
                return Err(Error::Conflict(format!(
                    "{id} changed since it was opened; reload before editing"
                )));
            }
        } else {
            changed = files.iter().any(|(path, text)| {
                read_regular(&self.root().join(path)).ok().as_deref() != Some(text.as_bytes())
            });
            for (path, text) in &files {
                let path = self.root().join(path);
                let parent = path
                    .parent()
                    .ok_or_else(|| Error::Invalid("Invalid write path".into()))?;
                safe_create_dirs(self.root(), parent)?;
                atomic_write(&path, text.as_bytes(), true)?;
            }
        }
        if bound.is_none() {
            atomic_write(&binding, format!("{id}\n").as_bytes(), false)?;
        }
        Ok(WorktreeWrite {
            id: id.into(),
            path: record.path.clone(),
            blob: self.hash_bytes(files[0].1.as_bytes())?,
            files: files.into_iter().map(|(path, _)| path).collect(),
            changed,
        })
    }
}

fn is_changed(changed: &bool) -> bool {
    *changed
}

/// The file naming the one reserved R this worktree's writer is bound to.
pub(crate) fn binding_path(root: &Path) -> PathBuf {
    root.join(STATE_DIR).join(BINDING)
}

/// The research ID this worktree's writer is bound to, or `None` when no
/// binding exists. Every directory from the worktree root down to the binding
/// is checked with `symlink_metadata` before the binding is opened: a missing
/// one means there is no binding, and a link or a non-directory is refused, so
/// the read stays inside the worktree and quotes nothing from outside it.
pub(crate) fn read_binding(root: &Path) -> Result<Option<String>> {
    let mut state = root.to_path_buf();
    for part in Path::new(STATE_DIR).components() {
        state.push(part);
        match fs::symlink_metadata(&state) {
            Ok(meta) if meta.file_type().is_dir() => (),
            Ok(_) => {
                return Err(Error::Invalid(
                    "Worktree writer state path contains a symlink or non-directory".into(),
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
    }
    match read_regular(&state.join(BINDING)) {
        Ok(bytes) => Ok(Some(
            String::from_utf8(bytes)
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?
                .trim()
                .to_owned(),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

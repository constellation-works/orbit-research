//! Bounded advisory locks: a deadline-bounded wait, and a holder record so a
//! timeout can say who to wait for. The corpus writer, the request log and
//! request-storage preparation share this acquisition; only the lock kind
//! and holder label differ.

use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::WriteMode;
use crate::{Error, Result};

/// How long a bounded lock wait (corpus writer or request log) waits before
/// refusing. It leaves the rest of the plugin backend's 30-second call budget
/// to the work after the lock.
pub(crate) const LOCK_DEADLINE: Duration = Duration::from_secs(10);

const RETRY_INTERVAL: Duration = Duration::from_millis(10);

/// A holder record is far shorter; anything longer is not one.
const HOLDER_LIMIT: u64 = 256;

/// Which lock a bounded wait is for, named in its timeout refusal.
#[derive(Debug, Clone, Copy)]
pub(crate) enum LockKind {
    /// The corpus writer lock guarding primary and worktree writes.
    CorpusWriter,
    /// The request-log lock guarding shared operation intents.
    RequestLog,
    /// The same request-storage lock while preparing shared operation state.
    RequestStoragePreparation,
}

impl LockKind {
    fn description(self) -> &'static str {
        match self {
            Self::CorpusWriter => "corpus writer lock",
            Self::RequestLog => "request-log lock",
            Self::RequestStoragePreparation => "request-storage preparation lock",
        }
    }

    fn consequence(self) -> &'static str {
        match self {
            Self::CorpusWriter => "nothing was written",
            Self::RequestLog => "the request log was not opened",
            Self::RequestStoragePreparation => "request storage was not prepared",
        }
    }

    fn retry(self) -> &'static str {
        match self {
            Self::CorpusWriter => "Retry the same request after that write finishes.",
            Self::RequestLog => "Retry opening the request log after the holder finishes.",
            Self::RequestStoragePreparation => "Retry preparation after the holder finishes.",
        }
    }
}

/// Who recorded holding a lock, in the advisory holder record and timeout.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LockLabel {
    /// A primary-checkout write.
    Primary,
    /// A worktree-mode write.
    Worktree,
    /// An open request log.
    RequestLog,
    /// Preparing shared request storage.
    RequestStoragePreparation,
}

impl LockLabel {
    fn describe(self) -> &'static str {
        match self {
            Self::Primary => "primary write",
            Self::Worktree => "worktree write",
            Self::RequestLog => "request-log open",
            Self::RequestStoragePreparation => "request-storage preparation",
        }
    }
}

impl From<WriteMode> for LockLabel {
    fn from(mode: WriteMode) -> Self {
        match mode {
            WriteMode::Primary => Self::Primary,
            WriteMode::Worktree => Self::Worktree,
        }
    }
}

/// Written into a lock file by its holder. Diagnostic only: the kernel lock
/// alone decides ownership.
#[derive(Debug, Serialize, Deserialize)]
struct Holder {
    pid: u32,
    acquired_unix: u64,
    label: LockLabel,
}

pub(crate) fn exclusive_lock(path: &Path, label: WriteMode, deadline: Duration) -> Result<File> {
    let lock = open_lock(path)?;
    lock_bounded(
        &lock,
        path,
        LockKind::CorpusWriter,
        LockLabel::from(label),
        deadline,
    )?;
    Ok(lock)
}

fn open_lock(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    if std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(Error::Invalid("Lock symlink refused".into()));
    }
    let lock = options.open(path)?;
    if !lock.metadata()?.is_file() {
        return Err(Error::Invalid("Lock must be a regular file".into()));
    }
    Ok(lock)
}

/// Take `lock` (already open) by `deadline`, recording `label` as its holder,
/// or refuse naming the recorded holder when the deadline passes.
pub(crate) fn lock_bounded(
    lock: &File,
    path: &Path,
    kind: LockKind,
    label: LockLabel,
    deadline: Duration,
) -> Result<()> {
    let started = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let remaining = deadline.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Err(busy(lock, path, kind, deadline));
        }
        std::thread::sleep(remaining.min(RETRY_INTERVAL));
    }
    // A missing record only costs a later waiter its diagnostics, so failing
    // to write one does not fail the work that holds the lock.
    let _ = record_holder(lock, label);
    Ok(())
}

fn record_holder(lock: &File, label: LockLabel) -> std::io::Result<()> {
    // Never overwrite a file that also answers to another name.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if lock.metadata()?.nlink() != 1 {
            return Ok(());
        }
    }
    let mut lock = lock;
    let holder = Holder {
        pid: std::process::id(),
        acquired_unix: unix_now(),
        label,
    };
    lock.set_len(0)?;
    lock.rewind()?;
    lock.write_all(&serde_json::to_vec(&holder)?)
}

/// The record is unreadable while locked on Windows, and may be absent or
/// left by an earlier holder anywhere.
fn read_holder(lock: &File) -> Option<Holder> {
    let mut lock = lock;
    let mut bytes = Vec::new();
    lock.rewind().ok()?;
    lock.take(HOLDER_LIMIT).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn busy(lock: &File, path: &Path, kind: LockKind, deadline: Duration) -> Error {
    let holder = match read_holder(lock) {
        Some(holder) => format!(
            "Last recorded holder: process {} ({}), which acquired it {} s ago; this record is advisory and may be stale.",
            holder.pid,
            holder.label.describe(),
            unix_now().saturating_sub(holder.acquired_unix)
        ),
        None => "No holder record is available.".into(),
    };
    Error::Refused(format!(
        "The {} at {} is still held after waiting {deadline:?}; {}. {holder} {} \
            If its process is hung, stop it, which releases the lock; do not delete the lock file.",
        kind.description(),
        path.display(),
        kind.consequence(),
        kind.retry()
    ))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

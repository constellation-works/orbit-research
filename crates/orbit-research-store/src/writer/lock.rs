//! The writer lock both write modes take: a bounded wait, and an advisory
//! holder record so a timeout can say who to wait for.

use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::WriteMode;
use crate::{Error, Result};

/// How long a write waits for the writer lock before refusing. It leaves the
/// rest of the plugin backend's 30-second call budget to the write itself.
pub(crate) const LOCK_DEADLINE: Duration = Duration::from_secs(10);

const RETRY_INTERVAL: Duration = Duration::from_millis(10);

/// A holder record is far shorter; anything longer is not one.
const HOLDER_LIMIT: u64 = 256;

/// Written into the lock file by its holder. Diagnostic only: the kernel lock
/// alone decides ownership.
#[derive(Debug, Serialize, Deserialize)]
struct Holder {
    pid: u32,
    acquired_unix: u64,
    label: WriteMode,
}

pub(crate) fn exclusive_lock(path: &Path, label: WriteMode, deadline: Duration) -> Result<File> {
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
    let started = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
        let remaining = deadline.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Err(busy(&lock, path, deadline));
        }
        std::thread::sleep(remaining.min(RETRY_INTERVAL));
    }
    // A missing record only costs a later waiter its diagnostics, so failing
    // to write one does not fail the write that holds the lock.
    let _ = record_holder(&lock, label);
    Ok(lock)
}

fn record_holder(mut lock: &File, label: WriteMode) -> std::io::Result<()> {
    // Never overwrite a file that also answers to another name.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if lock.metadata()?.nlink() != 1 {
            return Ok(());
        }
    }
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
fn read_holder(mut lock: &File) -> Option<Holder> {
    let mut bytes = Vec::new();
    lock.rewind().ok()?;
    lock.take(HOLDER_LIMIT).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn busy(lock: &File, path: &Path, deadline: Duration) -> Error {
    let holder = match read_holder(lock) {
        Some(holder) => format!(
            "Last recorded holder: process {} ({} write), which acquired it {} s ago; this record is advisory and may be stale.",
            holder.pid,
            holder.label,
            unix_now().saturating_sub(holder.acquired_unix)
        ),
        None => "No holder record is available.".into(),
    };
    Error::Refused(format!(
        "The corpus writer lock at {} is still held after waiting {deadline:?}; nothing was written. {holder} \
            Retry the same request after that write finishes. If its process is hung, stop it, which \
            releases the lock; do not delete the lock file.",
        path.display()
    ))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

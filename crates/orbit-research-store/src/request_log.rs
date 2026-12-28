//! Local operational request log. Scientific facts never live here.

use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::corpus::Corpus;
use crate::request_log_layout as layout;
use crate::writer::{LockKind, LockLabel, lock_bounded};
use crate::{Error, Result};

/// The open request log; its lock is held until this value is dropped.
pub struct RequestLog {
    root: PathBuf,
    _lock: File,
}

impl RequestLog {
    /// The entry stored under `key`, or `None` when there is none.
    pub fn read<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let path = self.path(key)?;
        match layout::read_file(&path) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(Error::Io(error)) => Err(io_context("read request-log entry", &path, error)),
            Err(error) => Err(error),
        }
    }

    /// Store `value` under `key`, replacing any earlier entry. It is on disk when
    /// this returns.
    pub fn save<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let path = self.path(key)?;
        layout::no_symlinks(&path)?;
        let mut temp = tempfile::NamedTempFile::new_in(&self.root)
            .map_err(|error| io_context("create request-log temporary file", &self.root, error))?;
        temp.write_all(&serde_json::to_vec_pretty(value)?)
            .map_err(|error| io_context("write request-log temporary file", temp.path(), error))?;
        temp.as_file()
            .sync_all()
            .map_err(|error| io_context("sync request-log temporary file", temp.path(), error))?;
        temp.persist(&path)
            .map_err(|error| io_context("publish request-log entry", &path, error.error))?;
        // A successful save is the boundary before non-idempotent Orbit work.
        // Persisting the file does not sync its new directory entry on Unix.
        #[cfg(unix)]
        sync_directory(&self.root, "request-log")?;
        Ok(())
    }

    /// Entries oldest first by when they were last written (ties by key), so
    /// listings are stable and read as a timeline rather than in directory order.
    pub fn list<T: DeserializeOwned>(&self) -> Result<Vec<T>> {
        let mut items: Vec<(std::time::SystemTime, std::ffi::OsString, T)> = Vec::new();
        for entry in fs::read_dir(&self.root)
            .map_err(|error| io_context("list request-log directory", &self.root, error))?
        {
            let path = entry
                .map_err(|error| io_context("read request-log directory entry", &self.root, error))?
                .path();
            if path.extension().and_then(|extension| extension.to_str()) == Some("json") {
                let bytes = layout::read_file(&path).map_err(|error| match error {
                    Error::Io(error) => io_context("read request-log entry", &path, error),
                    error => error,
                })?;
                let modified = fs::metadata(&path)
                    .and_then(|metadata| metadata.modified())
                    .map_err(|error| io_context("read request-log entry time", &path, error))?;
                items.push((
                    modified,
                    path.file_name().unwrap_or_default().to_owned(),
                    serde_json::from_slice(&bytes)?,
                ));
            }
        }
        items.sort_by(|left, right| (left.0, &left.1).cmp(&(right.0, &right.1)));
        Ok(items.into_iter().map(|(_, _, item)| item).collect())
    }

    fn path(&self, key: &str) -> Result<PathBuf> {
        if key.len() != 64 || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Error::Invalid("Invalid operation key".into()));
        }
        Ok(self.root.join(format!("{key}.json")))
    }
}

impl Corpus {
    /// Refuse unless the shared request storage was prepared on the primary checkout.
    pub fn require_prepared_operations(&self) -> Result<()> {
        layout::require_prepared(self)
    }

    /// Open the request log. If another holder has its lock, wait up to the
    /// corpus lock deadline (10 seconds by default) for it, then refuse
    /// naming the recorded holder when one can be read.
    pub fn request_log(&self) -> Result<RequestLog> {
        self.request_log_with_open_observer(|_| {})
    }

    pub(crate) fn request_log_with_open_observer(
        &self,
        mut observe: impl FnMut(&File),
    ) -> Result<RequestLog> {
        loop {
            let root = layout::location(self)?.root;
            let lock_path = root.join("lock");
            let opened: Result<File> = (|| {
                fs::create_dir_all(&root)
                    .map_err(|error| io_context("create request-log directory", &root, error))?;
                #[cfg(unix)]
                sync_directory(
                    root.parent()
                        .ok_or_else(|| Error::Internal("Missing request-log parent".into()))?,
                    "request-log parent",
                )?;
                layout::no_symlinks(&lock_path)?;
                match fs::symlink_metadata(&lock_path) {
                    Ok(metadata) if !metadata.is_file() => {
                        return Err(Error::Refused(format!(
                            "Request-log lock is not an ordinary file at {}",
                            lock_path.display()
                        )));
                    }
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(io_context("inspect request-log lock", &lock_path, error));
                    }
                    _ => {}
                }
                let mut options = OpenOptions::new();
                options.create(true).truncate(false).read(true).write(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options
                        .mode(0o600)
                        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
                }
                let lock = options
                    .open(&lock_path)
                    .map_err(|error| io_context("open request-log lock", &lock_path, error))?;
                if !lock.metadata()?.is_file() {
                    return Err(Error::Refused(format!(
                        "Request-log lock is not an ordinary file at {}",
                        lock_path.display()
                    )));
                }
                observe(&lock);
                lock_bounded(
                    &lock,
                    &lock_path,
                    LockKind::RequestLog,
                    LockLabel::RequestLog,
                    self.lock_deadline,
                )?;
                Ok(lock)
            })();
            // An atomic preparation may have moved a lock we were waiting on,
            // or published its marker immediately before we opened that lock.
            let current = layout::location(self)?;
            if current.root != root {
                continue;
            }
            let lock = opened?;
            if !layout::same_file(&lock, &lock_path)? {
                return Err(Error::Refused(format!(
                    "Request-log lock changed while acquiring it at {}",
                    lock_path.display()
                )));
            }
            return Ok(RequestLog { root, _lock: lock });
        }
    }
}

#[derive(Debug)]
struct RequestLogIoError {
    message: String,
    source: std::io::Error,
}

impl std::fmt::Display for RequestLogIoError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for RequestLogIoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Prepare the shared request storage of the primary corpus at `path`. Running it
/// again changes nothing.
pub fn prepare_workspace_operations(path: &Path) -> Result<serde_json::Value> {
    layout::prepare(path)
}

/// Keep filesystem errors typed for transport classification while naming the
/// precise operation and path that failed, including denied sandbox accesses.
fn io_context(operation: &str, path: &Path, error: std::io::Error) -> Error {
    Error::Io(std::io::Error::new(
        error.kind(),
        RequestLogIoError {
            message: format!("Unable to {operation} at {}: {error}", path.display()),
            source: error,
        },
    ))
}

#[cfg(unix)]
fn sync_directory(path: &Path, description: &str) -> Result<()> {
    let directory = File::open(path).map_err(|error| {
        io_context(
            &format!("open {description} directory for sync"),
            path,
            error,
        )
    })?;
    directory
        .sync_all()
        .map_err(|error| io_context(&format!("sync {description} directory"), path, error))?;
    Ok(())
}

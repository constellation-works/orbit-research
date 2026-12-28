//! The primary writer's journal directory, which holds its lock and intents.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{Error, Result};

const NAME: &str = "orbit-research-writer";

/// Create the journal directory, or adopt it if it is an ordinary directory
/// directly inside `common`. `common` must already be canonical, so the returned
/// path is physically contained in it. Anything else there is left as found.
pub(super) fn journal_dir(common: &Path) -> Result<PathBuf> {
    let path = common.join(NAME);
    match create_private_dir(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    // `symlink_metadata` reports a link as a link, never as its target.
    if !fs::symlink_metadata(&path)?.is_dir() {
        return Err(Error::Refused(format!(
            "The writer journal at {} is not an ordinary directory; nothing was written. \
                Preserve it and any intents it holds, restore an ordinary directory at that \
                path, then retry the same request",
            path.display()
        )));
    }
    Ok(path)
}

/// Create one directory, owner-only on Unix.
fn create_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    fs::create_dir(path)
}

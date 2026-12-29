//! One writer per project on this machine, independent of the engine's port.
//! Only the guards survive acquisition. In particular, no Windows project handle
//! stays open while an editor or the engine atomically replaces the file.

use std::{io, path::Path};

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "project_lock/windows.rs"]
mod platform;
#[cfg(not(all(windows, target_arch = "x86_64")))]
#[path = "project_lock/portable.rs"]
mod platform;

#[derive(PartialEq, Eq)]
struct Identity {
    path: String,
    file: String,
    #[cfg(all(windows, target_arch = "x86_64"))]
    volume: u64,
    #[cfg(all(windows, target_arch = "x86_64"))]
    links: u32,
}

/// Compare the files present now, even if one was replaced since the session opened.
pub(crate) fn same_project(a: &Path, b: &Path) -> bool {
    matches!((platform::identify(a), platform::identify(b)), (Ok(a), Ok(b)) if a.file == b.file)
}

#[derive(Debug)]
pub(crate) struct ProjectLock {
    _file: platform::Guard,
    _path: platform::Guard,
}

impl ProjectLock {
    /// Acquire after creation, before loading a project or unpacking an archive.
    /// Keep the previous guard until the switch succeeds.
    pub(crate) fn acquire(path: &Path) -> Result<Self, String> {
        Self::try_acquire(path).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                format!(
                    "Project is already open in another engine: {}",
                    path.display()
                )
            } else {
                format!("Unable to lock project {}: {e}", path.display())
            }
        })
    }

    fn try_acquire(path: &Path) -> io::Result<Self> {
        let canonical = path.canonicalize()?;
        let id = platform::identify(&canonical)?;
        let lock = Self {
            _file: platform::reserve(&id.file)?,
            _path: platform::reserve(&id.path)?,
        };
        #[cfg(all(windows, target_arch = "x86_64"))]
        if id.links > 1 {
            platform::check_links(&canonical, &id)?;
        }
        // A redirect or replacement during acquisition must not leave us holding
        // guards for a different file. Fail without publishing either guard.
        if platform::identify(path)? != id {
            return Err(io::Error::other(
                "Project changed while acquiring its lock.",
            ));
        }
        Ok(lock)
    }
}

#[cfg(test)]
mod tests;

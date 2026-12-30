//! Only an explicit package open may acquire a writable workspace. Its files
//! survive an interrupted session, but never become the authority on reopen.
mod freeze;
pub(crate) mod recovery;
mod storage;
pub(crate) use storage::creation_receipt;

use crate::{media::access::Directories, package, reload};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind, Write},
    path::{Component, Path, PathBuf},
};
use storage::{Lease, Version, verify_tree};
use tempfile::NamedTempFile;

type Index = BTreeMap<PathBuf, [u8; 32]>;
const PROJECT: &str = "project.velto";

/// Session files belong to the outer package, even during crash recovery.
pub(crate) fn internal(path: &Path) -> bool {
    path.ancestors().any(|p| {
        p.file_name().is_some_and(|n| {
            n.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".veltopack.workspace")
        })
    })
}

/// Never publish user files into a disposable tree, including through a directory alias.
pub(crate) fn check_destination(path: &Path) -> Result<(), String> {
    if internal(path)
        || path
            .ancestors()
            .find_map(|p| p.canonicalize().ok())
            .is_some_and(|p| internal(&p))
    {
        return Err("Choose a destination outside the private package workspace.".into());
    }
    Ok(())
}

pub(crate) struct Workspace {
    package: PathBuf,
    original: Version,
    lease: Lease,
    root: PathBuf,
    project: PathBuf,
    mode: String,
    baseline: Index,
    _project_lock: crate::project_lock::ProjectLock,
}

fn package_path(path: &Path) -> io::Result<PathBuf> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("veltopack"))
        || path.components().any(|part| {
            matches!(part, Component::ParentDir)
                || matches!(part, Component::Normal(s) if s.to_string_lossy().contains(':'))
        })
    {
        return Err(io::Error::other(
            "Choose an existing local .veltopack file without traversal or streams.",
        ));
    }
    let path = std::path::absolute(path)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing package directory."))?;
    Directories::new(vec![parent.to_owned()])?;
    storage::regular(&path)?;
    let canonical = path.canonicalize()?;
    if !canonical
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("veltopack"))
    {
        return Err(io::Error::other("The resolved file is not a .veltopack."));
    }
    Ok(canonical)
}

fn recovery(home: &Path, reason: impl std::fmt::Display) -> String {
    let hint = if cfg!(windows) {
        " To see hidden workspaces, enable Hidden items in File Explorer."
    } else {
        ""
    };
    format!(
        "{reason} Inspect the package workspace at '{}'.{hint} If no session is using it, move it aside to recover your files before reopening the package.",
        home.display()
    )
}

impl Workspace {
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        #[cfg(all(windows, target_arch = "x86_64"))]
        let hide = Lease::hide;
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        let hide = |_: &Lease| Ok(());
        Self::open_with_visibility(path, hide)
    }

    fn open_with_visibility(
        path: &Path,
        hide: impl FnOnce(&Lease) -> io::Result<()>,
    ) -> Result<Self, String> {
        let path = package_path(path).map_err(|e| e.to_string())?;
        let parent = path.parent().unwrap();
        let home = path.with_added_extension("workspace");
        let root = home.join("files");
        let original = Version::read(&path).map_err(|e| e.to_string())?;

        // Unpack into a new, private directory, even on recovery. A sidecar
        // cannot vouch for its own contents or supply a trusted link target.
        let stage = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
        let (mode, baseline) = package::unpack_indexed(&path, stage.path())?;
        original.verify(&path)?;
        let fresh = match fs::create_dir(&home) {
            Ok(()) => true,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => false,
            Err(e) => {
                return Err(format!(
                    "Cannot create package workspace '{}': {e}",
                    home.display()
                ));
            }
        };
        let mut lease = Lease::acquire(&home, &path, fresh).map_err(|e| recovery(&home, e))?;
        if fresh {
            fs::rename(stage.path(), &root).map_err(|e| recovery(&home, e))?;
            let _ = stage.keep();
        }
        lease.pin_tree().map_err(|e| recovery(&home, e))?;
        if !fresh {
            // Only a byte-for-byte match to the *current* verified package is
            // reusable. Discard stale materialized links before any client
            // can open the project. Authorization belongs to this session.
            let tree = verify_tree(&root, &baseline, &mode).map_err(|e| recovery(&home, e))?;
            lease.verify().map_err(|e| recovery(&home, e))?;
            tree.remove_links().map_err(|e| recovery(&home, e))?;
            original.verify(&path)?;
        }
        lease.verify().map_err(|e| recovery(&home, e))?;
        let project = root.join(PROJECT);
        storage::regular(&project).map_err(|e| recovery(&home, e))?;
        let project_lock =
            crate::project_lock::ProjectLock::acquire(&project).map_err(|e| recovery(&home, e))?;
        // Visibility is cosmetic. Never change an existing recovery directory
        // or abandon a usable workspace just because attributes are read-only.
        if fresh {
            if let Err(e) = hide(&lease) {
                let _ = writeln!(
                    io::stderr(),
                    "Could not hide package workspace '{}': {e}. Continuing with the workspace in place.",
                    home.display()
                );
            }
            lease.verify().map_err(|e| recovery(&home, e))?;
        }
        Ok(Self {
            package: path,
            original,
            lease,
            root,
            project,
            mode,
            baseline,
            _project_lock: project_lock,
        })
    }

    pub(crate) fn project(&self) -> &Path {
        &self.project
    }

    pub(crate) fn mode(&self) -> &str {
        &self.mode
    }

    pub(crate) fn contains_media(&self, path: &str) -> bool {
        path.starts_with("Media/") && self.baseline.contains_key(Path::new(path))
    }

    pub(crate) fn verify_original(&self) -> Result<(), String> {
        self.original.verify(&self.package)
    }

    /// Includes resource and media changes independent of the text revision.
    /// This reads file contents and belongs on explicit save/close paths.
    pub(crate) fn dirty(&self) -> bool {
        self.check(&self.baseline).is_err()
    }

    fn check(&self, expected: &Index) -> io::Result<storage::Verified> {
        self.lease.verify()?;
        let tree = verify_tree(&self.root, expected, &self.mode)?;
        self.lease.verify()?;
        Ok(tree)
    }

    #[cfg(test)]
    pub(crate) fn save(&mut self) -> Result<(), String> {
        self.commit(false)
    }

    /// An explicit save can request one rewrite. It grants no overwrite
    /// authority over an externally changed or replaced package.
    pub(crate) fn save_force(&mut self) -> Result<(), String> {
        self.commit(true)
    }

    fn commit(&mut self, force: bool) -> Result<(), String> {
        self.write(force, None)
            .map_err(|reason| format!("{reason} Package workspace: '{}'.", self.root.display()))
    }

    fn write(&mut self, force: bool, freeze: Option<freeze::Pending<'_>>) -> Result<(), String> {
        self.lease.verify().map_err(|e| e.to_string())?;
        if !force && !self.dirty() {
            return self.original.verify(&self.package);
        }
        let mut temp =
            NamedTempFile::new_in(self.package.parent().unwrap()).map_err(|e| e.to_string())?;
        let written = package::write_indexed(&self.root, temp.as_file_mut(), &self.mode)?;
        self.verify_freezes(&written, freeze)?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        let staged = temp.path().to_owned();
        let next = Version::staged(&temp).map_err(|e| e.to_string())?;
        reload::replace(
            temp,
            &self.package,
            || {
                // The writer selects referenced files. Never certify an
                // omitted file or a concurrent edit as safely persisted.
                self.check(&written).map_err(|e| e.to_string())?;
                next.verify(&staged)?;
                self.original.verify(&self.package)
            },
            |e| e.to_string(),
        )?;
        self.original = next;
        self.baseline = written;
        Ok(())
    }

    fn cleanup(&self) -> io::Result<()> {
        let tree = self.check(&self.baseline)?;
        // Delete only individually verified entries. A late arrival must
        // survive, even if it prevents an otherwise clean directory removal.
        tree.remove_links()?;
        for relative in self.baseline.keys() {
            fs::remove_file(self.root.join(relative))?;
        }
        drop(tree);
        for name in ["Media", ".velto-resources"] {
            if let Err(e) = fs::remove_dir(self.root.join(name))
                && e.kind() != ErrorKind::NotFound
            {
                return Err(e);
            }
        }
        Ok(())
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        // Never implicitly publish, discard a dirty tree or erase a recovery
        // directory just because the session is ending.
        if self.cleanup().is_ok() {
            self.lease.release();
        }
    }
}

#[cfg(test)]
mod tests;

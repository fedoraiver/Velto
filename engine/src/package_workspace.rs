//! Only an explicit package open may acquire a writable workspace. Its files
//! survive an interrupted session, but never become the authority on reopen.
mod draft;
mod freeze;
mod install;
pub(crate) mod recovery;
mod staging;
mod storage;
pub(crate) use staging::{Staging, WriteGuard};
pub(crate) use storage::{
    Version as MemberVersion, creation_receipt, regular as regular_member, verify_directory,
};

use crate::{media::access::Directories, package, reload};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind, Write},
    path::{Component, Path, PathBuf},
    sync::Arc,
};
use storage::{Lease, Version, verify_tree};
use tempfile::NamedTempFile;

pub(crate) fn pin_relink_directory(path: &Path) -> io::Result<fs::File> {
    storage::directory(path)
}

type Index = BTreeMap<PathBuf, [u8; 32]>;
const PROJECT: &str = "project.velto";

pub(crate) use velto_local::{check_destination, internal};

pub(crate) struct Workspace {
    package: PathBuf,
    original: Arc<Version>,
    lease: Option<Arc<Lease>>,
    root: PathBuf,
    project: PathBuf,
    mode: String,
    baseline: Index,
    origin: draft::Origin,
    _project_lock: crate::project_lock::ProjectLock,
    draft: Option<draft::Draft>,
    _interruption: Option<Box<recovery::Recovery>>,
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
    } else if cfg!(target_os = "macos") {
        " Keep the entire folder, including owner and drafts. Do not change permissions or delete it."
    } else {
        ""
    };
    format!(
        "{reason} Inspect the package workspace at '{}'.{hint} If no session is using it, move it aside to recover your files before reopening the package.",
        home.display()
    )
}

impl Workspace {
    fn open_clean(path: &Path) -> Result<Self, String> {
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
        let stage = storage::private_temp(parent, None).map_err(|e| e.to_string())?;
        let (mode, baseline) = package::unpack_indexed(&path, stage.path())?;
        original.verify(&path)?;
        let fresh = match storage::create_private_dir(&home) {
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
            origin: draft::Origin::read(&root, &baseline)?,
            package: path,
            original: Arc::new(original),
            lease: Some(Arc::new(lease)),
            root,
            project,
            mode,
            baseline,
            _project_lock: project_lock,
            draft: None,
            _interruption: None,
        })
    }

    // Keep transient relink staging outside the inventory, on the same volume.
    pub(crate) fn relink_stage(&self) -> io::Result<tempfile::TempDir> {
        self.lease().verify()?;
        storage::private_temp(
            self.root.parent().unwrap().parent().unwrap(),
            Some(".velto-relink-"),
        )
    }

    pub(crate) fn project(&self) -> &Path {
        &self.project
    }

    pub(crate) fn mode(&self) -> &str {
        &self.mode
    }

    pub(crate) fn matches_member(&self, path: &str, fingerprint: &str) -> bool {
        self.contains_media(path)
            && self.baseline.get(Path::new(path)).is_some_and(|hash| {
                format!("{:x}", sha2::digest::Output::<sha2::Sha256>::from(*hash)) == fingerprint
            })
    }

    pub(crate) fn contains_media(&self, path: &str) -> bool {
        path.starts_with("Media/") && self.baseline.contains_key(Path::new(path))
    }

    pub(crate) fn saved_history(&self) -> Result<Option<Vec<u8>>, String> {
        let original = self.original.verified_bytes(&self.package)?;
        package::verified_history(&original)
            .map(|o| o.map(Vec::from))
            .map_err(|e| e.to_string())
    }

    pub(crate) fn verify_original(&self) -> Result<(), String> {
        self.original.verify(&self.package)
    }

    /// Includes resource and media changes independent of the text revision.
    /// This reads file contents and belongs on explicit save/close paths.
    pub(crate) fn dirty(&self) -> bool {
        let base = self
            .draft
            .as_ref()
            .map_or(&self.baseline, |draft| &draft.base);
        self.check(base).is_err()
    }

    fn lease(&self) -> &Arc<Lease> {
        self.lease
            .as_ref()
            .expect("The workspace owns its lease until drop")
    }

    fn check(&self, expected: &Index) -> io::Result<storage::Verified> {
        self.lease().verify()?;
        let local;
        let expected = if let Some(draft) = &self.draft
            && draft.sparse
        {
            local = expected
                .iter()
                .filter(|(path, _)| !draft.borrowed(path))
                .map(|(path, hash)| (path.clone(), *hash))
                .collect();
            &local
        } else {
            expected
        };
        let tree = verify_tree(&self.root, expected, &self.mode)?;
        self.lease().verify()?;
        Ok(tree)
    }

    #[cfg(test)]
    pub(crate) fn save(&mut self) -> Result<(), String> {
        self.commit(false, None)
    }

    /// An explicit save can request one rewrite. It grants no overwrite
    /// authority over an externally changed or replaced package.
    #[cfg(test)]
    pub(crate) fn save_force(&mut self) -> Result<(), String> {
        self.commit(true, None)
    }

    /// A standalone workspace may have unsaved edits directly in its tree.
    /// Check the collected inventory against those files, not the old index.
    pub(crate) fn preview_save(&self, source: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
        self.check_writer()?;
        let (bytes, written) =
            package::preview(&self.root, &self.mode, None, &|name| self.root.join(name))
                .map_err(|e| e.to_string())?;
        // read_text strips one leading BOM and checks the raw bytes against
        // the digest streamed into this preview. Never stage a later edit in Git.
        if draft::read_text(&self.root, &written)? != source {
            return Err("The working project changed before the save preview.".into());
        }
        self.verify_freezes(&written, None)?;
        self.check(&self.physical_inventory(&written)?)
            .map_err(|e| e.to_string())?;
        Ok((self.original.verified_bytes(&self.package)?, bytes))
    }

    /// Refuse to publish a different working copy after Git preparation.
    pub(crate) fn save_previewed(&mut self, expected: &[u8]) -> Result<(), String> {
        self.commit(true, Some(expected))
    }

    fn commit(&mut self, force: bool, expected: Option<&[u8]>) -> Result<(), String> {
        self.write(force, None, expected)
            .map_err(|reason| format!("{reason} Package workspace: '{}'.", self.root.display()))
    }

    fn check_writer(&self) -> Result<(), String> {
        if self.draft.is_some() {
            return Err("Only the shared workspace can write the package.".into());
        }
        self.lease().verify().map_err(|e| e.to_string())
    }

    fn write(
        &mut self,
        force: bool,
        freeze: Option<freeze::Pending<'_>>,
        expected: Option<&[u8]>,
    ) -> Result<(), String> {
        self.check_writer()?;
        if !force && !self.dirty() {
            return self.original.verify(&self.package);
        }
        let mut temp =
            NamedTempFile::new_in(self.package.parent().unwrap()).map_err(|e| e.to_string())?;
        let written = package::write_indexed(&self.root, temp.as_file_mut(), &self.mode)?;
        self.verify_freezes(&written, freeze)?;
        let origin = self.origin.updated(&self.root, &written)?;
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        let staged = temp.path().to_owned();
        let next = Version::staged(&temp).map_err(|e| e.to_string())?;
        if expected.is_some_and(|bytes| !next.matches_bytes(bytes)) {
            return Err("The package changed after the save preview.".into());
        }
        let published = temp.as_file().try_clone().map_err(|e| e.to_string())?;
        self.commit_inventory(&written, || {
            reload::replace(
                temp,
                &self.package,
                || {
                    // Never certify an omitted file or a concurrent edit.
                    self.check(&written).map_err(|e| e.to_string())?;
                    next.verify(&staged)?;
                    self.original.verify(&self.package)
                },
                |e| e.to_string(),
            )
        })?;
        self.original = Arc::new(next.after_publish(published));
        self.origin = origin;
        self.baseline = written;
        Ok(())
    }

    fn cleanup(&self) -> io::Result<()> {
        let tree = self.check(&self.baseline)?;
        // Delete only individually verified entries. A late arrival must
        // survive, even if it prevents an otherwise clean directory removal.
        tree.remove_links()?;
        let _ = install::cleanup(&self.root);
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
        if let Some(draft) = self.draft.as_mut() {
            // The temporary directory is dropped after the lease and lock.
            // Never recursively delete a replacement at the checkout path.
            if self.lease.as_ref().unwrap().verify().is_err() {
                draft.home.disable_cleanup(true);
            } else {
                let _ = install::cleanup(&self.root);
            }
            return;
        }
        // Never implicitly publish, discard a dirty tree or erase a recovery
        // directory just because the session is ending.
        if self.cleanup().is_ok()
            && let Some(mut lease) = Arc::into_inner(self.lease.take().unwrap())
        {
            lease.release();
        }
    }
}

#[cfg(test)]
mod tests;

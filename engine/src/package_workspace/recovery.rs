//! An interrupted workspace is evidence for a private draft only. Its v1
//! owner binds a directory to a package path, never to a saved revision.
mod isolate;
mod snapshot;
#[cfg(test)]
mod tests;

use super::*;
use crate::project_lock::ProjectLock;
use serde_json::{Value, json};
use snapshot::Snapshot;
use std::fs::File;

type Members = BTreeMap<PathBuf, Vec<u8>>;

struct Locked {
    lease: Lease,
    tree: Snapshot,
}

pub(crate) struct Recovery {
    id: String,
    package: PathBuf,
    original: Version,
    parent: File,
    home: PathBuf,
    owner: Version,
    locked: Option<Locked>,
    _project_lock: ProjectLock,
    changes: Option<Vec<PathBuf>>,
}

fn error(e: io::Error) -> String {
    e.to_string()
}

impl Workspace {
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        let reason = match Self::open_clean(path) {
            Ok(workspace) => return Ok(workspace),
            Err(reason) => reason,
        };
        // Direct sessions have no recovery prompt. Keep both locks on the
        // original tree, work only from a separate verified extraction and
        // leave all recovery material in place for an authorized owner.
        let path = package_path(path).map_err(error)?;
        let Ok((mut workspace, recovery)) = Recovery::inspect(path, true) else {
            return Err(reason);
        };
        if !recovery.verify()?.tree.interrupted() {
            return Err(reason);
        }
        workspace._interruption = Some(Box::new(recovery));
        Ok(workspace)
    }

    /// The caller keeps the outer ProjectLock for the entire session.
    pub(crate) fn open_for_session(path: &Path) -> Result<(Self, Option<Recovery>), String> {
        let path = package_path(path).map_err(error)?;
        if internal(&path) {
            return Err("Choose a project outside the private package workspace.".into());
        }
        match Self::open_clean(&path) {
            Ok(workspace) => Ok((workspace, None)),
            Err(reason) => {
                // Never infer a recoverable conflict from an error message.
                // Reacquire both locks and check the entire tree independently.
                let (workspace, recovery) = Recovery::inspect(path, false).map_err(|_| reason)?;
                Ok((workspace, Some(recovery)))
            }
        }
    }

    fn saved_workspace(package: &Path) -> Result<Self, String> {
        let original = Version::read(package).map_err(error)?;
        let temp = storage::private_temp(package.parent().unwrap(), Some(".velto-session-"))
            .map_err(error)?;
        let mut lease = Lease::acquire(temp.path(), package, true).map_err(error)?;
        let root = temp.path().join("files");
        storage::create_private_dir(&root).map_err(error)?;
        lease.pin_tree().map_err(error)?;
        let (mode, baseline) = package::unpack_indexed(package, &root)?;
        let project = root.join(PROJECT);
        let project_lock = ProjectLock::acquire(&project)?;
        original.verify(package)?;
        lease.verify().map_err(error)?;
        verify_tree(&root, &baseline, "copy").map_err(error)?;
        // From here on only Workspace's verified, non-recursive cleanup applies.
        let _ = temp.keep();
        Ok(Self {
            origin: draft::Origin::read(&root, &baseline)?,
            package: package.to_owned(),
            original: original.into(),
            lease: Some(lease.into()),
            draft: None,
            _interruption: None,
            root,
            project,
            mode,
            baseline,
            _project_lock: project_lock,
        })
    }
}

impl Recovery {
    fn inspect(package: PathBuf, direct: bool) -> Result<(Workspace, Self), String> {
        let parent = storage::directory(package.parent().unwrap()).map_err(error)?;
        let home = package.with_added_extension("workspace");
        let root = home.join("files");
        let home_dir = storage::directory(&home).map_err(error)?;
        #[cfg(target_os = "macos")]
        velto_local::user_data::verify_private(&home_dir).map_err(error)?;
        // On Windows the byte-range lock prevents a second handle reading
        // the marker. Capture it before locking and check it again at handoff.
        let owner = snapshot::owner(&home).map_err(error)?;
        let mut lease = Lease::acquire(&home, &package, false).map_err(error)?;
        storage::verify_directory(&home, &home_dir).map_err(error)?;
        lease.pin_tree().map_err(error)?;
        let project = root.join(PROJECT);
        storage::regular(&project).map_err(error)?;
        let project_lock = ProjectLock::acquire(&project)?;
        let original = Version::read(&package).map_err(error)?;
        let workspace = Workspace::saved_workspace(&package)?;
        let mut tree = Snapshot::capture(&root)?;
        let changes = tree.changes(&root, &workspace, direct)?;
        let recovery = Self {
            id: format!("{:032x}", rand::random::<u128>()),
            package,
            original,
            parent,
            home,
            owner,
            locked: Some(Locked { lease, tree }),
            _project_lock: project_lock,
            changes,
        };
        recovery.verify()?;
        Ok((workspace, recovery))
    }

    /// Safe to display to an authorized desktop. No source, member names,
    /// linkage targets or filesystem paths are part of the ticket.
    pub(crate) fn summary(&self) -> Value {
        let available = self.changes.is_some() && self.locked.is_some();
        json!({
            "id": self.id,
            "can_restore": available,
            "can_save_copy": available,
            "base_verified": false,
        })
    }

    fn verify(&self) -> Result<&Locked, String> {
        let locked = self
            .locked
            .as_ref()
            .ok_or("Expired workspace recovery ticket.")?;
        storage::verify_directory(self.package.parent().unwrap(), &self.parent).map_err(error)?;
        if package_path(&self.package).map_err(error)? != self.package {
            return Err("The package path changed during recovery.".into());
        }
        locked.lease.verify().map_err(error)?;
        #[cfg(not(windows))]
        self.owner.verify(&self.home.join("owner"))?;
        locked.tree.verify(&self.home.join("files"))?;
        locked.lease.verify().map_err(error)?;
        self.original.verify(&self.package)?;
        Ok(locked)
    }

    /// Only for an isolated, copy-only draft. The source is separate from
    /// the relative member overlay. No path here grants external file access.
    pub(crate) fn candidate(&self) -> Result<(String, Members), String> {
        let paths = self
            .changes
            .as_ref()
            .ok_or("No verified recovery candidate.")?;
        let tree = &self.verify()?.tree;
        let root = self.home.join("files");
        let source = tree.source(&root)?;
        let mut members = Members::new();
        for path in paths {
            members.insert(path.clone(), tree.bytes(&root, path)?);
        }
        self.verify()?;
        Ok((source, members))
    }

    /// Call only after explicit confirmation to use the saved package or
    /// after successfully retaining the recovered draft. Never delete either.
    pub(crate) fn preserve(&mut self) -> Result<PathBuf, String> {
        let target = self.home.with_file_name(format!(
            "Recovered-{:032x}.veltopack.workspace",
            rand::random::<u128>()
        ));
        self.verify()?;
        isolate::move_exclusive(self, &target).map_err(error)?;
        self.locked = None;
        Ok(target)
    }
}

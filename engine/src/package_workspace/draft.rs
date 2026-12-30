//! An actor's checkout holds mutable files and newly generated media.
//! Shared media never becomes a grant to open arbitrary user files.
mod identity;
mod publish;
mod snapshot;
#[cfg(test)]
mod tests;

use super::*;
use crate::resource_pool::PackagePool;
pub(super) use identity::Origin;
use sha2::{Digest, Sha256};
use std::{io::Read, sync::Weak};
use tempfile::TempDir;

type Entries = BTreeMap<PathBuf, Vec<u8>>;

pub(super) struct Draft {
    pub(super) home: TempDir,
    pub(super) base: Index,
    pub(super) sparse: bool,
    parent: Weak<Lease>,
    shared_root: PathBuf,
    links: Option<package::links::Manifest>,
}

impl Draft {
    pub(super) fn borrowed(&self, key: &Path) -> bool {
        self.sparse && key.starts_with("Media") && self.base.contains_key(key)
    }

    fn parent(&self) -> io::Result<Arc<Lease>> {
        let lease = self
            .parent
            .upgrade()
            .ok_or_else(|| io::Error::other("The shared workspace has closed."))?;
        lease.verify()?;
        Ok(lease)
    }

    // Relinking can move an original. It cannot grant access to a new
    // package path or change the identity of the referenced bytes.
    fn check_links(&self, root: &Path, index: &Index) -> Result<(), String> {
        let key = Path::new(package::LINKS);
        if index.get(key) == self.base.get(key) {
            return Ok(());
        }
        let old = self.links.as_ref().ok_or("Unexpected draft media links.")?;
        let bytes = read_member(
            root,
            key,
            index.get(key).ok_or("Missing draft media links.")?,
        )?;
        let next =
            package::links::Manifest::decode(&bytes, old.files.iter().map(|f| f.path.as_str()))
                .map_err(error)?;
        for (before, after) in old.files.iter().zip(&next.files) {
            if before.path != after.path
                || before.bytes != after.bytes
                || before.fingerprint != after.fingerprint
                || internal(Path::new(&after.source.replace('\\', "/")))
            {
                return Err(
                    "A draft link changed its media identity or targets private storage.".into(),
                );
            }
        }
        Ok(())
    }
}

fn error(e: io::Error) -> String {
    e.to_string()
}

fn manifest(key: &Path) -> bool {
    key.starts_with(".velto-resources") && key.extension().is_some_and(|ext| ext == "json")
}

fn read_text(root: &Path, index: &Index) -> Result<String, String> {
    let key = Path::new(PROJECT);
    let data = read_member(root, key, &index[key])?;
    let bytes = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|e| e.to_string())
}

// Reopen only selected, bounded members. A hash from the inventory must
// still describe the actual bytes returned to the caller.
fn read_member(root: &Path, key: &Path, expected: &[u8; 32]) -> Result<Vec<u8>, String> {
    let path = root.join(key);
    let parent = path.parent().unwrap();
    let guard = storage::directory(parent).map_err(error)?;
    let file = storage::regular(&path).map_err(error)?;
    let len = file.metadata().map_err(error)?.len();
    let limit = if key.starts_with("Media") {
        crate::media::access::MAX_BYTES
    } else if key == Path::new(PROJECT) {
        4 * 1024 * 1024
    } else {
        64 * 1024 * 1024
    };
    if len > limit {
        return Err("A workspace member exceeds its size limit.".into());
    }
    let mut data = Vec::new();
    file.take(len + 1).read_to_end(&mut data).map_err(error)?;
    storage::verify_directory(parent, &guard).map_err(error)?;
    if data.len() as u64 != len || Sha256::digest(&data)[..] != expected[..] {
        return Err("A workspace member changed during collection.".into());
    }
    Ok(data)
}

impl Workspace {
    pub(crate) fn fork_draft(&self, desktop: bool) -> Result<Self, String> {
        if self.draft.is_some() {
            return Err("A draft must start from the shared workspace.".into());
        }
        self.verify_original()?;
        self.fork_indexed(desktop, &self.baseline, &self.baseline)
    }

    fn fork_indexed(&self, desktop: bool, index: &Index, physical: &Index) -> Result<Self, String> {
        let _tree = self.check(physical).map_err(error)?;
        let mut builder = tempfile::Builder::new();
        builder
            .prefix(".velto-draft-")
            .suffix(".veltopack.workspace");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let parent = std::env::temp_dir().canonicalize().map_err(error)?;
        Directories::new(vec![parent.clone()]).map_err(error)?;
        let home = builder.tempdir_in(parent).map_err(error)?;
        let mut lease = Lease::acquire(home.path(), &self.package, true).map_err(error)?;
        let root = home.path().join("files");
        fs::create_dir(&root).map_err(error)?;
        lease.pin_tree().map_err(error)?;
        fs::create_dir(root.join("Media")).map_err(error)?;
        let mut links = None;
        for (key, hash) in index {
            if !desktop && key.starts_with("Media") {
                continue;
            }
            let path = root.join(key);
            let directory = path.parent().unwrap();
            if key.starts_with(".velto-resources") {
                fs::create_dir_all(directory).map_err(error)?;
            }
            let _guard = storage::directory(directory).map_err(error)?;
            let mut output = fs::File::create_new(path).map_err(error)?;
            if key.starts_with("Media") {
                // Only the desktop materializes these members. Bound memory
                // independently of file size and verify the copy below.
                let input = storage::regular(&self.root.join(key)).map_err(error)?;
                let limit = crate::media::access::MAX_BYTES;
                if io::copy(&mut input.take(limit + 1), &mut output).map_err(error)? > limit {
                    return Err("A package media member exceeds its size limit.".into());
                }
            } else {
                let data = read_member(&self.root, key, hash)?;
                output.write_all(&data).map_err(error)?;
                if key == Path::new(package::LINKS) {
                    links = Some(serde_json::from_slice(&data).map_err(|e| e.to_string())?);
                }
            }
        }
        self.lease().verify().map_err(error)?;
        let project = root.join(PROJECT);
        let lock = crate::project_lock::ProjectLock::acquire(&project)?;
        let workspace = Self {
            package: self.package.clone(),
            original: Arc::clone(&self.original),
            lease: Some(Arc::new(lease)),
            root,
            project,
            mode: self.mode.clone(),
            origin: self.origin.clone(),
            baseline: index.clone(),
            _project_lock: lock,
            draft: Some(Draft {
                home,
                base: index.clone(),
                sparse: !desktop,
                parent: Arc::downgrade(self.lease()),
                shared_root: self.root.clone(),
                links,
            }),
        };
        workspace.check(&workspace.baseline).map_err(error)?;
        Ok(workspace)
    }

    pub(crate) fn base_manifest(&self) -> Option<&[u8]> {
        self.draft.as_ref()?;
        self.origin.pool.as_deref().map(Vec::as_slice)
    }

    // A newly opened checkout has today's resource inventory, not necessarily
    // the one against which a retained draft produced its private delta.
    pub(crate) fn base_resource_digest(&self) -> [u8; 32] {
        let index = self.draft.as_ref().map_or(&self.baseline, |d| &d.base);
        let mut digest = Sha256::new();
        for (path, hash) in index {
            if path != Path::new(PROJECT) {
                let (path, hash) = if manifest(path) {
                    self.origin
                        .canonical_pool
                        .as_ref()
                        .map_or((path, hash), |(key, hash)| (key, hash))
                } else {
                    (path, hash)
                };
                let name = path.as_os_str().as_encoded_bytes();
                digest.update((name.len() as u64).to_le_bytes());
                digest.update(name);
                digest.update(hash);
            }
        }
        digest.finalize().into()
    }

    fn fork_of(&self, shared: &Self) -> bool {
        shared.draft.is_none()
            && self.package == shared.package
            && self.mode == shared.mode
            && self
                .draft
                .as_ref()
                .is_some_and(|draft| draft.parent.ptr_eq(&Arc::downgrade(shared.lease())))
    }

    pub(crate) fn can_rebase_resources(&self, shared: &Self) -> bool {
        self.fork_of(shared)
            && self.origin.id == shared.origin.id
            && self.base_resource_digest() == shared.base_resource_digest()
    }

    /// Advance only the outer file receipt. A stale actor still owns its
    /// original comparison base, resource versions and private edits.
    pub(crate) fn refresh_draft_origin(&mut self, shared: &Self) -> Result<(), String> {
        if !self.fork_of(shared) {
            return Err("The draft belongs to a different workspace.".into());
        }
        shared.verify_original()?;
        shared.check(&shared.baseline).map_err(error)?;
        self.lease().verify().map_err(error)?;
        self.original = Arc::clone(&shared.original);
        Ok(())
    }

    pub(super) fn member_root(&self, name: &str) -> &Path {
        if let Some(draft) = &self.draft
            && draft.borrowed(Path::new(name))
        {
            &draft.shared_root
        } else {
            &self.root
        }
    }

    pub(super) fn media_lease(&self, name: &str) -> io::Result<Arc<Lease>> {
        if let Some(draft) = &self.draft
            && draft.borrowed(Path::new(name))
        {
            draft.parent()
        } else {
            Ok(Arc::clone(self.lease()))
        }
    }

    pub(super) fn check_draft_freeze(&self, path: &str, bytes: u64) -> Result<(), String> {
        let parent = self.draft.as_ref().unwrap().parent().map_err(error)?;
        package::check_draft_freeze(&self.root, &self.mode, path, bytes, &|name| {
            self.member_root(name).join(name)
        })
        .map_err(error)?;
        parent.verify().map_err(error)
    }

    pub(super) fn draft_index(&self, accepted: &Index) -> Result<Index, String> {
        self.draft.as_ref().ok_or("Expected a private draft.")?;
        self.working_inventory(accepted).map(|(index, _)| index)
    }

    fn working_inventory(&self, accepted: &Index) -> Result<(Index, Index), String> {
        let parent = self
            .draft
            .as_ref()
            .map(Draft::parent)
            .transpose()
            .map_err(error)?;
        self.lease().verify().map_err(error)?;
        let index = package::draft_index(
            &self.root,
            &self.mode,
            &|name| self.member_root(name).join(name),
            accepted,
        )
        .map_err(error)?;
        let physical = self.physical_inventory(&index)?;
        if accepted.iter().any(|(key, hash)| {
            !physical.contains_key(key)
                || ((key.starts_with("Media") || key.extension().is_some_and(|ext| ext == "blob"))
                    && index.get(key) != Some(hash))
        }) {
            return Err("A retained draft member was changed or removed.".into());
        }
        if let Some(draft) = &self.draft {
            draft.check_links(&self.root, &index)?;
            if !self.project_id_persisted() {
                for (key, hash) in &index {
                    if draft.borrowed(key) {
                        storage::verify_member(&draft.shared_root, key, hash).map_err(error)?;
                    }
                }
            }
        }
        self.check(&physical).map_err(error)?;
        if let Some(parent) = parent {
            parent.verify().map_err(error)?;
        }
        Ok((index, physical))
    }

    pub(crate) fn draft_entries(&self) -> Result<Entries, String> {
        let base = &self.draft.as_ref().ok_or("Expected a private draft.")?.base;
        let (index, physical) = self.working_inventory(&self.baseline)?;
        let mut entries = Entries::new();
        for (key, hash) in &index {
            if key != Path::new(PROJECT) && base.get(key) != Some(hash) {
                entries.insert(key.clone(), read_member(&self.root, key, hash)?);
            }
        }
        self.check(&physical).map_err(error)?;
        Ok(entries)
    }
}

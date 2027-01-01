//! The package lease serializes sessions. Keep a separate, non-replaced lock
//! for the full read, publish or discard, including immutable object cleanup.
use super::{
    Location, Outcome, Path, access, journal, limit, local_root, part_id, platform, unavailable,
};
#[cfg(target_os = "macos")]
use crate::session::managed::macos::{Directory, Stamp as Part};
use crate::{package_workspace, session::templates};
#[cfg(not(target_os = "macos"))]
#[path = "directory.rs"]
mod directory;
#[cfg(not(target_os = "macos"))]
use directory::Directory;
#[cfg(not(target_os = "macos"))]
type Part = File;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, ErrorKind},
};

const HEAD: &str = "manifest";
const LOCK: &str = "lock";
pub(super) const OVERHEAD: usize = 4096;

fn failed(_: io::Error) -> (&'static str, String) {
    ("io", "Cannot access the private draft store.".into())
}

fn changed() -> (&'static str, String) {
    (
        "conflict",
        "The private draft store is busy or has changed.".into(),
    )
}

pub(super) fn scope(package: &Path, project_id: &str, actor: &str) -> Outcome<String> {
    if !crate::format::identifier(project_id)
        || !crate::format::identifier(actor)
        || !package
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("veltopack"))
        || package_workspace::internal(package)
    {
        return Err(unavailable());
    }
    templates::check_destination(package)?;
    let path = std::path::absolute(package).map_err(failed)?;
    let parent = path.parent().ok_or_else(unavailable)?;
    for ancestor in parent.ancestors() {
        let meta = ancestor.symlink_metadata().map_err(failed)?;
        if templates::linked(&meta) || !meta.is_dir() {
            return Err(unavailable());
        }
    }
    access::Directories::new(vec![parent.to_owned()]).map_err(failed)?;
    let file = regular(&path)?.ok_or_else(unavailable)?;
    let canonical = path.canonicalize().map_err(failed)?;
    access::check_handle(&file, &canonical).map_err(failed)?;
    let key = Sha256::new_with_prefix(b"Velto.Drafts.v1")
        .chain_update(Sha256::digest(canonical.as_os_str().as_encoded_bytes()))
        .chain_update(project_id)
        .chain_update([0])
        .chain_update(actor)
        .finalize();
    Ok(format!("{key:x}"))
}

fn open(path: &Path, directory: bool) -> Outcome<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open reparse points themselves. Deny delete sharing on pinned
        // directories and deny writes on existing data files.
        options
            .share_mode(if directory { 3 } else { 1 })
            .custom_flags(0x0020_0000 | if directory { 0x0200_0000 } else { 0 });
        if directory {
            options.access_mode(0x80); // FILE_READ_ATTRIBUTES
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = options.open(path).map_err(failed)?;
    let meta = file.metadata().map_err(failed)?;
    if templates::linked(&meta) || (directory && !meta.is_dir()) || (!directory && !meta.is_file())
    {
        return Err(unavailable());
    }
    if !directory {
        access::check_published(&file, path).map_err(failed)?;
    }
    Ok(file)
}

fn regular(path: &Path) -> Outcome<Option<File>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(failed(e)),
        Ok(meta) if !meta.is_file() || templates::linked(&meta) => Err(unavailable()),
        Ok(_) => open(path, false).map(Some),
    }
}

pub(super) struct Store {
    directory: Directory,
    scope: String,
    lock: File,
}

impl Store {
    pub(super) fn open(
        location: &Location,
        package: &Path,
        scope: &str,
        create: bool,
    ) -> Outcome<Option<Self>> {
        // An explicit location must never bypass the platform protection gate.
        if !cfg!(any(
            test,
            target_os = "macos",
            all(windows, target_arch = "x86_64")
        )) {
            return Err(unavailable());
        }
        let root = match location {
            Location::Local => local_root()?,
            Location::BesidePackage => std::path::absolute(package)
                .map_err(failed)?
                .parent()
                .ok_or_else(unavailable)?
                .to_owned(),
            Location::Custom(path) => path.clone(),
        };
        templates::check_destination(&root)?;
        if !super::hex(scope) || !root.is_absolute() || package_workspace::internal(&root) {
            return Err(unavailable());
        }
        access::Directories::new(vec![root.clone()]).map_err(failed)?;
        let Some(directory) = Directory::open(&root, &["Velto", "Drafts.v1", scope], create)?
        else {
            return Ok(None);
        };
        let lock = directory.file(LOCK, create)?.ok_or_else(unavailable)?;
        lock.try_lock().map_err(|_| changed())?;
        if lock.metadata().map_err(failed)?.len() != 0 {
            return Err(unavailable());
        }
        Ok(Some(Self {
            directory,
            scope: scope.to_owned(),
            lock,
        }))
    }

    fn head(&self) -> Outcome<Option<Vec<u8>>> {
        Ok(self
            .directory
            .read(HEAD, journal::MAX_HEAD)?
            .map(|(_, bytes)| bytes))
    }

    pub(super) fn current(&self) -> Outcome<(Option<Vec<u8>>, journal::Journal)> {
        let original = self.head()?;
        let journal = journal::Journal::read(&self.scope, original.as_deref())?;
        Ok((original, journal))
    }

    pub(super) fn verify(
        &self,
        original: &Option<Vec<u8>>,
        package: &Path,
        project_id: &str,
        actor: &str,
    ) -> Outcome<()> {
        self.directory.verify_file(LOCK, &self.lock)?;
        if scope(package, project_id, actor)? != self.scope || self.head()? != *original {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn read_part(&self, id: &str, len: usize) -> Outcome<(Part, Vec<u8>)> {
        let (file, mut bytes) = self
            .directory
            .read(id, len + id.len() + OVERHEAD)?
            .ok_or_else(unavailable)?;
        let mut plain = platform::protect(&mut bytes, false)?;
        if plain.len() != len + id.len()
            || !plain.ends_with(id.as_bytes())
            || part_id(&self.scope, &plain[..len]) != id
        {
            return Err(unavailable());
        }
        plain.truncate(len);
        Ok((file, plain))
    }

    #[cfg(target_os = "macos")]
    pub(super) fn verify_part(&self, id: &str, expected: &Part) -> Outcome<()> {
        let file = self.directory.file(id, false)?.ok_or_else(changed)?;
        if Part::read(&file)? != *expected {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn stage(&self, id: &str, bytes: &[u8]) -> Outcome<bool> {
        // read_part checks the published bytes before the manifest can refer to them.
        if self.directory.file(id, false)?.is_some() {
            return Ok(false);
        }
        let mut plain = [bytes, id.as_bytes()].concat();
        let protected = platform::protect(&mut plain, true)?;
        if protected.len() > plain.len() + OVERHEAD {
            return Err(limit());
        }
        self.directory.publish(id, &protected, false, || Ok(()))?;
        Ok(true)
    }

    pub(super) fn publish(
        &self,
        protected: &[u8],
        replace: bool,
        verify: impl FnMut() -> Outcome<()>,
    ) -> Outcome<()> {
        if protected.is_empty() || protected.len() > journal::MAX_HEAD {
            return Err(limit());
        }
        self.directory.publish(HEAD, protected, replace, verify)
    }

    pub(super) fn remove_head(&self) -> Outcome<()> {
        self.directory.remove(HEAD)
    }

    // Cleanup cannot roll back a committed manifest. Never walk the directory
    // or act on an unverified name supplied by another Actor.
    pub(super) fn cleanup<'a>(&self, ids: impl IntoIterator<Item = &'a str>) {
        for id in ids {
            let _ = self.directory.remove(id);
        }
    }
}

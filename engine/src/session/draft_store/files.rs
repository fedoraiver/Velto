//! The package lease serializes sessions. Keep a separate, non-replaced lock
//! for the full read, publish or discard, including immutable object cleanup.
use super::{
    Location, Outcome, Path, PathBuf, access, journal, limit, local_root, part_id, platform,
    unavailable,
};
use crate::{package_workspace, reload, session::templates};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
};
use tempfile::NamedTempFile;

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

fn read(path: &Path, max: usize) -> Outcome<Option<(File, Vec<u8>)>> {
    let Some(file) = regular(path)? else {
        return Ok(None);
    };
    let size = file.metadata().map_err(failed)?.len();
    if size == 0 || size > max as u64 {
        return Err(unavailable());
    }
    let mut bytes = Vec::with_capacity(size as usize + 1);
    (&file)
        .take(size + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if bytes.len() as u64 != size {
        return Err(changed());
    }
    access::check_published(&file, path).map_err(failed)?;
    Ok(Some((file, bytes)))
}

fn temporary(root: &Path, protected: &[u8]) -> Outcome<NamedTempFile> {
    let mut file = NamedTempFile::new_in(root).map_err(failed)?;
    file.write_all(protected).map_err(failed)?;
    file.as_file().sync_all().map_err(failed)?;
    access::check_published(file.as_file(), file.path()).map_err(failed)?;
    Ok(file)
}

pub(super) struct Store {
    root: PathBuf,
    scope: String,
    lock: File,
    _directories: Vec<File>,
}

impl Store {
    pub(super) fn open(
        location: &Location,
        package: &Path,
        scope: &str,
        create: bool,
    ) -> Outcome<Option<Self>> {
        // An explicit location must never bypass the platform protection gate.
        if !cfg!(any(test, all(windows, target_arch = "x86_64"))) {
            return Err(unavailable());
        }
        let mut root = match location {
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
        let mut directories = Vec::new();
        for path in root.ancestors().collect::<Vec<_>>().into_iter().rev() {
            directories.push(open(path, true)?);
        }
        for name in ["Velto", "Drafts.v1", scope] {
            root.push(name);
            if create
                && let Err(e) = fs::create_dir(&root)
                && e.kind() != ErrorKind::AlreadyExists
            {
                return Err(failed(e));
            }
            match root.symlink_metadata() {
                Err(e) if !create && e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(failed(e)),
                Ok(meta) if templates::linked(&meta) || !meta.is_dir() => return Err(unavailable()),
                Ok(_) => directories.push(open(&root, true)?),
            }
        }
        access::Directories::new(vec![root.clone()]).map_err(failed)?;
        let path = root.join(LOCK);
        if create
            && let Err(e) = File::create_new(&path)
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(failed(e));
        }
        let lock = regular(&path)?.ok_or_else(unavailable)?;
        lock.try_lock().map_err(|_| changed())?;
        if lock.metadata().map_err(failed)?.len() != 0 {
            return Err(unavailable());
        }
        Ok(Some(Self {
            root,
            scope: scope.to_owned(),
            lock,
            _directories: directories,
        }))
    }

    fn head(&self) -> Outcome<Option<Vec<u8>>> {
        Ok(read(&self.root.join(HEAD), journal::MAX_HEAD)?.map(|(_, bytes)| bytes))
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
        access::check_published(&self.lock, &self.root.join(LOCK)).map_err(failed)?;
        if scope(package, project_id, actor)? != self.scope || self.head()? != *original {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn read_part(&self, id: &str, len: usize) -> Outcome<(File, Vec<u8>)> {
        let (file, mut bytes) =
            read(&self.root.join(id), len + id.len() + OVERHEAD)?.ok_or_else(unavailable)?;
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

    pub(super) fn stage(&self, id: &str, bytes: &[u8]) -> Outcome<bool> {
        let path = self.root.join(id);
        // Both existing and newly published objects are opened and verified
        // by read_part before committing any references.
        match path.symlink_metadata() {
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(failed(e)),
        }
        let mut plain = [bytes, id.as_bytes()].concat();
        let protected = platform::protect(&mut plain, true)?;
        if protected.len() > plain.len() + OVERHEAD {
            return Err(limit());
        }
        let temp = temporary(&self.root, &protected)?;
        temp.persist_noclobber(path).map_err(|e| failed(e.error))?;
        Ok(true)
    }

    pub(super) fn publish(
        &self,
        protected: &[u8],
        replace: bool,
        mut verify: impl FnMut() -> Outcome<()>,
    ) -> Outcome<()> {
        if protected.is_empty() || protected.len() > journal::MAX_HEAD {
            return Err(limit());
        }
        let temp = temporary(&self.root, protected)?;
        let path = self.root.join(HEAD);
        let staged = temp.as_file().try_clone().map_err(failed)?;
        let name = temp.path().to_owned();
        let mut check = || {
            access::check_published(&staged, &name).map_err(failed)?;
            verify()
        };
        if replace {
            reload::replace(temp, &path, check, failed)
        } else {
            check()?;
            temp.persist_noclobber(path).map_err(|e| failed(e.error))?;
            Ok(())
        }
    }

    pub(super) fn remove_head(&self) -> Outcome<()> {
        fs::remove_file(self.root.join(HEAD)).map_err(failed)
    }

    // Cleanup cannot roll back a committed manifest. Never walk the directory
    // or act on an unverified name supplied by another Actor.
    pub(super) fn cleanup<'a>(&self, ids: impl IntoIterator<Item = &'a str>) {
        for id in ids {
            let path = self.root.join(id);
            if let Ok(Some(file)) = regular(&path) {
                drop(file);
                let _ = fs::remove_file(path);
            }
        }
    }
}

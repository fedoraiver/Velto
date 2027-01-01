//! Windows keeps directories pinned by denying delete sharing. Portable unit
//! tests outside macOS use the same path-based publication implementation.
use super::{File, Outcome, Path, access, changed, failed, open, regular, templates, unavailable};
use crate::reload;
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::PathBuf,
};
use tempfile::NamedTempFile;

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

pub(super) struct Directory {
    root: PathBuf,
    _directories: Vec<File>,
}

impl Directory {
    pub(super) fn open(parent: &Path, names: &[&str], create: bool) -> Outcome<Option<Self>> {
        let mut root = parent.to_owned();
        let mut directories = Vec::new();
        for path in root.ancestors().collect::<Vec<_>>().into_iter().rev() {
            directories.push(open(path, true)?);
        }
        for name in names {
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
        Ok(Some(Self {
            root,
            _directories: directories,
        }))
    }

    pub(super) fn file(&self, name: &str, create: bool) -> Outcome<Option<File>> {
        let path = self.root.join(name);
        if create
            && let Err(e) = File::create_new(&path)
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(failed(e));
        }
        regular(&path)
    }

    pub(super) fn read(&self, name: &str, max: usize) -> Outcome<Option<(File, Vec<u8>)>> {
        read(&self.root.join(name), max)
    }

    pub(super) fn verify_file(&self, name: &str, file: &File) -> Outcome<()> {
        access::check_published(file, &self.root.join(name)).map_err(failed)
    }

    pub(super) fn publish(
        &self,
        target: &str,
        protected: &[u8],
        replace: bool,
        mut verify: impl FnMut() -> Outcome<()>,
    ) -> Outcome<()> {
        let temp = temporary(&self.root, protected)?;
        let path = self.root.join(target);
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

    pub(super) fn remove(&self, name: &str) -> Outcome<()> {
        let path = self.root.join(name);
        let file = regular(&path)?.ok_or_else(unavailable)?;
        drop(file);
        fs::remove_file(path).map_err(failed)
    }
}

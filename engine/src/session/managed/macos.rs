//! macOS allows an open directory to be renamed. Keep all mutations relative
//! to verified descriptors, and check their names again before publication.
use crate::{media::access, package_workspace, session::Outcome};
use rustix::{
    fs::{
        AtFlags, Mode, OFlags, RenameFlags, mkdirat, open, openat, renameat, renameat_with,
        unlinkat,
    },
    io::Errno,
};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use velto_local::user_data::verify_private;

#[cfg(not(test))]
pub(in crate::session) use velto_local::user_data::protect;

#[cfg(test)]
pub(in crate::session) fn protect(bytes: &mut [u8], encrypt: bool) -> io::Result<Vec<u8>> {
    use velto_local::user_data::ProtectionKey;
    // Exercise the real platform codec with no access to the login account.
    thread_local! {
        static KEY: ProtectionKey = ProtectionKey::generate().unwrap();
    }
    KEY.with(|key| key.protect(bytes, encrypt))
}

fn denied() -> (&'static str, String) {
    (
        "denied",
        "Cannot verify the private session directory or file.".into(),
    )
}

fn failed(_: impl Into<io::Error>) -> (&'static str, String) {
    denied()
}

fn simple(name: &str) -> Outcome<()> {
    if name.is_empty() || matches!(name, "." | "..") || name.contains('/') {
        return Err(denied());
    }
    Ok(())
}

pub(in crate::session) struct Directory {
    path: PathBuf,
    pins: Vec<File>,
}

// A macOS descriptor cannot prevent another writer from replacing its name.
// Keep evidence for every verified part without consuming one fd per part.
#[derive(PartialEq, Eq)]
pub(in crate::session) struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    changed: (i64, i64),
    modified: (i64, i64),
}

impl Stamp {
    pub(in crate::session) fn read(file: &File) -> Outcome<Self> {
        let meta = file.metadata().map_err(failed)?;
        Ok(Self {
            device: meta.dev(),
            inode: meta.ino(),
            size: meta.len(),
            changed: (meta.ctime(), meta.ctime_nsec()),
            modified: (meta.mtime(), meta.mtime_nsec()),
        })
    }
}

impl Directory {
    pub(in crate::session) fn open(
        parent: &Path,
        names: &[&str],
        create: bool,
    ) -> Outcome<Option<Self>> {
        access::Directories::new(vec![parent.to_owned()]).map_err(failed)?;
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let mut pins = vec![File::from(
            open(parent, flags, Mode::empty()).map_err(failed)?,
        )];
        let mut path = parent.to_owned();
        for &name in names {
            simple(name)?;
            let dir = pins.last().unwrap();
            if create
                && let Err(e) = mkdirat(dir, name, Mode::RWXU)
                && e != Errno::EXIST
            {
                return Err(failed(e));
            }
            let child = match openat(dir, name, flags, Mode::empty()) {
                Err(Errno::NOENT) if !create => return Ok(None),
                result => File::from(result.map_err(failed)?),
            };
            verify_private(&child).map_err(failed)?;
            path.push(name);
            pins.push(child);
        }
        let directory = Self { path, pins };
        directory.verify()?;
        Ok(Some(directory))
    }

    fn dir(&self) -> &File {
        self.pins.last().unwrap()
    }

    fn verify(&self) -> Outcome<()> {
        for (file, path) in self.pins.iter().rev().zip(self.path.ancestors()) {
            package_workspace::verify_directory(path, file).map_err(failed)?;
        }
        // The location itself may be a shared package or custom folder.
        // Only the private descendants are owned by Velto.
        for dir in &self.pins[1..] {
            verify_private(dir).map_err(failed)?;
        }
        Ok(())
    }

    pub(in crate::session) fn verify_file(&self, name: &str, file: &File) -> Outcome<()> {
        self.verify()?;
        verify_private(file).map_err(failed)?;
        access::check_published(file, &self.path.join(name)).map_err(failed)
    }

    pub(in crate::session) fn file(&self, name: &str, create: bool) -> Outcome<Option<File>> {
        simple(name)?;
        let mut flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        if create {
            flags |= OFlags::CREATE;
        }
        let file = match openat(self.dir(), name, flags, Mode::RUSR | Mode::WUSR) {
            Err(Errno::NOENT) if !create => {
                self.verify()?;
                return Ok(None);
            }
            result => File::from(result.map_err(failed)?),
        };
        self.verify_file(name, &file)?;
        Ok(Some(file))
    }

    pub(in crate::session) fn read(
        &self,
        name: &str,
        max: usize,
    ) -> Outcome<Option<(Stamp, Vec<u8>)>> {
        let Some(file) = self.file(name, false)? else {
            return Ok(None);
        };
        let stamp = Stamp::read(&file)?;
        let size = stamp.size;
        if size == 0 || size > max as u64 {
            return Err(denied());
        }
        let mut bytes = Vec::with_capacity(size as usize + 1);
        (&file)
            .take(size + 1)
            .read_to_end(&mut bytes)
            .map_err(failed)?;
        if bytes.len() as u64 != size || Stamp::read(&file)? != stamp {
            return Err(denied());
        }
        self.verify_file(name, &file)?;
        Ok(Some((stamp, bytes)))
    }

    pub(in crate::session) fn publish(
        &self,
        name: &str,
        bytes: &[u8],
        replace: bool,
        verify: impl FnOnce() -> Outcome<()>,
    ) -> Outcome<()> {
        simple(name)?;
        self.verify()?;
        let dir = self.dir();
        let temp = format!(".stage-{:032x}", rand::random::<u128>());
        let mut file = File::from(
            openat(
                dir,
                temp.as_str(),
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW,
                Mode::RUSR | Mode::WUSR,
            )
            .map_err(failed)?,
        );
        let result = (|| {
            self.verify_file(&temp, &file)?;
            file.write_all(bytes).map_err(failed)?;
            file.sync_all().map_err(failed)?;
            verify()?;
            self.verify_file(&temp, &file)?;
            if replace {
                renameat(dir, temp.as_str(), dir, name)
            } else {
                renameat_with(dir, temp.as_str(), dir, name, RenameFlags::NOREPLACE)
            }
            .map_err(failed)
        })();
        if result.is_err() && self.verify_file(&temp, &file).is_ok() {
            let _ = unlinkat(dir, temp.as_str(), AtFlags::empty());
        }
        result
    }

    pub(in crate::session) fn remove(&self, name: &str) -> Outcome<()> {
        let _pin = self.file(name, false)?.ok_or_else(denied)?;
        unlinkat(self.dir(), name, AtFlags::empty()).map_err(failed)
    }
}

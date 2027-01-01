//! Only the elected Manager replaces this file. A copied file must not expose
//! control tokens, and damaged or redirected records must never look empty.
use super::Registration;
use rustix::fs::{AtFlags, Mode, OFlags, open, openat, renameat, unlinkat};
use std::{
    cell::RefCell,
    fs::File,
    io::{self, Read, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use velto_local::{
    manager::directory,
    user_data::{protect, verify_private},
};

const LIMIT: u64 = 8 * 1024 * 1024;
const NAME: &str = "sessions";
const READ: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

pub(super) struct Registry {
    root: PathBuf,
    dir: File,
    previous: RefCell<Option<Snapshot>>,
}

#[derive(PartialEq)]
struct Snapshot {
    identity: (u64, u64),
    bytes: Vec<u8>,
}

fn identity(file: &File) -> io::Result<(u64, u64)> {
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

fn same(a: &File, b: &File) -> io::Result<bool> {
    Ok(identity(a)? == identity(b)?)
}

fn checked_dir(path: &Path) -> io::Result<File> {
    let dir = File::from(open(path, READ | OFlags::DIRECTORY, Mode::empty())?);
    verify_private(&dir)?;
    if path.canonicalize()? != path {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

fn read(dir: &File) -> io::Result<Option<Snapshot>> {
    let file = match openat(dir, NAME, READ, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    verify_private(&file)?;
    let identity = identity(&file)?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if !(1..=LIMIT).contains(&(bytes.len() as u64)) {
        return Err(io::Error::other("Invalid manager registration size."));
    }
    Ok(Some(Snapshot { identity, bytes }))
}

impl Registry {
    pub fn open() -> io::Result<Self> {
        Self::at(directory()?)
    }

    fn at(root: PathBuf) -> io::Result<Self> {
        let dir = checked_dir(&root)?;
        let previous = RefCell::new(read(&dir)?);
        Ok(Self {
            root,
            dir,
            previous,
        })
    }

    pub fn load(&self) -> io::Result<Vec<Registration>> {
        self.decode(|data| protect(data, false))
    }

    fn decode(
        &self,
        unseal: impl FnOnce(&mut [u8]) -> io::Result<Vec<u8>>,
    ) -> io::Result<Vec<Registration>> {
        let Some(mut bytes) = self.previous.borrow().as_ref().map(|s| s.bytes.clone()) else {
            return Ok(Vec::new());
        };
        let data = unseal(&mut bytes)?;
        serde_json::from_slice(&data)
            .map_err(|_| io::Error::other("Invalid manager registrations."))
    }

    pub fn save(&self, entries: &[Registration]) -> io::Result<()> {
        let mut data = serde_json::to_vec(entries)?;
        self.replace(protect(&mut data, true)?)
    }

    fn replace(&self, bytes: Vec<u8>) -> io::Result<()> {
        if !(1..=LIMIT).contains(&(bytes.len() as u64)) {
            return Err(io::Error::other("Invalid manager registration size."));
        }
        let dir = &self.dir;
        let temp = format!("{:032x}.tmp", rand::random::<u128>());
        let flags =
            OFlags::WRONLY | OFlags::CLOEXEC | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;
        let mut file = File::from(openat(dir, temp.as_str(), flags, Mode::RUSR | Mode::WUSR)?);
        let ours = |file: &File| -> io::Result<bool> {
            let current = File::from(openat(dir, temp.as_str(), READ, Mode::empty())?);
            same(file, &current)
        };
        let result = (|| {
            verify_private(&file)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            verify_private(&file)?;
            let identity = identity(&file)?;
            if read(dir)? != *self.previous.borrow()
                || !ours(&file)?
                || !same(dir, &checked_dir(&self.root)?)?
            {
                return Err(io::Error::other(
                    "The manager registration changed on disk.",
                ));
            }
            // Even if an ancestor is renamed now, no operation follows the
            // new pathname into a different directory.
            renameat(dir, temp.as_str(), dir, NAME)?;
            self.previous.replace(Some(Snapshot { identity, bytes }));
            Ok(())
        })();
        if result.is_err() && ours(&file).unwrap_or(false) {
            let _ = unlinkat(dir, temp.as_str(), AtFlags::empty());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };
    use velto_local::user_data::ProtectionKey;

    fn private_root() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("Manager");
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        (temp, root)
    }

    #[test]
    fn protected_registration_survives_restart_only_with_the_original_key() {
        let (_temp, root) = private_root();
        let store = Registry::at(root.clone()).unwrap();
        let key = ProtectionKey::generate().unwrap();
        let entry = Registration {
            endpoint: super::super::Endpoint {
                session_id: "s_test".into(),
                project: root.join("fixture.veltopack"),
                pid: 42,
                port: 1000,
                build: crate::model::build_info(),
            },
            created: 12,
            settings: None,
            media_dirs: vec![],
            token: "a".repeat(64),
        };
        let plain = serde_json::to_vec(&[entry]).unwrap();
        let bytes = key.protect(&plain, true).unwrap();
        assert!(!bytes.windows(64).any(|w| w == [b'a'; 64]));
        store.replace(bytes).unwrap();
        let reopened = Registry::at(root).unwrap();
        let wrong = ProtectionKey::generate().unwrap();
        assert!(reopened.decode(|data| wrong.protect(data, false)).is_err());
        let entries = reopened.decode(|data| key.protect(data, false)).unwrap();
        assert_eq!(serde_json::to_vec(&entries).unwrap(), plain);
    }

    #[test]
    fn private_registration_publication_rechecks_the_original_and_removes_failed_temps() {
        let (_temp, root) = private_root();
        let path = root.join(NAME);
        let store = Registry::at(root.clone()).unwrap();
        assert!(store.load().unwrap().is_empty());
        store.replace(vec![1]).unwrap();
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
        let restarted = Registry::at(root.clone()).unwrap();
        restarted.replace(vec![2]).unwrap();
        assert!(store.replace(vec![3]).is_err());
        assert_eq!(fs::read(&path).unwrap(), [2]);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        let replacement = root.join("replacement");
        fs::copy(&path, &replacement).unwrap();
        fs::rename(replacement, &path).unwrap();
        assert!(restarted.replace(vec![4]).is_err());
        assert_eq!(fs::read(&path).unwrap(), [2]);
        fs::write(&path, []).unwrap();
        assert!(Registry::at(root).is_err());
    }

    #[test]
    fn a_replaced_manager_directory_cannot_receive_a_registration() {
        let (_temp, root) = private_root();
        let store = Registry::at(root.clone()).unwrap();
        let original = root.with_file_name("moved");
        fs::rename(&root, &original).unwrap();
        fs::create_dir(&root).unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(store.replace(vec![1]).is_err());
        assert_eq!(fs::read_dir(root).unwrap().count(), 0);
        assert_eq!(fs::read_dir(original).unwrap().count(), 0);
    }

    #[test]
    fn registrations_reject_links_and_shared_permissions() {
        let (_temp, root) = private_root();
        let path = root.join(NAME);
        let other = root.join("other");
        fs::write(&other, [1]).unwrap();
        fs::set_permissions(&other, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&other, &path).unwrap();
        assert!(Registry::at(root.clone()).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&other, &path).unwrap();
        assert!(Registry::at(root.clone()).is_err());
        fs::remove_file(&other).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Registry::at(root).is_err());
    }
}

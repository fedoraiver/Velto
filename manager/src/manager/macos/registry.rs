//! Only the elected Manager replaces this file. A copied file must not expose
//! control tokens, and damaged or redirected records must never look empty.
use super::Registration;
use std::{
    cell::RefCell,
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use velto_local::{
    manager::{directory, open_private},
    user_data::{protect, verify_private},
};

const LIMIT: u64 = 8 * 1024 * 1024;

pub(super) struct Registry {
    path: PathBuf,
    previous: RefCell<Option<Vec<u8>>>,
}

fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match open_private(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if !(1..=LIMIT).contains(&(bytes.len() as u64)) {
        return Err(io::Error::other("Invalid manager registration size."));
    }
    Ok(Some(bytes))
}

fn same_file(file: &File, path: &Path) -> io::Result<bool> {
    let expected = file.metadata()?;
    let actual = path.symlink_metadata()?;
    Ok(actual.dev() == expected.dev() && actual.ino() == expected.ino())
}

impl Registry {
    pub fn open() -> io::Result<Self> {
        Self::at(directory()?.join("sessions"))
    }

    fn at(path: PathBuf) -> io::Result<Self> {
        let previous = RefCell::new(read(&path)?);
        Ok(Self { path, previous })
    }

    pub fn load(&self) -> io::Result<Vec<Registration>> {
        let Some(mut bytes) = self.previous.borrow().clone() else {
            return Ok(Vec::new());
        };
        let data = protect(&mut bytes, false)?;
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
        let temp = self
            .path
            .with_extension(format!("{:032x}.tmp", rand::random::<u128>()));
        let mut file = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temp)?;
        let result = (|| {
            verify_private(&file)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            verify_private(&file)?;
            if !same_file(&file, &temp)? || read(&self.path)? != *self.previous.borrow() {
                return Err(io::Error::other(
                    "The manager registration changed on disk.",
                ));
            }
            fs::rename(&temp, &self.path)?;
            self.previous.replace(Some(bytes));
            Ok(())
        })();
        if result.is_err() && same_file(&file, &temp).unwrap_or(false) {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    // Exercise publication using opaque bytes. Never open a user key or registry.
    #[test]
    fn private_registration_publication_rechecks_the_original_and_removes_failed_temps() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sessions");
        let store = Registry::at(path.clone()).unwrap();
        assert!(store.load().unwrap().is_empty());
        store.replace(vec![1]).unwrap();
        assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o600);
        let restarted = Registry::at(path.clone()).unwrap();
        restarted.replace(vec![2]).unwrap();
        assert!(store.replace(vec![3]).is_err());
        assert_eq!(fs::read(&path).unwrap(), [2]);
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
        fs::write(&path, []).unwrap();
        assert!(Registry::at(path).is_err());
    }

    #[test]
    fn registrations_reject_links_and_shared_permissions() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sessions");
        let other = temp.path().join("other");
        fs::write(&other, [1]).unwrap();
        fs::set_permissions(&other, fs::Permissions::from_mode(0o600)).unwrap();
        symlink(&other, &path).unwrap();
        assert!(Registry::at(path.clone()).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&other, &path).unwrap();
        assert!(Registry::at(path.clone()).is_err());
        fs::remove_file(&other).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Registry::at(path).is_err());
    }
}

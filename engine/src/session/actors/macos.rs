//! Keep the authenticated records and their committed digests in separate
//! account directories. Restoring a records directory cannot restore a grant.
use super::{MAX_BYTES, Outcome, unavailable};
use crate::session::{draft_store, managed::macos::Directory};

pub(in crate::session::actors) fn protect(data: &mut [u8], encrypt: bool) -> Outcome<Vec<u8>> {
    crate::session::managed::macos::protect(data, encrypt).map_err(|_| unavailable())
}

#[cfg(test)]
thread_local! {
    static FAIL_HEAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(in crate::session::actors) struct Vault {
    heads: Directory,
    records: Directory,
}

impl Vault {
    pub(in crate::session::actors) fn open() -> Outcome<Self> {
        let root = draft_store::local_root().map_err(|_| unavailable())?;
        let child = |name: &str| {
            Directory::open(&root, &["Velto", name], true)
                .map_err(|_| unavailable())?
                .ok_or_else(unavailable)
        };
        Ok(Self {
            heads: child("ActorHeads.v1")?,
            records: child("Actors.v1")?,
        })
    }

    fn directory(&self, name: &str) -> Outcome<&Directory> {
        let (key, dir) = match name.split_once('.') {
            None => (name, &self.heads),
            Some((key, "0" | "1")) => (key, &self.records),
            _ => return Err(unavailable()),
        };
        if !super::hex(key, 64) {
            return Err(unavailable());
        }
        Ok(dir)
    }

    pub(in crate::session::actors) fn read(&self, name: &str) -> Outcome<Option<Vec<u8>>> {
        self.directory(name)?
            .read(name, MAX_BYTES)
            .map(|entry| entry.map(|(_, bytes)| bytes))
            .map_err(|_| unavailable())
    }

    pub(in crate::session::actors) fn write(&self, name: &str, bytes: &[u8]) -> Outcome<()> {
        #[cfg(test)]
        if !name.contains('.') && FAIL_HEAD.with(|fail| fail.replace(false)) {
            return Err(unavailable());
        }
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(unavailable());
        }
        let previous = self.read(name)?;
        self.directory(name)?
            .publish(name, bytes, previous.is_some(), || {
                if self.read(name)? != previous {
                    return Err(unavailable());
                }
                Ok(())
            })
            .map_err(|_| unavailable())
    }

    pub(in crate::session::actors) fn remove(&self, name: &str) {
        if let Ok(dir) = self.directory(name) {
            let _ = dir.remove(name);
        }
    }

    #[cfg(test)]
    pub(in crate::session::actors) fn fail_next_commit(&self) {
        FAIL_HEAD.with(|fail| fail.set(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };

    #[test]
    fn macos_actor_heads_and_records_reject_redirects_and_weak_permissions() {
        let vault = Vault::open().unwrap();
        let root = draft_store::local_root().unwrap().join("Velto");
        let key = "a".repeat(64);
        let name = format!("{key}.0");
        vault.write(&key, b"head").unwrap();
        vault.write(&name, b"records").unwrap();
        for (folder, item) in [("ActorHeads.v1", &key), ("Actors.v1", &name)] {
            let dir = root.join(folder);
            let path = dir.join(item);
            let original = fs::read(&path).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
            assert!(vault.read(item).is_err());
            assert!(vault.write(item, b"new").is_err());
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            let alias = root.join("alias");
            fs::hard_link(&path, &alias).unwrap();
            assert!(vault.read(item).is_err());
            fs::remove_file(&alias).unwrap();
            let moved = root.join("moved");
            fs::rename(&dir, &moved).unwrap();
            symlink(&moved, &dir).unwrap();
            assert!(Vault::open().is_err());
            assert!(vault.write(item, b"new").is_err());
            vault.remove(item);
            fs::remove_file(&dir).unwrap();
            fs::rename(moved, dir).unwrap();
            assert_eq!(vault.read(item).unwrap().unwrap(), original);
        }
        assert!(vault.write("../outside", b"invalid").is_err());
        assert!(vault.write(&format!("{key}.2"), b"invalid").is_err());
    }
}

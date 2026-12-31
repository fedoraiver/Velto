//! Publish an immutable, user-protected payload before committing its digest
//! separately. Restoring an old payload cannot restore a revoked decision.
use super::Identity;
use crate::media::access;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[cfg(all(windows, target_arch = "x86_64", not(test)))]
mod platform;

#[cfg(any(test, not(all(windows, target_arch = "x86_64"))))]
mod platform {
    use super::*;

    #[cfg(not(test))]
    pub(super) fn local() -> Result<PathBuf, String> {
        Err(unavailable())
    }

    #[cfg(test)]
    pub(super) fn local() -> Result<PathBuf, String> {
        thread_local! {
            static ROOT: tempfile::TempDir = tempfile::tempdir().unwrap();
        }
        ROOT.with(|root| root.path().canonicalize().map_err(|_| unavailable()))
    }

    // No production caller can obtain a store on these targets. Unit tests
    // supply a private temporary directory and never touch OS credentials.
    #[cfg(test)]
    pub(super) fn protect(bytes: &mut [u8], _: bool) -> Result<Vec<u8>, String> {
        Ok(bytes.to_vec())
    }

    #[cfg(test)]
    pub(super) fn head(store: &Store) -> Result<Option<[u8; 32]>, String> {
        match fs::read(store.path("test-head")) {
            Ok(b) => Ok(Some(b.try_into().map_err(|_| unavailable())?)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(unavailable()),
        }
    }

    #[cfg(test)]
    pub(super) fn publish(store: &Store, hash: &[u8; 32]) -> Result<(), String> {
        fs::write(store.path("test-head"), hash).map_err(|_| unavailable())
    }

    #[cfg(not(test))]
    pub(super) fn protect(_: &mut [u8], _: bool) -> Result<Vec<u8>, String> {
        Err(unavailable())
    }

    #[cfg(not(test))]
    pub(super) fn head(_: &Store) -> Result<Option<[u8; 32]>, String> {
        Err(unavailable())
    }

    #[cfg(not(test))]
    pub(super) fn publish(_: &Store, _: &[u8; 32]) -> Result<(), String> {
        Err(unavailable())
    }
}

const LIMIT: u64 = 2 * 1024 * 1024;
const MAX_RECORDS: usize = 1024;

fn unavailable() -> String {
    "Cannot verify local plug-in trust. Request one-time approval instead.".into()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub(super) id: String,
    pub(super) identity: Identity,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    scope: String,
    revision: [u8; 16],
    entries: Vec<Record>,
}

pub(super) struct Store {
    root: PathBuf,
    scope: String,
}

pub(super) struct Locked<'a> {
    store: &'a Store,
    pub(super) lease: File,
    pub(super) version: Option<[u8; 32]>,
    pub(super) entries: Vec<Record>,
}

impl Store {
    pub(super) fn open(settings: &Path) -> Result<Self, String> {
        Self::at(platform::local()?, settings)
    }

    fn at(root: PathBuf, settings: &Path) -> Result<Self, String> {
        if !settings.is_absolute() || !root.is_absolute() {
            return Err(unavailable());
        }
        // The opaque namespace is based on the engine's startup path. No
        // project, settings content, file name or client selects a data file.
        let digest = Sha256::new_with_prefix(b"Velto.PluginTrust.v1\0")
            .chain_update(settings.as_os_str().as_encoded_bytes())
            .finalize();
        let root = root.join("Velto").join("PluginTrust.v1");
        fs::create_dir_all(&root).map_err(|_| unavailable())?;
        Ok(Self {
            root,
            scope: format!("{digest:x}"),
        })
    }

    pub(super) fn path(&self, suffix: &str) -> PathBuf {
        self.root.join(format!("{}.{}", self.scope, suffix))
    }

    pub(super) fn data(&self, hash: &[u8; 32]) -> PathBuf {
        self.path(&format!(
            "{:x}",
            sha2::digest::Output::<Sha256>::from(*hash)
        ))
    }

    fn file(&self, path: &Path, create: bool) -> Result<File, String> {
        let mut options = File::options();
        options.read(true).write(create).create(create);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Do not follow reparse points or let a lock file be replaced.
            options
                .custom_flags(0x0020_0000)
                .share_mode(if create { 3 } else { 1 });
        }
        let file = options.open(path).map_err(|_| unavailable())?;
        access::check_published(&file, path).map_err(|_| unavailable())?;
        Ok(file)
    }

    pub(super) fn lock(&self) -> Result<Locked<'_>, String> {
        let lease = self.file(&self.path("lock"), true)?;
        lease.try_lock().map_err(|_| unavailable())?;
        let version = platform::head(self)?;
        let entries = if let Some(hash) = version {
            let file = self.file(&self.data(&hash), false)?;
            let mut bytes = Vec::new();
            file.take(LIMIT + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| unavailable())?;
            if bytes.len() as u64 > LIMIT || Sha256::digest(&bytes)[..] != hash {
                return Err(unavailable());
            }
            let plain = platform::protect(&mut bytes, false)?;
            let payload: Payload = serde_json::from_slice(&plain).map_err(|_| unavailable())?;
            if payload.scope != self.scope || payload.entries.len() > MAX_RECORDS {
                return Err(unavailable());
            }
            let mut ids = HashSet::new();
            let mut keys = HashSet::new();
            for record in &payload.entries {
                let identity = &record.identity;
                if record.id.len() != 32
                    || !record.id.bytes().all(|b| b.is_ascii_hexdigit())
                    || !ids.insert(&record.id)
                    || !identity.valid()
                    || !keys.insert((&identity.module_id, &identity.plugin_id))
                {
                    return Err(unavailable());
                }
            }
            payload.entries
        } else {
            Vec::new()
        };
        Ok(Locked {
            store: self,
            lease,
            version,
            entries,
        })
    }
}

impl Locked<'_> {
    pub(super) fn listing(&self) -> Value {
        let entries = self
            .entries
            .iter()
            .map(|r| {
                let mut row = json!(&r.identity);
                row["id"] = json!(r.id);
                row
            })
            .collect::<Vec<_>>();
        json!({ "entries": entries })
    }

    pub(super) fn replace(&mut self, identity: Identity) {
        self.entries.retain(|r| {
            r.identity.module_id != identity.module_id || r.identity.plugin_id != identity.plugin_id
        });
        self.entries.push(Record {
            id: format!("{:032x}", rand::random::<u128>()),
            identity,
        });
    }

    pub(super) fn save(&self) -> Result<(), String> {
        if self.entries.len() > MAX_RECORDS {
            return Err(unavailable());
        }
        let mut bytes = serde_json::to_vec(&json!({
            "scope": self.store.scope,
            "revision": rand::random::<[u8; 16]>(),
            "entries": self.entries,
        }))
        .map_err(|_| unavailable())?;
        let data = platform::protect(&mut bytes, true)?;
        if data.len() as u64 > LIMIT {
            return Err(unavailable());
        }
        let next: [u8; 32] = Sha256::digest(&data).into();
        let path = self.store.data(&next);
        let mut file = NamedTempFile::new_in(&self.store.root).map_err(|_| unavailable())?;
        file.write_all(&data).map_err(|_| unavailable())?;
        file.as_file().sync_all().map_err(|_| unavailable())?;
        access::check_published(file.as_file(), file.path()).map_err(|_| unavailable())?;
        let file = file.persist(&path).map_err(|_| unavailable())?;
        access::check_published(&file, &path).map_err(|_| unavailable())?;
        if platform::head(self.store)? != self.version {
            return Err(unavailable());
        }
        platform::publish(self.store, &next)?;
        if let Some(old) = self.version.filter(|hash| *hash != next) {
            let _ = fs::remove_file(self.store.data(&old));
        }
        Ok(())
    }
}

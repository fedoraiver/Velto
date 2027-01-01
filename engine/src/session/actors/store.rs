//! The project lease serializes writers. Alternate between two protected
//! snapshots and atomically publish the selected slot and ciphertext digest.
//! A missing or corrupt head must never roll back to an older grant.
use super::{Outcome, Path, Record, conflict, hex, scope};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[cfg(all(not(test), windows, target_arch = "x86_64"))]
#[path = "windows.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
pub(super) mod platform;
#[cfg(all(test, not(target_os = "macos")))]
#[path = "memory.rs"]
pub(super) mod platform;

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_ACTORS: usize = 4096;

fn unavailable() -> (&'static str, String) {
    ("denied", "Cannot verify the local actor store.".into())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Store {
    scope: String,
    #[serde(skip)]
    head: Option<Vec<u8>>,
    pub(super) records: Vec<Record>,
}

impl Store {
    pub(super) fn check_enrollment(&self) -> Outcome<()> {
        // A stream of anonymous viewers must leave room to enroll the desktop
        // and to change or revoke existing grants.
        if self.records.len() >= MAX_ACTORS - 1
            || serde_json::to_vec(self).map_err(|_| unavailable())?.len() > MAX_BYTES - 8192
        {
            return Err(("denied", "The local actor store is full.".into()));
        }
        Ok(())
    }

    fn validate(&self) -> Outcome<()> {
        let mut ids = BTreeSet::new();
        let mut keys = BTreeSet::new();
        if self.records.is_empty() || self.records.len() > MAX_ACTORS {
            return Err(unavailable());
        }
        for row in &self.records {
            if !ids.insert(&row.actor_id)
                || !matches!(
                    row.role.as_str(),
                    "owner" | "editor" | "contributor" | "reviewer" | "viewer" | "revoked"
                )
                || super::display_name(&row.actor).ok() != Some(row.actor.as_str())
            {
                return Err(unavailable());
            }
            match &row.digest {
                None if row.actor_id == super::DESKTOP_ID => {}
                Some(key)
                    if row
                        .actor_id
                        .strip_prefix("actor_")
                        .is_some_and(|id| hex(id, 32))
                        && hex(key, 64)
                        && keys.insert(key) => {}
                _ => return Err(unavailable()),
            }
        }
        Ok(())
    }

    pub(super) fn open(scope: String) -> Outcome<Self> {
        let vault = platform::Vault::open()?;
        let Some(head) = vault.read(&scope)? else {
            // Only a completely empty namespace can bootstrap new authority.
            if vault.read(&format!("{scope}.0"))?.is_some()
                || vault.read(&format!("{scope}.1"))?.is_some()
            {
                return Err(unavailable());
            }
            return Ok(Self {
                scope,
                head: None,
                records: Vec::new(),
            });
        };
        let mut bytes = snapshot(&vault, &scope, &head)?;
        if vault.read(&scope)?.as_ref() != Some(&head) {
            return Err(unavailable());
        }
        let data = platform::protect(&mut bytes, false)?;
        let mut store: Store = serde_json::from_slice(&data).map_err(|_| unavailable())?;
        if store.scope != scope {
            return Err(unavailable());
        }
        store.validate()?;
        store.head = Some(head);
        Ok(store)
    }

    pub(super) fn save(self, path: &Path, project_id: &str) -> Outcome<()> {
        self.validate()?;
        let mut data = serde_json::to_vec(&self).map_err(|_| unavailable())?;
        if data.len() > MAX_BYTES {
            return Err(unavailable());
        }
        let bytes = platform::protect(&mut data, true)?;
        if bytes.len() > MAX_BYTES {
            return Err(unavailable());
        }
        let slot = self.head.as_ref().map_or(0, |head| 1 - head[0]);
        let mut head = vec![slot];
        head.extend_from_slice(&Sha256::digest(&bytes));
        let name = format!("{}.{slot}", self.scope);
        let vault = platform::Vault::open()?;
        let verify = || {
            if self.scope != scope(path, project_id)? || vault.read(&self.scope)? != self.head {
                return Err(conflict());
            }
            Ok(())
        };
        verify()?;
        vault.write(&name, &bytes)?;
        let publish = || {
            if let Some(old) = &self.head {
                snapshot(&vault, &self.scope, old)?;
            }
            if vault.read(&name)?.as_deref() != Some(bytes.as_slice()) {
                return Err(unavailable());
            }
            verify()?;
            vault.write(&self.scope, &head)
        };
        if let Err(error) = publish() {
            // An external change can include the staged slot itself. Never
            // clean up a value that now belongs to a different commit.
            if vault.read(&self.scope).is_ok_and(|head| head == self.head)
                && vault
                    .read(&name)
                    .is_ok_and(|data| data.as_deref() == Some(bytes.as_slice()))
            {
                vault.remove(&name);
            }
            return Err(error);
        }
        // A cleanup failure cannot undo a successful commit. Readers never
        // enumerate snapshots or fall back to an earlier grant.
        if let Some(previous) = self.head {
            vault.remove(&format!("{}.{}", self.scope, previous[0]));
        }
        Ok(())
    }
}

fn snapshot(vault: &platform::Vault, scope: &str, head: &[u8]) -> Outcome<Vec<u8>> {
    if head.len() != 33 || head[0] > 1 {
        return Err(unavailable());
    }
    let bytes = vault
        .read(&format!("{scope}.{}", head[0]))?
        .ok_or_else(unavailable)?;
    if Sha256::digest(&bytes)[..] != head[1..] {
        return Err(unavailable());
    }
    Ok(bytes)
}

// No file or in-memory fallback on platforms without account protection.
#[cfg(not(any(test, target_os = "macos", all(windows, target_arch = "x86_64"))))]
mod platform {
    use super::{Outcome, unavailable};
    pub(super) enum Vault {}
    impl Vault {
        pub(super) fn open() -> Outcome<Self> {
            Err(unavailable())
        }
        pub(super) fn read(&self, _: &str) -> Outcome<Option<Vec<u8>>> {
            match *self {}
        }
        pub(super) fn write(&self, _: &str, _: &[u8]) -> Outcome<()> {
            match *self {}
        }
        pub(super) fn remove(&self, _: &str) {
            match *self {}
        }
    }
    pub(super) fn protect(_: &mut [u8], _: bool) -> Outcome<Vec<u8>> {
        Err(unavailable())
    }
}

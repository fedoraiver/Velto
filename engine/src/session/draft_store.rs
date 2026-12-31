//! The session supplies the authenticated workspace key, private delta and
//! opaque history. Never enumerate a package or persist connection state here.
//! One rename commits the protected snapshot and its bounded transaction log.
use super::{Outcome, invalid};
use crate::{media::access, package};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[path = "draft_store/files.rs"]
mod files;
#[path = "draft_store/journal.rs"]
mod journal;
#[path = "draft_store/platform.rs"]
mod platform;

pub(super) fn protect_history(bytes: &mut [u8], encrypt: bool) -> Outcome<Vec<u8>> {
    platform::protect(bytes, encrypt)
}
#[cfg(test)]
#[path = "draft_store/tests.rs"]
mod tests;

const MIB: u64 = 1024 * 1024;
const MAX_SOURCE: u64 = 4 * MIB;
const MAX_ENTRIES: usize = 16_384;
const MAX_TOTAL: u64 = 512 * MIB;
const MAX_HISTORY: u64 = 512 * MIB;
const MAX_MANIFEST: usize = 8 * MIB as usize;
// Bound each call to current-user protection, including for newly imported media.
const PART: usize = 4 * MIB as usize;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::session) struct Stored {
    pub(in crate::session) base: String,
    pub(in crate::session) source: String,
    pub(in crate::session) isolated: bool,
    pub(in crate::session) base_resources: [u8; 32],
    pub(in crate::session) base_revision: u64,
    pub(in crate::session) revision: u64,
    pub(in crate::session) entries: BTreeMap<PathBuf, Vec<u8>>,
    pub(in crate::session) history: Vec<u8>,
}

fn unavailable() -> (&'static str, String) {
    ("denied", "Cannot verify the private draft store.".into())
}

fn limit() -> (&'static str, String) {
    invalid("The private draft exceeds a storage limit.")
}

fn hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

// Only engine-generated media can be added to a package. Paths in the manifest
// are logical names and are never used to locate files in the private store.
fn entry_limit(path: &str) -> Outcome<u64> {
    if path == package::LINKS {
        return Ok(package::MAX_LINKS);
    }
    if package::freeze_path(path) {
        return Ok(access::MAX_BYTES);
    }
    if let Some(name) = path.strip_prefix(".velto-resources/")
        && (name.strip_suffix(".blob").is_some_and(hex)
            || name
                .strip_prefix("pool-")
                .and_then(|s| s.strip_suffix(".json"))
                .is_some_and(hex))
    {
        return Ok(64 * MIB);
    }
    Err(invalid("Unexpected private draft entry."))
}

fn check_blob(path: &str, bytes: &[u8]) -> Outcome<()> {
    if let Some(hash) = path
        .strip_prefix(".velto-resources/")
        .and_then(|s| s.strip_suffix(".blob"))
        && hash != format!("{:x}", Sha256::digest(bytes))
    {
        return Err(unavailable());
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    scope: String,
    base: Blob,
    source: Blob,
    isolated: bool,
    base_resources: [u8; 32],
    base_revision: u64,
    revision: u64,
    entries: Vec<Entry>,
    // A kept draft written before journaling has no persisted undo steps.
    #[serde(default)]
    history: Blob,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    blob: Blob,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Blob {
    bytes: u64,
    parts: Vec<String>,
}

type Parts<'a> = BTreeMap<String, &'a [u8]>;

// Equal content in two Actors' directories must not expose a shared filename.
fn part_id(scope: &str, bytes: &[u8]) -> String {
    format!(
        "{:x}",
        Sha256::new_with_prefix(scope)
            .chain_update(bytes)
            .finalize()
    )
}

impl Blob {
    fn plan<'a>(scope: &str, bytes: &'a [u8], parts: &mut Parts<'a>) -> Self {
        let ids = bytes
            .chunks(PART)
            .map(|chunk| {
                let id = part_id(scope, chunk);
                parts.insert(id.clone(), chunk);
                id
            })
            .collect();
        Self {
            bytes: bytes.len() as u64,
            parts: ids,
        }
    }

    fn check(&self, max: u64) -> Outcome<()> {
        if self.bytes > max
            || self.parts.len() as u64 != self.bytes.div_ceil(PART as u64)
            || !self.parts.iter().all(|id| hex(id))
        {
            return Err(unavailable());
        }
        Ok(())
    }

    fn read(&self, store: &files::Store) -> Outcome<Vec<u8>> {
        let mut bytes = Vec::with_capacity(self.bytes as usize);
        for id in &self.parts {
            let len = PART.min(self.bytes as usize - bytes.len());
            let (_pin, chunk) = store.read_part(id, len)?;
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

impl Manifest {
    fn plan<'a>(scope: String, data: &'a Stored) -> Outcome<(Self, Parts<'a>)> {
        if data.base.len() as u64 > MAX_SOURCE
            || data.source.len() as u64 > MAX_SOURCE
            || data.history.len() as u64 > MAX_HISTORY
            || data.entries.len() > MAX_ENTRIES
        {
            return Err(limit());
        }
        let mut parts = Parts::new();
        let mut entries = Vec::with_capacity(data.entries.len());
        let mut remaining = MAX_TOTAL;
        for (path, bytes) in &data.entries {
            let path = path
                .to_str()
                .filter(|s| s.len() <= 261)
                .ok_or_else(unavailable)?;
            let path = path.replace(std::path::MAIN_SEPARATOR, "/");
            if bytes.len() as u64 > entry_limit(&path)?.min(remaining) {
                return Err(limit());
            }
            remaining -= bytes.len() as u64;
            check_blob(&path, bytes)?;
            entries.push(Entry {
                path,
                blob: Blob::plan(&scope, bytes, &mut parts),
            });
        }
        let manifest = Self {
            base: Blob::plan(&scope, data.base.as_bytes(), &mut parts),
            source: Blob::plan(&scope, data.source.as_bytes(), &mut parts),
            history: Blob::plan(&scope, &data.history, &mut parts),
            scope,
            isolated: data.isolated,
            base_resources: data.base_resources,
            base_revision: data.base_revision,
            revision: data.revision,
            entries,
        };
        manifest.validate(&manifest.scope)?;
        Ok((manifest, parts))
    }

    fn validate(&self, scope: &str) -> Outcome<()> {
        if self.scope != scope || self.entries.len() > MAX_ENTRIES {
            return Err(unavailable());
        }
        self.base.check(MAX_SOURCE)?;
        self.source.check(MAX_SOURCE)?;
        self.history.check(MAX_HISTORY)?;
        let mut remaining = MAX_TOTAL;
        let mut names = BTreeSet::new();
        let mut media = 0;
        let mut states = 0;
        let mut pool = false;
        for Entry { path, blob } in &self.entries {
            blob.check(entry_limit(path)?.min(remaining))?;
            remaining -= blob.bytes;
            if !names.insert(path) {
                return Err(unavailable());
            }
            if path.starts_with("Media/") {
                media += 1;
                if blob.bytes == 0 || media > package::MAX_MEDIA {
                    return Err(limit());
                }
            } else if path.ends_with(".blob") {
                states += blob.bytes;
                if states > 256 * MIB {
                    return Err(limit());
                }
            } else if path != package::LINKS && std::mem::replace(&mut pool, true) {
                return Err(unavailable());
            }
        }
        Ok(())
    }

    fn blobs(&self) -> impl Iterator<Item = &Blob> {
        [&self.base, &self.source, &self.history]
            .into_iter()
            .chain(self.entries.iter().map(|entry| &entry.blob))
    }

    fn restore(self, store: &files::Store) -> Outcome<Stored> {
        let text = |blob: Blob| String::from_utf8(blob.read(store)?).map_err(|_| unavailable());
        let mut entries = BTreeMap::new();
        for Entry { path, blob } in self.entries {
            let bytes = blob.read(store)?;
            check_blob(&path, &bytes)?;
            entries.insert(PathBuf::from(path), bytes);
        }
        Ok(Stored {
            base: text(self.base)?,
            source: text(self.source)?,
            isolated: self.isolated,
            base_resources: self.base_resources,
            base_revision: self.base_revision,
            revision: self.revision,
            entries,
            history: self.history.read(store)?,
        })
    }
}

/// The engine selects this once from trusted local configuration. Clients
/// supply neither a directory nor a location override with an operation.
#[derive(Clone, Default)]
pub(in crate::session) enum Location {
    #[default]
    Local,
    BesidePackage,
    Custom(PathBuf),
}

pub(in crate::session) fn local_root() -> Outcome<PathBuf> {
    platform::local()
}

#[cfg(test)]
pub(in crate::session) fn load(
    package: &Path,
    project_id: &str,
    actor: &str,
) -> Outcome<Option<Stored>> {
    Location::Local.load(package, project_id, actor)
}

#[cfg(test)]
pub(in crate::session) fn save(
    package: &Path,
    project_id: &str,
    actor: &str,
    data: &Stored,
) -> Outcome<()> {
    Location::Local.save(package, project_id, actor, data)
}

#[cfg(test)]
pub(in crate::session) fn append(
    package: &Path,
    project_id: &str,
    actor: &str,
    data: &Stored,
) -> Outcome<()> {
    Location::Local.append(package, project_id, actor, data)
}

#[cfg(test)]
pub(in crate::session) fn remove(package: &Path, project_id: &str, actor: &str) -> Outcome<()> {
    Location::Local.remove(package, project_id, actor)
}

impl Location {
    pub(in crate::session) fn load(
        &self,
        package: &Path,
        project_id: &str,
        actor: &str,
    ) -> Outcome<Option<Stored>> {
        let scope = files::scope(package, project_id, actor)?;
        let Some(store) = files::Store::open(self, package, &scope, false)? else {
            return Ok(None);
        };
        let (original, journal) = store.current()?;
        let data = journal.latest.map(|m| m.restore(&store)).transpose()?;
        store.verify(&original, package, project_id, actor)?;
        Ok(data)
    }

    pub(in crate::session) fn save(
        &self,
        package: &Path,
        project_id: &str,
        actor: &str,
        data: &Stored,
    ) -> Outcome<()> {
        self.write(package, project_id, actor, data, journal::Write::Snapshot)
    }

    pub(in crate::session) fn append(
        &self,
        package: &Path,
        project_id: &str,
        actor: &str,
        data: &Stored,
    ) -> Outcome<()> {
        self.write(
            package,
            project_id,
            actor,
            data,
            journal::Write::Transaction,
        )
    }

    fn write(
        &self,
        package: &Path,
        project_id: &str,
        actor: &str,
        data: &Stored,
        action: journal::Write,
    ) -> Outcome<()> {
        let scope = files::scope(package, project_id, actor)?;
        let (next, parts) = Manifest::plan(scope, data)?;
        let store =
            files::Store::open(self, package, &next.scope, true)?.ok_or_else(unavailable)?;
        let (original, journal) = store.current()?;
        let update = journal.prepare(original.as_deref(), &next, action)?;
        let mut created = Vec::new();
        let mut pins = Vec::with_capacity(parts.len());
        let publish = (|| {
            // Windows pins the objects across publication and retries. macOS
            // must recheck their identities after the last staging write.
            for (id, bytes) in &parts {
                if store.stage(id, bytes)? {
                    created.push((id.as_str(), pins.len()));
                }
                let (pin, _) = store.read_part(id, bytes.len())?;
                pins.push(pin);
            }
            store.publish(&update.bytes, original.is_some(), || {
                #[cfg(target_os = "macos")]
                for (id, stamp) in parts.keys().zip(&pins) {
                    store.verify_part(id, stamp)?;
                }
                store.verify(&original, package, project_id, actor)
            })
        })();
        #[cfg(not(target_os = "macos"))]
        drop(pins);
        if let Err(error) = publish {
            if store.verify(&original, package, project_id, actor).is_ok() {
                // A failed recheck can mean a staged name now belongs to
                // another file. Only remove objects we still recognize.
                #[cfg(target_os = "macos")]
                created.retain(|&(id, index)| {
                    pins.get(index)
                        .is_some_and(|stamp| store.verify_part(id, stamp).is_ok())
                });
                store.cleanup(
                    created
                        .into_iter()
                        .map(|(id, _)| id)
                        .filter(|id| !journal.ids.contains(*id)),
                );
            }
            return Err(error);
        }
        store.cleanup(
            update
                .retired
                .into_iter()
                .filter(|id| !parts.contains_key(*id)),
        );
        Ok(())
    }

    pub(in crate::session) fn remove(
        &self,
        package: &Path,
        project_id: &str,
        actor: &str,
    ) -> Outcome<()> {
        let scope = files::scope(package, project_id, actor)?;
        let Some(store) = files::Store::open(self, package, &scope, false)? else {
            return Ok(());
        };
        let (original, journal) = store.current()?;
        if original.is_some() {
            store.verify(&original, package, project_id, actor)?;
            store.remove_head()?;
            store.cleanup(journal.ids.iter().map(String::as_str));
        }
        Ok(())
    }
}

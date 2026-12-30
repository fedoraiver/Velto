//! The manifest is an index of immutable versions, never an instruction to
//! load plugins, open user paths or remove files.
use super::{Entry, Project, Store, invalid};
use crate::{plugin_state::resources::linked, reload};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::Path,
};
use tempfile::NamedTempFile;

const MAX_INDEX: u64 = 64 * 1024 * 1024;
const FORMAT: u32 = 1;
const PORTABLE: u32 = 2;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Index {
    format: u32,
    owner: String,
    #[serde(deserialize_with = "unique_entries")]
    entries: BTreeMap<String, Entry>,
}

// BTreeMap's default deserializer silently replaces a duplicate key. That
// could hide an earlier protection flag or a version with other dependencies.
fn unique_entries<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<BTreeMap<String, Entry>, D::Error> {
    struct Entries;
    impl<'de> serde::de::Visitor<'de> for Entries {
        type Value = BTreeMap<String, Entry>;

        fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
            out.write_str("unique project resource IDs")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut entries = BTreeMap::new();
            while let Some((id, entry)) = map.next_entry()? {
                if entries.insert(id, entry).is_some() {
                    return Err(serde::de::Error::custom("Duplicate resource ID."));
                }
            }
            Ok(entries)
        }
    }
    input.deserialize_map(Entries)
}

pub(super) struct Manifest {
    pub(super) store: Store,
    pub(super) portable: bool,
    owner: String,
    pub(super) original: Option<Vec<u8>>,
    pub(super) entries: BTreeMap<String, Entry>,
}

/// Keep the previous manifest until the package publication is durable.
pub(crate) struct FreezeIndex {
    manifest: Manifest,
    previous: Option<Vec<u8>>,
    pub(crate) recording_version: Option<String>,
}

impl super::Pool<'_> {
    pub(crate) fn retain_package_media(
        mut self,
        path: &Path,
        project: &Project,
        next: (&Project, &str, &crate::plugin_state::Index),
        recording: Option<&str>,
        verify: impl Fn() -> io::Result<()>,
    ) -> io::Result<FreezeIndex> {
        if project.id != next.0.id || project.id_persisted != next.0.id_persisted {
            return Err(invalid("The package identity changed during publication."));
        }
        self.archive.portable = true;
        let previous = self.archive.original.clone();
        let recording_version =
            self.preserve_index(path, project, Some(next), recording, verify)?;
        Ok(FreezeIndex {
            manifest: self.archive,
            previous,
            recording_version,
        })
    }
}

impl FreezeIndex {
    pub(crate) fn stamp(&self) -> Option<[u8; 32]> {
        self.manifest
            .original
            .as_ref()
            .map(|bytes| Sha256::digest(bytes).into())
    }

    pub(crate) fn rollback(self) -> io::Result<()> {
        let dir = self.manifest.store.directory(false)?;
        let path = dir.join(self.manifest.name());
        if let Some(previous) = self.previous {
            let mut file = NamedTempFile::new_in(dir)?;
            file.write_all(&previous)?;
            file.as_file().sync_all()?;
            reload::replace(file, &path, || self.manifest.verify(), |e| e)
        } else {
            self.manifest.verify()?;
            fs::remove_file(path)
        }
    }
}

fn project_owner(id: &str) -> String {
    format!(
        "{:x}",
        Sha256::new_with_prefix(b"project:")
            .chain_update(id.as_bytes())
            .finalize()
    )
}

/// Transfer only the pending header's pool. The draft checkout subsequently
/// validates every entry and blob against the rebound project.
pub(crate) fn rebind_draft_pool(
    entries: &mut BTreeMap<std::path::PathBuf, Vec<u8>>,
    before: &str,
    after: &str,
) -> io::Result<()> {
    let owner = project_owner(before);
    let path = |key: &str| Path::new(".velto-resources").join(format!("pool-{key}.json"));
    let Some(bytes) = entries.remove(&path(&owner)) else {
        return Ok(());
    };
    let mut index: Index =
        serde_json::from_slice(&bytes).map_err(|_| invalid("Invalid draft resource pool."))?;
    let target = project_owner(after);
    if index.owner != owner || entries.contains_key(&path(&target)) {
        return Err(invalid("Conflicting draft resource pool owners."));
    }
    index.owner = target.clone();
    entries.insert(
        path(&target),
        serde_json::to_vec(&index).map_err(io::Error::other)?,
    );
    Ok(())
}

fn owner(path: &Path, project: &Project) -> String {
    // Templates and backup snapshots are independent even when several
    // documents in their directory carry the same persisted project ID.
    let mut hash = Sha256::new();
    if project.id_persisted
        && path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("velto"))
    {
        return project_owner(&project.id);
    } else {
        hash.update(b"file:");
        hash.update(path.file_name().unwrap_or_default().as_encoded_bytes());
    }
    format!("{:x}", hash.finalize())
}

impl Manifest {
    pub(super) fn open(path: &Path, project: &Project) -> io::Result<Self> {
        let mut file = Self {
            store: Store::beside(path),
            portable: crate::package_workspace::internal(path),
            owner: owner(path, project),
            original: None,
            entries: BTreeMap::new(),
        };
        if let Some(bytes) = file.read()? {
            (file.portable, file.entries) = file.decode(&bytes)?;
            file.original = Some(bytes);
        }
        Ok(file)
    }

    pub(super) fn decode(&self, bytes: &[u8]) -> io::Result<(bool, BTreeMap<String, Entry>)> {
        if bytes.len() as u64 > MAX_INDEX {
            return Err(invalid("Resource pool index exceeds 64 MiB."));
        }
        let index: Index = serde_json::from_slice(bytes)
            .map_err(|e| invalid(format!("Invalid resource pool: {e}")))?;
        let portable = index.format == PORTABLE;
        if !matches!(index.format, FORMAT | PORTABLE)
            || index.owner != self.owner
            || index
                .entries
                .iter()
                .any(|(id, entry)| !entry.valid_for(id, portable))
        {
            return Err(invalid("Unsupported or inconsistent resource pool."));
        }
        Ok((portable, index.entries))
    }

    pub(super) fn name(&self) -> String {
        format!("pool-{}.json", self.owner)
    }

    fn read(&self) -> io::Result<Option<Vec<u8>>> {
        let dir = match self.store.directory(false) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let path = dir.join(self.name());
        let metadata = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        if !metadata.is_file() || linked(&metadata) || metadata.len() > MAX_INDEX {
            return Err(invalid(
                "Expected a regular resource pool index up to 64 MiB.",
            ));
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX_INDEX + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_INDEX {
            return Err(invalid("Resource pool index exceeds 64 MiB."));
        }
        Ok(Some(bytes))
    }

    pub(super) fn merge(&mut self, from: &Self) -> io::Result<()> {
        for (id, incoming) in &from.entries {
            let item = self.entries.entry(id.clone()).or_default();
            if let Some(version) = &incoming.recording_version {
                if item
                    .recording_version
                    .as_ref()
                    .is_some_and(|old| old != version)
                {
                    return Err(invalid("Conflicting recording versions for one media ID."));
                }
                item.recording_version = Some(version.clone());
            }
            for version in &incoming.versions {
                item.select(version);
            }
            item.protected = incoming.protected;
        }
        Ok(())
    }

    pub(super) fn verify(&self) -> io::Result<()> {
        if self.original != self.read()? {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Resource pool changed during the operation.",
            ));
        }
        Ok(())
    }

    pub(super) fn encode(&mut self) -> io::Result<Vec<u8>> {
        let index = Index {
            format: if self.portable { PORTABLE } else { FORMAT },
            owner: self.owner.clone(),
            entries: std::mem::take(&mut self.entries),
        };
        let bytes = serde_json::to_vec(&index);
        self.entries = index.entries;
        let bytes = bytes?;
        if bytes.len() as u64 > MAX_INDEX {
            return Err(invalid("Resource pool index exceeds 64 MiB."));
        }
        Ok(bytes)
    }

    pub(super) fn save(&mut self, verify: impl Fn() -> io::Result<()>) -> io::Result<()> {
        // Persist an empty index when a purge removes the final retained ID.
        if self.entries.is_empty() && self.original.is_none() {
            return self.verify();
        }
        let bytes = self.encode()?;
        if self.original.as_ref() == Some(&bytes) {
            verify()?;
            return self.verify();
        }
        let dir = self.store.directory(true)?;
        let path = dir.join(self.name());
        let mut file = NamedTempFile::new_in(dir)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        let check = || {
            verify()?;
            self.verify()
        };
        if self.original.is_none() {
            check()?;
            file.persist_noclobber(path).map_err(|e| e.error)?;
        } else {
            reload::replace(file, &path, check, |e| e)?;
        }
        self.original = Some(bytes);
        Ok(())
    }
}

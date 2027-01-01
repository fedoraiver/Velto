//! The manifest is an index of immutable versions, never an instruction to
//! load plugins, open user paths or remove files.
use super::{Entry, Project, Store, invalid};
use crate::{
    package_workspace::{self, MemberVersion},
    plugin_state::resources::linked,
    reload,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
};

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

impl Index {
    fn checked(bytes: &[u8], owner: &str) -> io::Result<Self> {
        if bytes.len() as u64 > MAX_INDEX {
            return Err(invalid("Resource pool index exceeds 64 MiB."));
        }
        let index: Self = serde_json::from_slice(bytes)
            .map_err(|e| invalid(format!("Invalid resource pool: {e}")))?;
        if !matches!(index.format, FORMAT | PORTABLE)
            || index.owner != owner
            || index
                .entries
                .iter()
                .any(|(id, entry)| !entry.valid_for(id, index.format == PORTABLE))
        {
            return Err(invalid("Unsupported or inconsistent resource pool."));
        }
        Ok(index)
    }
}

/// Only these two owner namespaces can participate in a package header edit.
/// The caller supplies the identity bound to the open project.
pub(crate) struct PackagePool(Index);

impl PackagePool {
    pub(super) fn into_entries(self) -> BTreeMap<String, Entry> {
        self.0.entries
    }

    fn owner(id: Option<&str>) -> String {
        id.map_or_else(
            || format!("{:x}", Sha256::digest(b"file:project.velto")),
            project_owner,
        )
    }

    pub(crate) fn path(id: Option<&str>) -> PathBuf {
        Self::name(id).into()
    }

    pub(crate) fn name(id: Option<&str>) -> String {
        format!(".velto-resources/pool-{}.json", Self::owner(id))
    }

    pub(crate) fn read(id: Option<&str>, bytes: &[u8]) -> io::Result<Self> {
        let index = Index::checked(bytes, &Self::owner(id))?;
        for entry in index.entries.values() {
            let mut seen = std::collections::BTreeSet::new();
            if entry.versions.iter().any(|v| !seen.insert(v.version())) {
                return Err(invalid("Duplicate retained resource version."));
            }
        }
        Ok(Self(index))
    }

    pub(crate) fn encode(mut self, id: Option<&str>) -> io::Result<Vec<u8>> {
        self.0.owner = Self::owner(id);
        let bytes = serde_json::to_vec(&self.0)?;
        if bytes.len() as u64 > MAX_INDEX {
            return Err(invalid("Resource pool index exceeds 64 MiB."));
        }
        Ok(bytes)
    }

    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.0.format == other.0.format && self.0.entries == other.0.entries
    }

    pub(crate) fn retains(&self, base: &Self) -> bool {
        self.0.format == base.0.format
            && base.0.entries.iter().all(|(id, old)| {
                self.0.entries.get(id).is_some_and(|current| {
                    let versions: std::collections::BTreeSet<_> = current
                        .versions
                        .iter()
                        .map(super::Content::version)
                        .collect();
                    current.recording_version == old.recording_version
                        && old.versions.iter().all(|v| versions.contains(&v.version()))
                })
            })
    }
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
    // A pending header edit has two readable preimages until the package
    // commits. They must always describe the very same resource history.
    peer: Option<Box<Manifest>>,
    // A failed handoff may undo only the physical file this write installed.
    receipt: Option<MemberVersion>,
}

/// Keep the previous manifest until the package publication is durable.
pub(crate) struct FreezeIndex {
    manifest: Manifest,
    previous: Option<Vec<u8>>,
    previous_peer: Option<Vec<u8>>,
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
        let previous_peer = self.archive.peer.as_ref().and_then(|p| p.original.clone());
        let recording_version =
            self.preserve_index(path, project, Some(next), recording, verify)?;
        Ok(FreezeIndex {
            manifest: self.archive,
            previous,
            previous_peer,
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

    pub(crate) fn rollback(mut self) -> io::Result<()> {
        self.manifest.verify()?;
        if let Some(peer) = self.manifest.peer.take() {
            peer.restore(self.previous_peer)?;
        }
        self.manifest.restore(self.previous)
    }
}

impl Manifest {
    fn restore(&self, previous: Option<Vec<u8>>) -> io::Result<()> {
        if previous == self.original {
            return self.verify();
        }
        let dir = self.store.directory(false)?;
        let path = dir.join(self.name());
        if let Some(previous) = previous {
            let (file, stage) = package_workspace::Staging::prepare(&path, &previous)?;
            reload::replace(
                file,
                &path,
                || {
                    stage.verify(&path)?;
                    self.verify()
                },
                |e| e,
            )
        } else {
            self.verify()?;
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
    let path = PackagePool::path(Some(before));
    let Some(bytes) = entries.get(&path) else {
        return Ok(());
    };
    let target = PackagePool::path(Some(after));
    if entries.contains_key(&target) || entries.contains_key(&PackagePool::path(None)) {
        return Err(invalid("Conflicting draft resource pool owners."));
    }
    let rebound = PackagePool::read(Some(before), bytes)?.encode(Some(after))?;
    entries.remove(&path);
    entries.insert(target, rebound);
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
        let mut file = Self::open_owner(path, owner(path, project))?;
        if crate::package_workspace::internal(path)
            && path.file_name().is_some_and(|name| name == "project.velto")
        {
            let alternate = PackagePool::owner((!project.id_persisted).then_some(&project.id));
            let peer = Self::open_owner(path, alternate)?;
            if peer.original.is_some() {
                if file.original.is_none()
                    || file.portable != peer.portable
                    || file.entries != peer.entries
                {
                    return Err(invalid("Conflicting package resource pool owners."));
                }
                file.peer = Some(Box::new(peer));
            }
        }
        Ok(file)
    }

    pub(super) fn prepare_owner(&mut self, path: &Path, next: &Project) -> io::Result<()> {
        if self.peer.is_none() {
            let peer = Self::open_owner(path, owner(path, next))?;
            if peer.original.is_some() {
                return Err(invalid(
                    "The target resource pool appeared during the edit.",
                ));
            }
            self.peer = Some(Box::new(peer));
        }
        Ok(())
    }

    fn open_owner(path: &Path, owner: String) -> io::Result<Self> {
        let mut file = Self {
            store: Store::beside(path),
            portable: crate::package_workspace::internal(path),
            owner,
            original: None,
            entries: BTreeMap::new(),
            peer: None,
            receipt: None,
        };
        if let Some(bytes) = file.read()? {
            (file.portable, file.entries) = file.decode(&bytes)?;
            file.original = Some(bytes);
        }
        Ok(file)
    }

    pub(super) fn decode(&self, bytes: &[u8]) -> io::Result<(bool, BTreeMap<String, Entry>)> {
        let index = Index::checked(bytes, &self.owner)?;
        Ok((index.format == PORTABLE, index.entries))
    }

    // Only a verified checkout supplies the base. The live index must still
    // match its exact owner, as must every explicitly named delta member.
    pub(super) fn decode_base(&self, bytes: &[u8]) -> io::Result<(bool, BTreeMap<String, Entry>)> {
        self.decode(bytes).or_else(|_| {
            let index = PackagePool::read(None, bytes)?.0;
            Ok((index.format == PORTABLE, index.entries))
        })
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
        let file = if package_workspace::internal(&path) {
            package_workspace::regular_member(&path)?
        } else {
            fs::File::open(path)?
        };
        file.take(MAX_INDEX + 1).read_to_end(&mut bytes)?;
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
        if let Some(peer) = &self.peer {
            peer.verify()?;
        }
        if let Some(receipt) = &self.receipt {
            let path = self.store.directory(false)?.join(self.name());
            return receipt.verify(&path).map_err(io::Error::other);
        }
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
        // Preserve a pre-existing empty index across an owner transition.
        if self.entries.is_empty() && self.original.is_none() {
            verify()?;
            return self.verify();
        }
        let Some(mut peer) = self.peer.take() else {
            return self.save_one(verify);
        };
        let previous = peer.original.clone();
        peer.portable = self.portable;
        peer.entries.clone_from(&self.entries);
        peer.save_one(|| {
            verify()?;
            self.verify()
        })?;
        if let Err(reason) = self.save_one(|| {
            verify()?;
            peer.verify()
        }) {
            peer.restore(previous).map_err(|rollback| {
                io::Error::other(format!(
                    "{reason} Could not restore the peer pool. {rollback}"
                ))
            })?;
            return Err(reason);
        }
        self.peer = Some(peer);
        Ok(())
    }

    fn save_one(&mut self, verify: impl Fn() -> io::Result<()>) -> io::Result<()> {
        let bytes = self.encode()?;
        if self.original.as_ref() == Some(&bytes) {
            verify()?;
            return self.verify();
        }
        let dir = self.store.directory(true)?;
        let path = dir.join(self.name());
        let (file, stage) = package_workspace::Staging::prepare(&path, &bytes)?;
        let mut receipt = package_workspace::internal(&path)
            .then(|| MemberVersion::staged(&file))
            .transpose()?;
        let staged = file.path().to_owned();
        let check = || {
            verify()?;
            stage.verify(&path)?;
            if let Some(version) = &receipt {
                version.verify(&staged).map_err(io::Error::other)?;
            }
            self.verify()
        };
        let published = if self.original.is_none() {
            check()?;
            file.persist_noclobber(path).map_err(|e| e.error)?
        } else {
            let published = file.as_file().try_clone()?;
            reload::replace(file, &path, check, |e| e)?;
            published
        };
        if let Some(staged) = receipt {
            receipt = Some(
                MemberVersion::published(published, Sha256::digest(&bytes).into())
                    .unwrap_or(staged),
            );
        }
        self.receipt = receipt;
        self.original = Some(bytes);
        Ok(())
    }
}

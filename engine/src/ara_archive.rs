//! An ARA document is one opaque, immutable container. The session owns its
//! inner streams. The storage key covers every byte of the outer container.
use crate::{
    model::{Project, media::AraBinding},
    package, package_workspace,
    plugin_state::resources::{Resource, Store},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

#[cfg(test)]
mod tests;

const LIMIT: u64 = 64 * 1024 * 1024;

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid or corrupt ARA document archive.",
    )
}

fn hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
}

fn member(digest: &str) -> io::Result<PathBuf> {
    if !hex(digest) {
        return Err(invalid());
    }
    Ok(format!(".velto-resources/{digest}.blob").into())
}

fn open(project: &Path, path: &Path) -> io::Result<(File, u64)> {
    let _directory = package::resource_directory(project, false)?;
    let file = package_workspace::regular_member(&project.with_file_name(path))?;
    let size = file.metadata()?.len();
    if !(1..=LIMIT).contains(&size) {
        return Err(invalid());
    }
    Ok((file, size))
}

pub(crate) fn store(project: &Path, bytes: &[u8]) -> Result<String, String> {
    let write = || -> io::Result<String> {
        if !(1..=LIMIT).contains(&(bytes.len() as u64)) {
            return Err(invalid());
        }
        let key = Resource::of(bytes).map_err(|_| invalid())?;
        let digest = key.digest();
        package::check_archive_capacity(project, &key)?;
        let _directory = package::resource_directory(project, true)?;
        let path = project.with_file_name(member(digest)?);
        if path.try_exists()? {
            package_workspace::regular_member(&path)?;
        }
        let store = Store::beside(project);
        store.prepare(&key, bytes)?.publish()?;
        Ok(digest.to_owned())
    };
    write().map_err(|e| format!("Could not store the ARA document archive. {e}"))
}

pub(crate) fn load(project: &Path, digest: &str) -> Result<Vec<u8>, String> {
    let read = || -> io::Result<Vec<u8>> {
        let (mut file, size) = open(project, &member(digest)?)?;
        let mut data = vec![0; size as usize];
        file.read_exact(&mut data)?;
        if file.read(&mut [0])? != 0 || format!("{:x}", Sha256::digest(&data)) != digest {
            return Err(invalid());
        }
        Ok(data)
    };
    read().map_err(|e| format!("Could not read the ARA document archive. {e}"))
}

/// Forks can restore the same document into a new modification. The original
/// media identity, native bounds and processor build must still agree.
fn owner(binding: &AraBinding) -> String {
    let mut hash = Sha256::new();
    for field in [
        &binding.source_id,
        &binding.source_fingerprint,
        &binding.module_id,
        &binding.class_id,
        &binding.fingerprint,
    ] {
        hash.update(field.as_bytes());
        hash.update([0]);
    }
    hash.update(binding.sample_rate.to_le_bytes());
    hash.update(binding.source_frames.to_le_bytes());
    hash.update(binding.channels.to_le_bytes());
    format!("{:x}", hash.finalize())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Archive {
    pub(crate) data: Resource,
    pub(crate) owner: String,
}

impl Archive {
    pub(crate) fn id(digest: &str) -> String {
        format!("ara_archive:{digest}")
    }

    pub(crate) fn valid_for(&self, id: &str) -> bool {
        self.data.len() != 0 && hex(&self.owner) && id == Self::id(self.data.digest())
    }

    pub(crate) fn matches(&self, binding: &AraBinding) -> bool {
        binding.archive_digest.as_deref() == Some(self.data.digest())
            && self.owner == owner(binding)
    }

    /// A rebase examines a private delta before any of its bytes may be
    /// written to the shared checkout. The normal package pass hashes them.
    pub(crate) fn reference(
        project: &Path,
        binding: &AraBinding,
        pending: Option<&BTreeMap<PathBuf, Vec<u8>>>,
    ) -> io::Result<Self> {
        let digest = binding.archive_digest.as_deref().ok_or_else(invalid)?;
        let key = member(digest)?;
        let size = match pending.and_then(|entries| entries.get(&key)) {
            Some(bytes) => bytes.len() as u64,
            None => open(project, &key)?.1,
        };
        if !(1..=LIMIT).contains(&size) {
            return Err(invalid());
        }
        Ok(Self {
            data: format!("sha256:{size}:{digest}")
                .parse()
                .map_err(|_| invalid())?,
            owner: owner(binding),
        })
    }
}

pub(crate) fn bindings(project: &Project) -> impl Iterator<Item = &AraBinding> {
    project
        .tracks
        .iter()
        .flat_map(|t| t.all_clips())
        .filter_map(|clip| {
            clip.media
                .as_ref()?
                .edits
                .ara
                .as_ref()
                .filter(|a| a.archive_digest.is_some())
        })
}

pub(crate) fn references(path: &Path, project: &Project) -> io::Result<BTreeSet<Resource>> {
    bindings(project)
        .map(|a| Archive::reference(path, a, None).map(|archive| archive.data))
        .collect()
}

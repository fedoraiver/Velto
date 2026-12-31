//! A single immutable resource makes the document and both VST3 streams one
//! history step. A copied placement may change modification ID, never owner.
use super::{AraBinding, Target, native};
use crate::plugin_state::{Snapshot, StateRef, resources::Store};
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"VELTARA1";
const LIMIT: usize = 64 * 1024 * 1024;
const ABSENT: u32 = u32::MAX;
const INVALID: &str = "Invalid, damaged or mismatched ARA document.";
const HEADER: usize = MAGIC.len() + 32 + 32 + 3 * 4;

fn owner(binding: &AraBinding) -> [u8; 32] {
    // Use the same field order as the package resource identity.
    let mut hash = Sha256::new();
    for value in [
        &binding.source_id,
        &binding.source_fingerprint,
        &binding.module_id,
        &binding.class_id,
        &binding.fingerprint,
    ] {
        hash.update(value.as_bytes());
        hash.update([0]);
    }
    hash.update(binding.sample_rate.to_le_bytes());
    hash.update(binding.source_frames.to_le_bytes());
    hash.update(binding.channels.to_le_bytes());
    hash.finalize().into()
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn encode(
    binding: &AraBinding,
    checkpoint: &native::Checkpoint,
) -> Result<Vec<u8>, String> {
    let state = checkpoint.state.as_ref();
    let segments = [
        Some(checkpoint.archive.as_slice()),
        state.map(|s| s.component.as_slice()),
        state.and_then(|s| s.controller.as_deref()),
    ];
    let len = segments
        .iter()
        .flatten()
        .try_fold(HEADER, |len, bytes| len.checked_add(bytes.len()))
        .filter(|&len| len <= LIMIT)
        .ok_or("The complete ARA document cannot exceed 64 MiB.")?;
    if checkpoint.archive.is_empty() {
        return Err(INVALID.into());
    }
    let mut bytes = Vec::with_capacity(len);
    bytes.extend(MAGIC);
    bytes.extend(owner(binding));
    bytes.extend(Sha256::digest(&checkpoint.archive));
    for segment in segments {
        bytes.extend(segment.map_or(ABSENT, |s| s.len() as u32).to_le_bytes());
    }
    for segment in segments.into_iter().flatten() {
        bytes.extend(segment);
    }
    Ok(bytes)
}

pub(super) fn decode(binding: &AraBinding, bytes: &[u8]) -> Result<native::Checkpoint, String> {
    if !(HEADER..=LIMIT).contains(&bytes.len())
        || &bytes[..8] != MAGIC
        || bytes[8..40] != owner(binding)
        || binding.archive_digest.as_deref() != Some(digest(bytes).as_str())
    {
        return Err(INVALID.into());
    }
    let mut data = &bytes[HEADER..];
    let mut read = |at: usize| -> Result<Option<Vec<u8>>, String> {
        let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        if len == ABSENT {
            return Ok(None);
        }
        let (segment, tail) = data.split_at_checked(len as usize).ok_or(INVALID)?;
        data = tail;
        Ok(Some(segment.to_vec()))
    };
    let archive = read(72)?.filter(|s| !s.is_empty()).ok_or(INVALID)?;
    let component = read(76)?;
    let controller = read(80)?;
    if !data.is_empty()
        || (component.is_none() && controller.is_some())
        || Sha256::digest(&archive)[..] != bytes[40..72]
    {
        return Err(INVALID.into());
    }
    Ok(native::Checkpoint {
        archive,
        state: component.map(|component| Snapshot {
            component,
            controller,
        }),
    })
}

impl Target {
    pub(super) fn start(
        &self,
        generation: u64,
        rate: u32,
        offline: bool,
    ) -> Result<(native::Start, Store, tempfile::TempDir), String> {
        // Only the envelope belongs in the package. Rebuild the two streams
        // in a private store, kept alive until the worker has been reaped.
        let resources = tempfile::tempdir().map_err(|e| e.to_string())?;
        let store = Store::beside(&resources.path().join("companion.velto"));
        let mut device = self.device.clone();
        let mut binding = self.binding.clone();
        let mut archive = None;
        if let Some(hash) = &binding.archive_digest {
            let bytes = crate::ara_archive::load(&self.path, hash)?;
            let saved = decode(&binding, &bytes)?;
            binding.archive_digest = Some(digest(&saved.archive));
            archive = Some(saved.archive);
            if let Some(state) = saved.state {
                let reference = StateRef::capture(&device.plugin_id(), 1, &state)?;
                reference.save(&store, &state).map_err(|e| e.to_string())?;
                device = device.with_state(reference)?;
            }
        }
        Ok((
            native::Start {
                generation,
                rate,
                offline,
                device,
                source: self.source.clone(),
                binding,
                playback: self.playback.clone(),
                name: Some(self.uid.clone()),
                archive,
            },
            store,
            resources,
        ))
    }
}

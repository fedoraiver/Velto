//! A history object is an untrusted package, never a list of paths to install.
use super::*;
use crate::resource_pool::{Content, Pool};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

// Both manifests have already passed the package reader's owner, schema and
// dependency checks. Retain newer versions before the historical selection.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    format: u32,
    owner: String,
    entries: BTreeMap<String, Retained>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Retained {
    protected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recording_version: Option<String>,
    versions: Vec<Content>,
}

fn retain_versions(current: &[u8], historical: &[u8]) -> Result<Vec<u8>, String> {
    let decode = |bytes: &[u8]| serde_json::from_slice::<Archive>(bytes).map_err(|e| e.to_string());
    let current = decode(current)?;
    let mut restored = decode(historical)?;
    if restored.owner != current.owner || restored.format != current.format {
        return Err("Incompatible snapshot resource inventories.".into());
    }
    for (id, mut existing) in current.entries {
        let Some(target) = restored.entries.get_mut(&id) else {
            restored.entries.insert(id, existing);
            continue;
        };
        target.protected |= existing.protected;
        if let Some(recorded) = existing.recording_version {
            if target
                .recording_version
                .as_ref()
                .is_some_and(|v| v != &recorded)
            {
                return Err("Conflicting snapshot recording versions.".into());
            }
            target.recording_version = Some(recorded);
        }
        let mut seen = BTreeSet::new();
        let mut versions = Vec::new();
        for version in target
            .versions
            .drain(..)
            .rev()
            .chain(existing.versions.drain(..).rev())
        {
            let bytes = serde_json::to_vec(&version).map_err(|e| e.to_string())?;
            if seen.insert(Sha256::digest(bytes)) {
                versions.push(version);
            }
        }
        versions.reverse();
        target.versions = versions;
    }
    serde_json::to_vec(&restored).map_err(|e| e.to_string())
}

impl Workspace {
    /// Return a restorable overlay on the verified shared head. Extraction and
    /// any resource retention happen only inside disposable private checkouts.
    pub(crate) fn snapshot_delta(&self, snapshot: &[u8]) -> Result<(String, Entries), String> {
        let mut candidate = self.fork_draft(false)?;
        let stage = tempfile::tempdir_in(&candidate.root).map_err(error)?;
        let root = stage.path();
        let (mode, index) = package::unpack_snapshot(snapshot, root).map_err(error)?;
        let links = Path::new(package::LINKS);
        if mode != self.mode || index.get(links) != self.baseline.get(links) {
            return Err("A snapshot cannot change package media mode or external links.".into());
        }
        let current = candidate.base_text()?;
        let (old, states) = crate::format::parse_with_states(&current)?;
        let source = read_text(root, &index)?;
        let (next, next_states) = crate::format::parse_with_states(&source)?;
        if !old.id_persisted || !next.id_persisted || old.id != next.id {
            return Err("Expected a snapshot of the same persisted project.".into());
        }
        Pool::open(&root.join(PROJECT), &next, &source, &next_states)
            .and_then(|pool| pool.verify_dependencies())
            .map_err(error)?;

        let mut entries = Entries::new();
        for (key, hash) in &index {
            if key == Path::new(PROJECT) || self.baseline.get(key) == Some(hash) {
                continue;
            }
            if self.baseline.contains_key(key) && !manifest(key) {
                return Err("A snapshot cannot replace an immutable package member.".into());
            }
            let mut data = read_member(root, key, hash)?;
            if manifest(key)
                && let Some(base) = candidate.base_manifest()
            {
                data = retain_versions(base, &data)?;
                if data == base {
                    continue;
                }
            }
            entries.insert(key.clone(), data);
        }
        stage.close().map_err(error)?;

        // A live plugin or media file can predate its first pool entry. Use
        // the normal text transition to retain it in the private checkout.
        if self
            .baseline
            .keys()
            .any(|key| !manifest(key) && !index.contains_key(key))
        {
            package::validate_draft(&mode, &source, &entries).map_err(error)?;
            candidate.baseline =
                candidate.install(&source, &entries, |target| Ok(target.clone()))?;
            Pool::open(&candidate.project, &old, &current, &states)
                .and_then(|pool| {
                    pool.preserve(
                        &candidate.project,
                        &old,
                        Some((&next, &source, &next_states)),
                        None,
                        || candidate.lease().verify(),
                    )
                })
                .map_err(error)?;
            drop(entries);
            entries = candidate.draft_entries()?;
            if entries.contains_key(links) {
                return Err("Snapshot retention cannot change external links.".into());
            }
            candidate = self.fork_draft(false)?;
        }
        candidate.restore_draft(&source, &entries)?;
        self.check(&self.baseline).map_err(error)?;
        self.verify_original()?;
        Ok((source, entries))
    }
}

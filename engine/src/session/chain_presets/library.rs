//! Settings-scoped, immutable manifests. The manifest is the last file
//! published. Its content ID pins the exact state digests and all mappings.
use super::{Chain, Outcome, Session, invalid, io_error};
use crate::{
    model::chain_presets::ChainSummary,
    plugin_state::{
        copy_blobs, referenced_resources,
        resources::{Store, linked},
    },
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const MAX_MANIFEST: u64 = 8 * 1024 * 1024;
const MAX_ENTRIES: usize = 1024;

pub(super) struct Library(PathBuf);

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn damaged() -> (&'static str, String) {
    invalid("Missing, changed or corrupt chain preset. Refresh the library.")
}

impl Library {
    pub(super) fn new(settings: &Path) -> Outcome<Self> {
        let mut name = settings.file_name().ok_or_else(damaged)?.to_owned();
        name.push(".chains");
        Ok(Self(settings.with_file_name(name)))
    }

    fn directory(&self, create: bool) -> Outcome<bool> {
        if create
            && let Err(error) = fs::create_dir(&self.0)
            && error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(io_error(error));
        }
        match fs::symlink_metadata(&self.0) {
            Ok(meta) if meta.is_dir() && !linked(&meta) => Ok(true),
            Err(e) if !create && e.kind() == io::ErrorKind::NotFound => Ok(false),
            _ => Err(damaged()),
        }
    }

    fn manifest(&self, id: &str) -> Outcome<PathBuf> {
        if !valid_id(id) {
            return Err(invalid("Choose an ID from list_chain_presets."));
        }
        Ok(self.0.join(format!("{id}.json")))
    }

    pub(super) fn read(&self, id: &str) -> Outcome<Chain> {
        let path = self.manifest(id)?;
        if !self.directory(false)? {
            return Err(damaged());
        }
        let meta = fs::symlink_metadata(&path).map_err(|_| damaged())?;
        if !meta.is_file() || linked(&meta) || meta.len() > MAX_MANIFEST {
            return Err(damaged());
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| file.take(MAX_MANIFEST + 1).read_to_end(&mut bytes))
            .map_err(io_error)?;
        if bytes.len() as u64 != meta.len() || digest(&bytes) != id {
            return Err(damaged());
        }
        let chain: Chain = serde_json::from_slice(&bytes).map_err(|_| damaged())?;
        chain.validate().map_err(invalid)?;
        Ok(chain)
    }

    /// ARA and ordinary state share a content store, but never an owner.
    pub(super) fn verify(&self, id: &str, chain: &Chain) -> Outcome<()> {
        let path = self.manifest(id)?;
        if !self.directory(false)? {
            return Err(damaged());
        }
        let store = Store::beside(&path);
        for key in referenced_resources(&chain.states) {
            let bytes = store
                .read(key)
                .map_err(|_| invalid("Missing or damaged chain state."))?;
            check_stream(&bytes)?;
        }
        Ok(())
    }

    pub(super) fn publish(&self, session: &Session, id: &str, chain: &Chain) -> Outcome<()> {
        let path = self.manifest(id)?;
        let source = Store::beside(&path);
        let target = Store::beside(&session.path);
        let mut files = Vec::new();
        for key in referenced_resources(&chain.states) {
            let bytes = source.read(key).map_err(io_error)?;
            check_stream(&bytes)?;
            files.push(target.prepare(key, &bytes).map_err(io_error)?);
        }
        self.read(id)?;
        session.verify_source()?;
        for file in files {
            file.publish().map_err(io_error)?;
        }
        Ok(())
    }

    fn ids(&self) -> Outcome<Vec<String>> {
        let mut ids = Vec::new();
        if self.directory(false)? {
            for entry in fs::read_dir(&self.0).map_err(io_error)? {
                let name = entry.map_err(io_error)?.file_name();
                let Some(id) = name
                    .to_str()
                    .and_then(|name| name.strip_suffix(".json"))
                    .filter(|id| valid_id(id))
                else {
                    continue;
                };
                if ids.len() >= MAX_ENTRIES {
                    return Err(invalid("The chain library exceeds 1024 entries."));
                }
                ids.push(id.to_owned());
            }
        }
        Ok(ids)
    }

    fn entries(&self) -> Outcome<(Vec<ChainSummary>, usize)> {
        let mut rows = Vec::new();
        let mut skipped = 0;
        for id in self.ids()? {
            match self.read(&id) {
                Ok(chain) => rows.push(chain.summary(id)),
                Err(_) => skipped += 1,
            }
        }
        rows.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        Ok((rows, skipped))
    }

    fn save(&self, session: &Session, chain: &Chain) -> Outcome<ChainSummary> {
        let bytes = serde_json::to_vec(chain).map_err(|_| damaged())?;
        if bytes.len() as u64 > MAX_MANIFEST {
            return Err(invalid("Chain preset metadata exceeds 8 MiB."));
        }
        let id = digest(&bytes);
        let path = self.manifest(&id)?;
        let ids = self.ids()?;
        if ids.len() >= MAX_ENTRIES && !ids.contains(&id) {
            return Err(invalid("The chain library already contains 1024 entries."));
        }
        for (instance, reference) in &chain.states {
            let snapshot = session.checked_snapshot(instance, reference)?;
            check_stream(&snapshot.component)?;
            if let Some(controller) = &snapshot.controller {
                check_stream(controller)?;
            }
        }
        self.directory(true)?;
        let mut file = NamedTempFile::new_in(&self.0).map_err(io_error)?;
        file.write_all(&bytes).map_err(io_error)?;
        file.as_file().sync_all().map_err(io_error)?;
        session.verify_source()?;
        copy_blobs(referenced_resources(&chain.states), &session.path, &path).map_err(io_error)?;
        if !self.directory(false)? {
            return Err(damaged());
        }
        session.verify_source()?;
        if let Err(error) = file.persist_noclobber(path)
            && error.error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(io_error(error.error));
        }
        self.read(&id)?;
        Ok(chain.summary(id))
    }
}

fn check_stream(bytes: &[u8]) -> Outcome<()> {
    if bytes.starts_with(b"VELTARA1") {
        return Err(invalid("ARA documents cannot be used as chain state."));
    }
    Ok(())
}

impl Session {
    pub(in crate::session) fn list_chain_presets(&self) -> Outcome<Value> {
        let (presets, skipped) = Library::new(self.settings.path())?.entries()?;
        Ok(json!({"presets":presets, "skipped":skipped}))
    }

    pub(in crate::session) fn save_chain_preset(
        &self,
        revision: u64,
        track: &str,
        name: &str,
    ) -> Outcome<Value> {
        self.check_plugin_revision(revision)?;
        let chain = Chain::capture(
            self.project()?,
            &self.doc.source,
            &self.plugins.index,
            track,
            name,
        )
        .map_err(invalid)?;
        self.check_chain_ownership(&chain)?;
        let preset = Library::new(self.settings.path())?.save(self, &chain)?;
        Ok(json!({"revision":revision,"preset":preset,"changed":false}))
    }
}

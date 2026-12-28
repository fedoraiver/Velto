//! Read the local files pinned at launch. Never follow a registry record to a path.
use crate::plugin_state::resources::linked;
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};

const BAD_MATCH: &str = "Expected a current, private adapter registry and matching file.";

pub(super) fn data(path: &Path) -> Result<Vec<u8>, String> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || linked(&meta) || meta.len() > LIMIT {
        return Err(BAD_MATCH.into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != meta.len() {
        return Err(BAD_MATCH.into());
    }
    Ok(bytes)
}

pub(super) fn registry(root: &Path, pin: &str) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(root).map_err(|e| e.to_string())?;
    if !meta.is_dir() || linked(&meta) {
        return Err(BAD_MATCH.into());
    }
    let mut entries = fs::read_dir(root).map_err(|e| e.to_string())?;
    if !matches!(entries.next(), Some(Ok(e)) if e.file_name() == "adapters.json")
        || entries.next().is_some()
    {
        return Err(BAD_MATCH.into());
    }
    let bytes = data(&root.join("adapters.json"))?;
    if format!("{:x}", Sha256::digest(&bytes)) != pin {
        return Err(BAD_MATCH.into());
    }
    Ok(bytes)
}

//! Read the local files pinned at launch. Never follow a registry record to a path.
use crate::plugin_state::resources::linked;
use serde::Deserialize;
use serde_json::Value;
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Match {
    interface: String,
    format: String,
    pub instance_id: String,
    pub class_id: String,
    pub plugin_version: String,
    pub registry_sha256: String,
    pub adapter_id: String,
    pub adapter_version: String,
    pub sha256: String,
    pub permissions: Vec<String>,
    pub parameters: Vec<Value>,
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn name(s: &str) -> bool {
    (1..=96).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn version(s: &str) -> bool {
    s.split('.').count() == 3
        && s.split('.').all(|n| {
            (1..=9).contains(&n.len())
                && (n == "0" || !n.starts_with('0'))
                && n.bytes().all(|b| b.is_ascii_digit())
        })
}

impl Match {
    pub(super) fn verify(&self, root: &Path, handler: Option<&str>) -> Result<(), String> {
        let m = self;
        if m.interface != "adapter"
            || m.format != "vst3"
            || m.class_id.len() != 32
            || m.class_id.to_ascii_uppercase() != m.class_id
            || !m.class_id.bytes().all(|b| b.is_ascii_hexdigit())
            || m.class_id.bytes().all(|b| b == b'0')
            || !version(&m.plugin_version)
            || !version(&m.adapter_version)
            || !(1..=64).contains(&m.parameters.len())
        {
            return Err(BAD_MATCH.into());
        }
        let index: Value =
            serde_json::from_slice(&registry(root, &m.registry_sha256)?).map_err(|_| BAD_MATCH)?;
        let mut count = 0;
        for (id, record) in index["adapters"].as_object().ok_or(BAD_MATCH)? {
            if record["enabled"] != true {
                continue;
            }
            let raw = record["manifest"].as_str().ok_or(BAD_MATCH)?;
            let manifest: Value =
                serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|_| BAD_MATCH)?;
            let target = &manifest["target"];
            if target["format"] != "vst3"
                || !target["class_id"]
                    .as_str()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&m.class_id))
                || !target["versions"]
                    .as_array()
                    .is_some_and(|vs| vs.iter().any(|v| v == &m.plugin_version))
            {
                continue;
            }
            count += 1;
            let valid_handler = match handler {
                Some(pin) => {
                    manifest["path"].is_string()
                        && manifest["sha256"] == pin
                        && record["script"]
                            .as_str()
                            .is_some_and(|s| s.len() <= 16384 && digest(s.as_bytes()) == pin)
                }
                None => {
                    record["script"].is_null()
                        && manifest.get("path").is_none()
                        && manifest.get("sha256").is_none()
                }
            };
            let mut permissions: Vec<String> =
                serde_json::from_value(manifest["permissions"].clone()).map_err(|_| BAD_MATCH)?;
            permissions.sort();
            if id != &m.adapter_id
                || manifest["id"] != *id
                || manifest["version"] != m.adapter_version
                || digest(raw.as_bytes()) != m.sha256
                || permissions != m.permissions
                || manifest["parameters"].as_array() != Some(&m.parameters)
                || !valid_handler
            {
                return Err(BAD_MATCH.into());
            }
        }
        if count != 1 {
            return Err(BAD_MATCH.into());
        }
        Ok(())
    }
}

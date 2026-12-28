//! The local operator pins the exact worker output. The index separately
//! authenticates the installed source and its complete, enabled declaration.
use super::{BAD_PLAN, Definition, Provider, data, registry};
use crate::model::parameters::Kind;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plan {
    version: u32,
    pub binding: Match,
    pub routes: Vec<Route>,
    handler_sha256: String,
    vendors: Vec<String>,
    pub preset: Option<Preset>,
    #[serde(default)]
    pub windows: BTreeMap<String, WindowMode>,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum WindowMode {
    Read,
    ReadWrite,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Route {
    pub key: String,
    pub read: String,
    pub write: Option<String>,
    pub cc: Option<Vec<u8>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preset {
    sha256: String,
    pub values: BTreeMap<String, u8>,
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
    permissions: Vec<String>,
    parameters: Vec<Value>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn name(s: &str) -> bool {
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

impl Plan {
    pub fn load(root: &Path, path: &Path, pin: &str) -> Result<Self, String> {
        let bytes = data(path)?;
        if digest(&bytes) != pin {
            return Err("Offline mapping SHA-256 mismatch.".into());
        }
        let plan: Self = serde_json::from_slice(&bytes).map_err(|_| BAD_PLAN)?;
        let m = &plan.binding;
        if plan.version != 1
            || m.interface != "adapter"
            || m.format != "vst3"
            || m.class_id.len() != 32
            || m.class_id.to_ascii_uppercase() != m.class_id
            || !m.class_id.bytes().all(|b| b.is_ascii_hexdigit())
            || m.class_id.bytes().all(|b| b == b'0')
            || !version(&m.plugin_version)
            || !version(&m.adapter_version)
            || !(1..=64).contains(&m.parameters.len())
            || !(1..=64).contains(&plan.routes.len())
        {
            return Err(BAD_PLAN.into());
        }
        let index: Value =
            serde_json::from_slice(&registry(root, &m.registry_sha256)?).map_err(|_| BAD_PLAN)?;
        let mut count = 0;
        for (id, record) in index["adapters"].as_object().ok_or(BAD_PLAN)? {
            if record["enabled"] != true {
                continue;
            }
            let raw = record["manifest"].as_str().ok_or(BAD_PLAN)?;
            let manifest: Value =
                serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|_| BAD_PLAN)?;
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
            let script = record["script"].as_str().ok_or(BAD_PLAN)?;
            let mut permissions: Vec<String> =
                serde_json::from_value(manifest["permissions"].clone()).map_err(|_| BAD_PLAN)?;
            permissions.sort();
            if id != &m.adapter_id
                || manifest["id"] != *id
                || manifest["version"] != m.adapter_version
                || digest(raw.as_bytes()) != m.sha256
                || permissions != m.permissions
                || manifest["parameters"].as_array() != Some(&m.parameters)
                || manifest["path"].as_str().is_none()
                || script.len() > 16384
                || manifest["sha256"] != plan.handler_sha256
                || digest(script.as_bytes()) != plan.handler_sha256
            {
                return Err(BAD_PLAN.into());
            }
        }
        if count != 1 {
            return Err(BAD_PLAN.into());
        }
        Ok(plan)
    }

    pub fn fields(&self) -> Result<BTreeMap<String, Definition>, String> {
        let mut fields = BTreeMap::new();
        let mut permissions = BTreeSet::from(["code.run"]);
        let mut vendors = Vec::new();
        let mut presets = BTreeSet::new();
        let mut windows = BTreeSet::new();
        for p in &self.binding.parameters {
            let field: Definition = serde_json::from_value(p.clone()).map_err(|_| BAD_PLAN)?;
            if field.provider == Provider::Window {
                permissions.insert("plugins.load");
                permissions.insert("windows.control");
                if !self.windows.contains_key(&field.key) {
                    continue;
                }
                windows.insert(field.key.clone());
            }
            let named = field
                .source
                .as_str()
                .is_some_and(|s| name(s) && !s.starts_with('.'));
            let valid = match field.provider {
                Provider::Vst3 => field.source.as_u64().is_some_and(|n| n <= u32::MAX as u64),
                Provider::Macro => named,
                Provider::Window => named && !field.automatable && !field.realtime,
                Provider::MidiCc => field.source.as_u64().is_some_and(|n| n <= 127),
                Provider::VendorApi => {
                    vendors.push(p["source"].as_str().ok_or(BAD_PLAN)?);
                    named
                }
                Provider::PresetFile => {
                    presets.insert(p["source"].as_str().ok_or(BAD_PLAN)?);
                    named && !field.writable
                }
                _ => false,
            };
            permissions.insert(if field.provider == Provider::PresetFile {
                "files.read"
            } else {
                "plugins.load"
            });
            let normalized = matches!(
                field.provider,
                Provider::Vst3 | Provider::Macro | Provider::Window
            );
            if !valid
                || !name(&field.key)
                || field.min != Some(0.0)
                || (field.kind, field.max)
                    != if normalized {
                        (Kind::Scalar, Some(1.0))
                    } else {
                        (Kind::Integer, Some(127.0))
                    }
                || fields.insert(field.key.clone(), field).is_some()
            {
                return Err(BAD_PLAN.into());
            }
        }
        vendors.sort();
        if vendors != self.vendors
            || windows.iter().ne(self.windows.keys())
            || permissions
                .into_iter()
                .ne(self.binding.permissions.iter().map(String::as_str))
        {
            return Err(BAD_PLAN.into());
        }
        match &self.preset {
            None if presets.is_empty() => (),
            Some(p)
                if !presets.is_empty()
                    && p.sha256.len() == 64
                    && p.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                    && p.values.values().all(|v| *v <= 127)
                    && presets.into_iter().eq(p.values.keys().map(String::as_str)) =>
            {
                ()
            }
            _ => return Err(BAD_PLAN.into()),
        }
        Ok(fields)
    }
}

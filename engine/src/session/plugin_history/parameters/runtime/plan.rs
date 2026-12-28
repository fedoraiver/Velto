//! The local operator pins the exact worker output. The index separately
//! authenticates the installed source and its complete, enabled declaration.
use super::super::registry::{Match, data, digest, name};
use super::{BAD_PLAN, Definition, Provider};
use crate::model::parameters::Kind;
use serde::Deserialize;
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

impl Plan {
    pub fn load(root: &Path, path: &Path, pin: &str) -> Result<Self, String> {
        let bytes = data(path)?;
        if digest(&bytes) != pin {
            return Err("Offline mapping SHA-256 mismatch.".into());
        }
        let plan: Self = serde_json::from_slice(&bytes).map_err(|_| BAD_PLAN)?;
        if plan.version != 1 || !(1..=64).contains(&plan.routes.len()) {
            return Err(BAD_PLAN.into());
        }
        plan.binding.verify(root, Some(&plan.handler_sha256))?;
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

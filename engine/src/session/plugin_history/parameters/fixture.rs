//! Inert, explicitly selected fixture. Nothing here opens a module, runs a
//! handler, interprets a vendor format or accepts a path from a client.
use super::{
    Access, Binding, Definition, ParameterValue, Provider, Registration, Session, Snapshot, Target,
};
use crate::plugin_state::resources::linked;
use crate::session::plugin_history::Adapter;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
};

const MANIFEST: &str = include_str!("../../../../../examples/adapters/mock-state.json");
const PLUGIN: &str = "mock_state";
const VERSION: u32 = 1;
const BAD_MATCH: &str = "Expected a current, complete demo.state match from adapters.py.";
const BAD_STATE: &str = "Invalid offline fixture state.";

struct Grant {
    root: PathBuf,
    registry_sha256: String,
    sha256: String,
    manifest: Value,
    fields: Vec<Definition>,
}

fn data(path: &Path) -> Result<Vec<u8>, String> {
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

fn registry(root: &Path, pin: &str) -> Result<Vec<u8>, String> {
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

impl Grant {
    fn load(root: PathBuf, result: &Value) -> Result<Self, String> {
        let manifest: Value = serde_json::from_str(MANIFEST).map_err(|e| e.to_string())?;
        let pin = result["registry_sha256"].as_str().ok_or(BAD_MATCH)?;
        let index: Value = serde_json::from_slice(&registry(&root, pin)?).map_err(|_| BAD_MATCH)?;
        let record = &index["adapters"]["demo.state"];
        let raw = record["manifest"].as_str().ok_or(BAD_MATCH)?;
        let sha256 = format!("{:x}", Sha256::digest(raw));
        if result["interface"] != "adapter"
            || result["format"] != "vst3"
            || result["class_id"] != manifest["target"]["class_id"]
            || result["plugin_version"] != manifest["target"]["versions"][0]
            || result["adapter_id"] != manifest["id"]
            || result["adapter_version"] != manifest["version"]
            || result["permissions"] != manifest["permissions"]
            || result["sha256"] != sha256
            || result["parameters"] != manifest["parameters"]
            || record["enabled"] != true
            || !record["script"].is_null()
            || serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}'))
                .ok()
                .as_ref()
                != Some(&manifest)
        {
            return Err(BAD_MATCH.into());
        }
        // Only opt in to sources implemented by this mock. Registering
        // additional declarations cannot expose new fields.
        let mut fields = Vec::new();
        for p in manifest["parameters"].as_array().unwrap() {
            if matches!(
                p["id"].as_str(),
                Some(
                    "mix"
                        | "voices"
                        | "mode"
                        | "enabled"
                        | "label"
                        | "model"
                        | "lfo.points"
                        | "modules.order"
                )
            ) {
                fields.push(serde_json::from_value(p.clone()).map_err(|e| e.to_string())?);
            }
        }
        Ok(Self {
            root,
            registry_sha256: pin.to_owned(),
            sha256,
            manifest,
            fields,
        })
    }
}

struct Fixture {
    grant: Rc<Grant>,
    state: Snapshot,
}

impl Session {
    pub(crate) fn bind_adapter_fixture(
        &mut self,
        root: PathBuf,
        path: &Path,
    ) -> Result<(), String> {
        let bytes = data(path)?;
        let result: Value =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .map_err(|_| BAD_MATCH)?;
        let id = result["instance_id"].as_str().ok_or(BAD_MATCH)?;
        let grant = Rc::new(Grant::load(root, &result)?);
        let target = Target {
            instance: id,
            plugin: PLUGIN,
            version: VERSION,
        };
        let revision = self.doc.revision;
        let state = self.plugin_snapshot(revision, target).map_err(|(_, e)| e)?;
        self.attach_plugin(revision, target, &Fixture { grant, state })
            .map_err(|(_, e)| e)
    }
}

impl Adapter for Fixture {
    fn parameters(&self) -> Option<&dyn Access> {
        Some(self)
    }

    fn stage(&self, state: &Snapshot) -> Result<Box<dyn Adapter>, String> {
        if state.component.len() > 128 * 1024
            || !state.component.starts_with(b"Velto.MockState/1\n")
        {
            return Err(BAD_STATE.into());
        }
        for field in &self.binding()?.fields {
            if !field.accepts(&self.read(state, field)?) {
                return Err(BAD_STATE.into());
            }
        }
        Ok(Box::new(Self {
            grant: self.grant.clone(),
            state: state.clone(),
        }))
    }

    fn capture(&self) -> Result<Snapshot, String> {
        Ok(self.state.clone())
    }
}

// Locate exactly one value in the fixture's tab-delimited records. Never
// reserialize unknown data, untouched numbers or the controller stream.
fn range(state: &Snapshot, field: &Definition) -> Result<std::ops::Range<usize>, String> {
    let key = field
        .source
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| field.source.to_string());
    let prefix = format!("{key}\t");
    let mut offset = 0;
    let mut found = None;
    for line in state.component.split(|&b| b == b'\n') {
        if line.starts_with(prefix.as_bytes()) {
            if found.is_some() {
                return Err(BAD_STATE.into());
            }
            found = Some(offset + prefix.len()..offset + line.len());
        }
        offset += line.len() + 1;
    }
    found.ok_or_else(|| BAD_STATE.into())
}

impl Access for Fixture {
    fn binding(&self) -> Result<Binding, String> {
        let grant = &self.grant;
        let current = registry(&grant.root, &grant.registry_sha256).is_ok();
        let mut fields = grant.fields.clone();
        if !current {
            // The explicitly bound mock can still report its standard ParamID.
            // No adapter field or write survives a changed approval.
            fields.retain(|f| f.provider == Provider::Vst3);
            for field in &mut fields {
                field.writable = false;
            }
        }
        let manifest = &grant.manifest;
        Ok(Binding {
            module: None,
            class_id: manifest["target"]["class_id"].as_str().unwrap().into(),
            plugin_version: manifest["target"]["versions"][0].as_str().unwrap().into(),
            plugin_id: PLUGIN.into(),
            state_version: VERSION,
            registration: current.then(|| Registration {
                id: manifest["id"].as_str().unwrap().into(),
                version: manifest["version"].as_str().unwrap().into(),
                sha256: grant.sha256.clone(),
            }),
            fallback: (!current).then_some("registry_changed_or_unavailable"),
            fields,
        })
    }

    fn read(&self, state: &Snapshot, field: &Definition) -> Result<ParameterValue, String> {
        serde_json::from_slice(&state.component[range(state, field)?]).map_err(|_| BAD_STATE.into())
    }

    fn write(
        &self,
        state: &mut Snapshot,
        field: &Definition,
        value: &ParameterValue,
    ) -> Result<(), String> {
        let range = range(state, field)?;
        let replacement = serde_json::to_vec(value).map_err(|e| e.to_string())?;
        state.component.splice(range, replacement);
        Ok(())
    }
}

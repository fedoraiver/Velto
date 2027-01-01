//! Versioned offline controls. No process, callback, path resolution or native
//! plugin API is available to a mapping once the engine has started.
use super::{
    Access, Binding, Definition, ParameterValue, Provider, Registration, Session, Snapshot, Target,
    registry::{Match, registry},
};
use crate::session::plugin_history::Adapter;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
};

#[path = "runtime/editor.rs"]
mod editor;
#[path = "runtime/plan.rs"]
mod plan;
#[cfg(test)]
#[path = "runtime/tests.rs"]
mod tests;

const PLUGIN: &str = "offline_controls";
const BAD_PLAN: &str = "Invalid or unauthorized offline adapter mapping.";
const BAD_STATE: &str = "Incompatible offline control state.";
const REVOKED: &str = "Offline adapter registration changed or is unavailable.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    format: String,
    class_id: String,
    plugin_version: String,
    slots: Vec<Vec<Endpoint>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    provider: Provider,
    source: Value,
    readable: bool,
    writable: bool,
}

impl Header {
    // Only the device can declare that two endpoints control the same slot.
    fn locate(&self, field: &Definition, write: bool) -> Result<usize, String> {
        let mut found = None;
        for (i, endpoints) in self.slots.iter().enumerate() {
            for e in endpoints {
                if (e.provider, &e.source) == (field.provider, &field.source)
                    && (found.replace(i).is_some() || !e.readable || (write && !e.writable))
                {
                    return Err(BAD_STATE.into());
                }
            }
        }
        found.ok_or_else(|| BAD_STATE.into())
    }
}

struct Control {
    field: Definition,
    write: Option<Definition>,
    storage: Storage,
    cc: Option<Vec<u8>>,
}

enum Storage {
    Slot(usize),
    Preset(u8),
    Window,
}

struct Grant {
    root: PathBuf,
    identity: Match,
    header: Vec<u8>,
    slots: usize,
    controls: BTreeMap<String, Control>,
    editor: Option<editor::Editor>,
}

fn header(state: &Snapshot) -> Result<&[u8], String> {
    if state.component.len() > 64 * 1024 || !state.component.ends_with(b"\n") {
        return Err(BAD_STATE.into());
    }
    Ok(state.component.split(|b| *b == b'\n').next().unwrap())
}

impl Grant {
    fn new(
        root: PathBuf,
        mut plan: plan::Plan,
        state: &Snapshot,
        approved: Option<&str>,
    ) -> Result<Self, String> {
        let raw = header(state)?;
        let device: Header = serde_json::from_slice(raw).map_err(|_| BAD_STATE)?;
        if device.format != "velto.offline/1"
            || device.class_id != plan.binding.class_id
            || (device.plugin_version != plan.binding.plugin_version && plan.windows.is_empty())
            || device.slots.len() > 64
        {
            return Err(BAD_STATE.into());
        }
        let fields = plan.fields()?;
        if approved.is_some_and(|id| id != plan.binding.instance_id || plan.windows.is_empty()) {
            return Err(BAD_PLAN.into());
        }
        let editor = approved
            .and_then(|_| editor::Editor::open(&plan.binding, &device, &fields, &plan.windows));
        // An unknown editor version leaves only the actual device's
        // standard read-only fields. Never expose the requested version.
        plan.binding.plugin_version = device.plugin_version.clone();
        let mut controls = BTreeMap::new();
        let mut occupied = BTreeSet::new();
        for route in plan.routes {
            let mut field = fields.get(&route.read).ok_or(BAD_PLAN)?.clone();
            if route.read != route.key || !field.readable {
                return Err(BAD_PLAN.into());
            }
            let write = route
                .write
                .map(|id| fields.get(&id).cloned().ok_or(BAD_PLAN))
                .transpose()?;
            let storage = if field.provider == Provider::Window {
                let mode = plan.windows.remove(&route.key).ok_or(BAD_PLAN)?;
                if (mode == plan::WindowMode::ReadWrite) != write.is_some()
                    || write
                        .as_ref()
                        .is_some_and(|w| w != &field || !w.writable || !w.undoable)
                {
                    return Err(BAD_PLAN.into());
                }
                if let Some(editor) = &editor {
                    field.key = editor.key(&route.key);
                }
                Storage::Window
            } else if field.provider == Provider::PresetFile {
                if write.is_some() {
                    return Err(BAD_PLAN.into());
                }
                let source = field.source.as_str().ok_or(BAD_PLAN)?;
                Storage::Preset(
                    *plan
                        .preset
                        .as_ref()
                        .and_then(|p| p.values.get(source))
                        .ok_or(BAD_PLAN)?,
                )
            } else {
                let slot = device.locate(&field, false)?;
                if !occupied.insert(slot) {
                    return Err(BAD_PLAN.into());
                }
                if let Some(w) = &write
                    && (!w.readable
                        || !w.writable
                        || !w.undoable
                        || w.kind != field.kind
                        || w.unit != field.unit
                        || (w != &field
                            && !matches!(
                                (field.provider, w.provider),
                                (Provider::Vst3, Provider::Macro)
                                    | (Provider::Macro, Provider::Vst3)
                            ))
                        || device.locate(w, true)? != slot)
                {
                    return Err(BAD_PLAN.into());
                }
                Storage::Slot(slot)
            };
            match (&route.cc, field.provider) {
                (Some(table), Provider::MidiCc)
                    if table.len() == 128
                        && table
                            .iter()
                            .copied()
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .eq(0..=127) =>
                {
                    ()
                }
                (None, p) if p != Provider::MidiCc => (),
                _ => return Err(BAD_PLAN.into()),
            }
            field.writable = write.is_some();
            field.undoable = write.is_some();
            field.automatable = false;
            field.realtime = false;
            let control = Control {
                field,
                write,
                storage,
                cc: route.cc,
            };
            let key = control.field.key.clone();
            if controls.insert(key, control).is_some() {
                return Err(BAD_PLAN.into());
            }
        }
        if !plan.windows.is_empty() {
            return Err(BAD_PLAN.into());
        }
        Ok(Self {
            root,
            identity: plan.binding,
            header: raw.to_vec(),
            slots: device.slots.len(),
            controls,
            editor,
        })
    }

    fn current(&self) -> bool {
        registry(&self.root, &self.identity.registry_sha256).is_ok()
    }

    fn check(&self) -> Result<Option<u64>, &'static str> {
        if !self.current() {
            if let Some(editor) = &self.editor {
                editor.close();
            }
            return Err("registry_changed_or_unavailable");
        }
        if let Some(editor) = &self.editor {
            return editor
                .generation(&self.identity)
                .map(Some)
                .ok_or("editor_unavailable");
        }
        if self
            .controls
            .values()
            .any(|c| matches!(c.storage, Storage::Window))
        {
            return Err("editor_unavailable");
        }
        Ok(None)
    }

    fn ranges(&self, state: &Snapshot) -> Result<Vec<Range<usize>>, String> {
        if header(state)? != self.header {
            return Err(BAD_STATE.into());
        }
        let mut offset = self.header.len() + 1;
        let mut result = Vec::with_capacity(self.slots);
        for line in state.component[offset..].split_inclusive(|b| *b == b'\n') {
            if result.len() == self.slots || line.len() > 64 {
                return Err(BAD_STATE.into());
            }
            result.push(offset..offset + line.len() - 1);
            offset += line.len();
        }
        if result.len() != self.slots {
            return Err(BAD_STATE.into());
        }
        Ok(result)
    }
}

struct Offline {
    grant: Rc<Grant>,
    state: Snapshot,
}

impl Session {
    pub(crate) fn bind_adapter_runtime(
        &mut self,
        root: PathBuf,
        path: &Path,
        pin: &str,
        approved_editor: Option<&str>,
    ) -> Result<(), String> {
        let plan = plan::Plan::load(&root, path, pin)?;
        let id = plan.binding.instance_id.clone();
        if self.plugins.active.contains_key(&id) {
            return Err("Plugin instance already bound.".into());
        }
        let target = Target {
            instance: &id,
            plugin: PLUGIN,
            version: 1,
        };
        let revision = self.doc.revision;
        let state = self.plugin_snapshot(revision, target).map_err(|(_, e)| e)?;
        let grant = Rc::new(Grant::new(root, plan, &state, approved_editor)?);
        if !grant.current() {
            return Err(REVOKED.into());
        }
        self.attach_plugin(revision, target, &Offline { grant, state })
            .map_err(|(_, e)| e)
    }
}

impl Adapter for Offline {
    fn parameters(&self) -> Option<&dyn Access> {
        Some(self)
    }

    fn stage(&self, state: &Snapshot) -> Result<Box<dyn Adapter>, String> {
        self.grant.ranges(state)?;
        for control in self.grant.controls.values() {
            // Staging a standard field or recalling opaque history is not
            // a request to access a window. Edited fields are verified by
            // Proposal::verify on the detached instance.
            if matches!(control.storage, Storage::Window) {
                continue;
            }
            if !control.field.accepts(&self.read(state, &control.field)?) {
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

impl Access for Offline {
    fn binding(&self) -> Result<Binding, String> {
        let m = &self.grant.identity;
        let checked = self.grant.check();
        let current = checked.is_ok();
        let mut fields = Vec::new();
        for control in self.grant.controls.values() {
            let mut field = control.field.clone();
            if !current {
                if field.provider != Provider::Vst3 {
                    continue;
                }
                field.writable = false;
                field.undoable = false;
            }
            fields.push(field);
        }
        Ok(Binding {
            module: None,
            editor_generation: checked.ok().flatten(),
            class_id: m.class_id.clone(),
            plugin_version: m.plugin_version.clone(),
            plugin_id: PLUGIN.into(),
            state_version: 1,
            registration: current.then(|| Registration {
                id: m.adapter_id.clone(),
                version: m.adapter_version.clone(),
                sha256: m.sha256.clone(),
            }),
            fallback: checked.err(),
            fields,
        })
    }

    fn macro_cc_table(&self, field: &Definition) -> Option<&[u8]> {
        self.grant.controls.get(&field.key)?.cc.as_deref()
    }

    fn write_source(&self, field: &Definition) -> Value {
        let write = self.grant.controls[&field.key].write.as_ref().unwrap();
        json!({"provider":write.provider,"source":write.source,"id":write.key})
    }

    fn read(&self, state: &Snapshot, field: &Definition) -> Result<ParameterValue, String> {
        let control = self.grant.controls.get(&field.key).ok_or(BAD_PLAN)?;
        let value: ParameterValue = match control.storage {
            Storage::Window => {
                self.grant.check()?;
                self.grant
                    .editor
                    .as_ref()
                    .ok_or(REVOKED)?
                    .read(&self.grant, field, state)?
            }
            Storage::Preset(n) => ParameterValue::Integer(n.into()),
            Storage::Slot(slot) => {
                let range = self.grant.ranges(state)?[slot].clone();
                serde_json::from_slice(&state.component[range]).map_err(|_| BAD_STATE)?
            }
        };
        if let Some(table) = &control.cc {
            let ParameterValue::Integer(n) = value else {
                return Err(BAD_STATE.into());
            };
            let index = table
                .iter()
                .position(|&v| i64::from(v) == n)
                .ok_or(BAD_STATE)?;
            return Ok(ParameterValue::Integer(index as i64));
        }
        Ok(value)
    }

    fn write(
        &self,
        state: &mut Snapshot,
        field: &Definition,
        value: &ParameterValue,
    ) -> Result<(), String> {
        let control = self.grant.controls.get(&field.key).ok_or(BAD_PLAN)?;
        let write = control.write.as_ref().ok_or(BAD_PLAN)?;
        if !field.writable || !write.accepts(value) || self.grant.check().is_err() {
            return Err(REVOKED.into());
        }
        let slot = match control.storage {
            Storage::Window => {
                return self.grant.editor.as_ref().ok_or(REVOKED)?.write(
                    &self.grant,
                    field,
                    state,
                    value,
                );
            }
            Storage::Preset(_) => return Err(BAD_PLAN.into()),
            Storage::Slot(slot) => slot,
        };
        let range = self.grant.ranges(state)?[slot].clone();
        let encoded = match (&control.cc, value) {
            (Some(table), ParameterValue::Integer(i)) => serde_json::to_vec(&table[*i as usize]),
            _ => serde_json::to_vec(value),
        }
        .map_err(|_| BAD_STATE)?;
        state.component.splice(range, encoded);
        Ok(())
    }
}

#[cfg(test)]
#[path = "runtime/parameter_macros.rs"]
mod parameter_macros;

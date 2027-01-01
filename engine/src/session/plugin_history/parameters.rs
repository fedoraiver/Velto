//! Control-thread access to fields exposed by a bound adapter. Only the
//! adapter interprets the streams. History still owns staging and publication.
use super::{Adapter, Change, Outcome, Session, Snapshot, Target, invalid};
use crate::{
    api::Command,
    model::parameters::{Definition, Kind, ParameterValue, Provider},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, btree_map::Entry};

#[path = "parameters/changes.rs"]
mod changes;
#[path = "parameters/fixture.rs"]
mod fixture;
#[path = "parameters/hosted.rs"]
mod hosted;
pub(super) use hosted::HostGrant;
#[path = "../parameter_macros.rs"]
pub(in crate::session) mod parameter_macros;
#[path = "parameters/registry.rs"]
mod registry;
#[path = "parameters/runtime.rs"]
mod runtime;
#[cfg(test)]
#[path = "parameters/tests.rs"]
mod tests;

pub(in crate::session) const MAX_EDITS: usize = 128;

#[derive(PartialEq, serde::Serialize)]
pub(crate) struct Module {
    pub id: String,
    pub fingerprint: String,
}

#[derive(PartialEq, serde::Serialize)]
pub(crate) struct Registration {
    pub id: String,
    pub version: String,
    pub sha256: String,
}

#[derive(PartialEq)]
pub(crate) struct Binding {
    pub module: Option<Module>,
    pub class_id: String,
    pub plugin_version: String,
    pub plugin_id: String,
    pub state_version: u32,
    pub registration: Option<Registration>,
    pub editor_generation: Option<u64>,
    pub fallback: Option<&'static str>,
    pub fields: Vec<Definition>,
}

/// Recheck grants and expose only implemented sources on each call. A binding
/// describes a single instance. It cannot be constructed by a wire request.
pub(crate) trait Access {
    fn binding(&self) -> Result<Binding, String>;
    /// Mapping data is part of a persistent macro binding, not a public endpoint.
    fn macro_cc_table(&self, _field: &Definition) -> Option<&[u8]> {
        None
    }
    fn write_source(&self, field: &Definition) -> Value {
        json!({"provider":field.provider,"source":field.source})
    }
    fn read(&self, state: &Snapshot, field: &Definition) -> Result<ParameterValue, String>;
    fn write(
        &self,
        state: &mut Snapshot,
        field: &Definition,
        value: &ParameterValue,
    ) -> Result<(), String>;
}

fn denied() -> (&'static str, String) {
    (
        "denied",
        "Plugin parameter access is unavailable or not permitted.".into(),
    )
}

fn split(address: &str) -> Outcome<(&str, &str)> {
    address
        .strip_prefix("plugin:")
        .and_then(|s| s.split_once(':'))
        .filter(|(id, key)| !id.is_empty() && !key.is_empty() && !key.contains(':'))
        .ok_or_else(|| invalid("Expected plugin:<instance_id>:<key>."))
}

impl Binding {
    fn target<'a>(&'a self, instance: &'a str) -> Target<'a> {
        Target {
            instance,
            plugin: &self.plugin_id,
            version: self.state_version,
        }
    }

    // Prefer the native source per field. Never choose a different source
    // because a write, readback or capability check failed.
    fn resolve(&mut self) -> Outcome<()> {
        let mut chosen = BTreeMap::new();
        for mut field in self.fields.drain(..) {
            let rank = match field.provider {
                Provider::Vst3 if field.source.as_u64().is_some_and(|n| n <= u32::MAX as u64) => 0,
                Provider::VendorApi => 1,
                Provider::MidiCc if field.source.as_u64().is_some_and(|n| n <= 127) => 2,
                Provider::Macro => 2,
                Provider::PluginState => 3,
                // A pinned, imported value only. No path or file operation.
                Provider::PresetFile if !field.writable => 4,
                Provider::Window if self.editor_generation.is_some() => 5,
                _ => continue,
            };
            if rank != 0 && (self.registration.is_none() || self.fallback.is_some()) {
                continue;
            }
            // Offline edits must be readable and reversible. No callback,
            // MIDI transmission or plugin automation is installed here.
            field.writable &= field.readable && field.undoable && self.fallback.is_none();
            field.undoable &= field.writable;
            field.realtime = false;
            if !field.readable {
                continue;
            }
            if field.kind == Kind::Integer {
                field.step.get_or_insert(1.);
            }
            if let Some(step) = field.step
                && (!step.is_finite()
                    || step <= 0.
                    || !matches!(field.kind, Kind::Scalar | Kind::Integer)
                    || field.kind == Kind::Integer && step.fract() != 0.)
            {
                return Err(invalid("Invalid plugin parameter step."));
            }
            let name = field.key.clone();
            match chosen.get(&name) {
                Some((old, _)) if *old < rank => continue,
                Some((old, _)) if *old == rank => {
                    return Err(invalid("Ambiguous parameter source."));
                }
                _ => {
                    chosen.insert(name, (rank, field));
                }
            }
        }
        self.fields = chosen.into_values().map(|(_, field)| field).collect();
        Ok(())
    }

    fn field(&self, key: &str) -> Outcome<&Definition> {
        self.fields.iter().find(|f| f.key == key).ok_or_else(|| {
            if self.fallback.is_some() {
                denied()
            } else {
                invalid("Unknown plugin parameter.")
            }
        })
    }

    fn describe(
        &self,
        access: Option<&dyn Access>,
        instance: &str,
        field: &Definition,
        value: ParameterValue,
    ) -> Value {
        let mut row = field.describe(
            format!("plugin:{instance}:{}", field.key),
            Some(json!(value)),
        );
        let reg = self.registration.as_ref();
        // A controller's advertised automation flag is not an engine grant.
        row["declared_automatable"] = json!(field.automatable);
        row["automatable"] = json!(false);
        row["step"] = json!(field.step);
        row["instance_id"] = json!(instance);
        row["plugin_id"] = json!(self.plugin_id);
        row["state_version"] = json!(self.state_version);
        row["format"] = json!("vst3");
        row["module_id"] = json!(self.module.as_ref().map(|m| &m.id));
        row["fingerprint"] = json!(self.module.as_ref().map(|m| &m.fingerprint));
        row["class_id"] = json!(self.class_id);
        row["plugin_version"] = json!(self.plugin_version);
        row["param_id"] = json!((field.provider == Provider::Vst3).then_some(&field.source));
        row["adapter_id"] = json!(reg.map(|r| &r.id));
        row["adapter_version"] = json!(reg.map(|r| &r.version));
        row["sha256"] = json!(reg.map(|r| &r.sha256));
        row["fallback"] = json!(self.fallback);
        if field.provider == Provider::Window {
            row["editor_generation"] = json!(self.editor_generation);
        }
        row["edit"] = self.edit_descriptor(instance, field);
        row["macro_binding_id"] = self.macro_binding_id(instance, field, access);
        if field.writable {
            row["write_source"] = access.map_or_else(
                || json!({"provider":field.provider,"source":field.source}),
                |a| a.write_source(field),
            );
        }
        row
    }
}

fn read(access: &dyn Access, state: &Snapshot, field: &Definition) -> Outcome<ParameterValue> {
    if !field.readable {
        return Err(denied());
    }
    let value = access.read(state, field).map_err(invalid)?;
    if !field.accepts(&value) {
        return Err(invalid("Invalid parameter readback."));
    }
    Ok(value)
}

pub(in crate::session) struct Proposal {
    binding: Binding,
    values: BTreeMap<String, ParameterValue>,
    host: Option<crate::plugins::host::MappingTarget>,
}

impl Proposal {
    fn verify(&self, access: &dyn Access, state: &Snapshot) -> Outcome<()> {
        for (key, value) in &self.values {
            if !read(access, state, self.binding.field(key)?)?.equivalent(value) {
                return Err(invalid("Plugin parameter readback mismatch."));
            }
        }
        Ok(())
    }
}

impl Session {
    pub(super) fn parameter_binding(&self, instance: &str) -> Outcome<(&dyn Access, Binding)> {
        if !self.plugins.index.contains_key(instance) {
            return Err(invalid("Unknown plugin instance."));
        }
        let access = self
            .plugins
            .active
            .get(instance)
            .and_then(|a| a.parameters())
            .ok_or_else(denied)?;
        Ok((access, self.resolve_binding(instance, access)?))
    }

    fn resolve_binding(&self, instance: &str, access: &dyn Access) -> Outcome<Binding> {
        let mut binding = access.binding().map_err(|e| ("denied", e))?;
        self.check_device_binding(instance, &binding)?;
        if let Some(module) = &binding.module
            && !self
                .discovery
                .matches_processor(&module.id, &module.fingerprint, &binding.class_id)
        {
            return Err(denied());
        }
        binding.resolve()?;
        Ok(binding)
    }

    pub(super) fn recheck_binding(
        &self,
        id: &str,
        staged: &dyn Adapter,
        binding: &Binding,
    ) -> Outcome<()> {
        let access = staged.parameters().ok_or_else(denied)?;
        if self.resolve_binding(id, access)? != *binding
            || self.parameter_binding(id)?.1 != *binding
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn verify_parameter_restore(
        &self,
        id: &str,
        staged: &dyn Adapter,
        state: &Snapshot,
        proposal: &Proposal,
    ) -> Outcome<()> {
        self.recheck_binding(id, staged, &proposal.binding)?;
        proposal.verify(staged.parameters().ok_or_else(denied)?, state)?;
        if staged.capture().map_err(invalid)? != *state {
            return Err(invalid("Plugin state changed during parameter readback."));
        }
        self.recheck_binding(id, staged, &proposal.binding)
    }

    // Resource publication can take time. Recheck on every project rename
    // attempt, including retries while a Windows file handle is busy.
    pub(in crate::session) fn recheck_plugin_write(
        &mut self,
        change: &Change,
        prepared: &super::Instances,
        next: &super::Index,
    ) -> Outcome<()> {
        if let Change::Plugin {
            instance,
            proposal: Some(proposal),
            ..
        } = change
        {
            if let Some(target) = &proposal.host {
                return self.verify_host_write(target, next, proposal);
            }
            let staged = prepared.get(instance).ok_or_else(denied)?;
            self.recheck_binding(instance, staged.as_ref(), &proposal.binding)?;
        }
        Ok(())
    }

    pub(in crate::session) fn plugin_parameters(
        &mut self,
        instance: Option<&str>,
        allow_window: bool,
    ) -> Outcome<Vec<Value>> {
        let mut rows = self.hosts.parameters(instance);
        let ids: Vec<_> = self
            .plugins
            .hosted
            .keys()
            .filter(|id| instance.is_none_or(|i| i == *id))
            .cloned()
            .collect();
        for id in ids {
            match self.mapped_rows(&id, None, allow_window) {
                Ok(mapped) => rows.extend(mapped),
                Err(_) => {
                    for row in rows
                        .iter_mut()
                        .filter(|r| r["instance_id"] == id && r["format"] == "vst3")
                    {
                        row["fallback"] = json!("adapter_unavailable");
                    }
                }
            }
        }
        let mut append = |id: &str| -> Outcome<()> {
            let (access, binding) = self.parameter_binding(id)?;
            let state = self.plugin_snapshot(self.doc.revision, binding.target(id))?;
            for field in &binding.fields {
                if field.provider == Provider::Window && !allow_window {
                    continue;
                }
                rows.push(binding.describe(Some(access), id, field, read(access, &state, field)?));
            }
            Ok(())
        };
        if let Some(id) = instance {
            if !self.hosts.running(id)
                || self
                    .plugins
                    .active
                    .get(id)
                    .is_some_and(|adapter| adapter.parameters().is_some())
            {
                append(id)?;
            }
        } else {
            for (id, adapter) in &self.plugins.active {
                if adapter.parameters().is_some() {
                    append(id)?;
                }
            }
        }
        Ok(rows)
    }

    pub(in crate::session) fn check_script_parameter(&self, address: &str) -> Outcome<()> {
        let (id, key) = split(address)?;
        // The host-start value is public parameter metadata. It never reads
        // an editor control or authorizes a write through a mapped adapter.
        if !self.plugins.active.contains_key(id) && self.hosts.has_native_parameter(address) {
            return Ok(());
        }
        if self.plugins.hosted.contains_key(id) {
            if self
                .host_binding(id, &self.plugins.index)?
                .1
                .field(key)?
                .provider
                == Provider::Window
            {
                return Err(denied());
            }
            return Ok(());
        }
        let (_, binding) = self.parameter_binding(id)?;
        if binding.field(key)?.provider == Provider::Window {
            return Err(denied());
        }
        Ok(())
    }

    pub(in crate::session) fn get_plugin_parameter(&mut self, address: &str) -> Outcome<Value> {
        let (id, key) = split(address)?;
        if self.plugins.hosted.contains_key(id) {
            let row = self
                .mapped_rows(id, Some(key), true)?
                .pop()
                .ok_or_else(denied)?;
            return Ok(
                json!({"revision":self.doc.revision,"value":row["value"],"beat":null,"parameter":row}),
            );
        }
        let (access, binding) = self.parameter_binding(id)?;
        let field = binding.field(key)?;
        let state = self.plugin_snapshot(self.doc.revision, binding.target(id))?;
        let value = read(access, &state, field)?;
        let row = binding.describe(Some(access), id, field, value);
        Ok(json!({"revision":self.doc.revision,"value":row["value"],"beat":null,"parameter":row}))
    }

    pub(in crate::session) fn plugin_transaction(
        &mut self,
        revision: u64,
        edits: impl IntoIterator<Item = Command>,
        preview: bool,
    ) -> Outcome<Value> {
        self.check_plugin_revision(revision)?;
        let mut updates = Vec::new();
        let mut instance = String::new();
        for edit in edits {
            let (address, update) = changes::Update::decode(edit)?;
            let (id, key) = split(&address)?;
            if instance.is_empty() {
                instance = id.into();
            }
            if instance != id || updates.len() >= MAX_EDITS {
                return Err(invalid(
                    "Use up to 128 parameter edits for one plugin instance.",
                ));
            }
            updates.push((key.to_owned(), update));
        }
        let count = updates.len();
        let (proposal, state) = if self.plugins.hosted.contains_key(&instance) {
            self.stage_host_parameters(&instance, updates)?
        } else {
            self.stage_offline_parameters(&instance, updates, revision)?
        };
        let edit = state
            .as_ref()
            .map(|s| self.plugin_edit(proposal.binding.target(&instance), s))
            .transpose()?
            .flatten();
        let changed = edit.is_some();
        if preview {
            let source = edit.as_ref().unwrap_or(&self.doc.source);
            let project =
                crate::format::parse_with_id(source, &self.temporary_id).map_err(invalid)?;
            if changed
                && let Some(state) = &state
                && proposal.host.is_none()
            {
                let active = &self.plugins.active[&instance];
                let staged = super::restore(active.as_ref(), state)?;
                self.verify_parameter_restore(&instance, staged.as_ref(), state, &proposal)?;
                self.checked_snapshot(&instance, &self.plugins.index[&instance])?;
            }
            self.verify_source()?;
            return Ok(json!({"revision":revision,"preview":true,"changed":changed,
                "count":count,"source":source,"project":project,"status":self.state}));
        }
        if let (Some(source), Some(state)) = (edit, state) {
            // command_events publishes the edit under its original cause.
            self.save(
                source,
                Change::Plugin {
                    instance,
                    state,
                    proposal: Some(Box::new(proposal)),
                },
            )?;
        } else {
            self.verify_source()?;
        }
        self.state.can_undo = !self.undo.is_empty();
        self.state.can_redo = !self.redo.is_empty();
        Ok(
            json!({"revision":self.doc.revision,"preview":false,"changed":changed,
            "count":count,"status":self.state}),
        )
    }

    fn stage_offline_parameters(
        &self,
        instance: &str,
        updates: Vec<(String, changes::Update)>,
        revision: u64,
    ) -> Outcome<(Proposal, Option<Snapshot>)> {
        let (access, binding) = self.parameter_binding(instance)?;
        let mut state = self.plugin_snapshot(revision, binding.target(instance))?;
        let mut values = BTreeMap::new();
        let mut originals = Vec::new();
        for (key, update) in updates {
            let field = binding.field(&key)?;
            if !field.writable || !field.undoable {
                return Err(denied());
            }
            let current = match values.entry(key) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let original = read(access, &state, field)?;
                    originals.push((field, original.clone()));
                    entry.insert(original)
                }
            };
            *current = update.apply(instance, &binding, field, current)?;
        }
        // Collapse repeated moves before encoding. A gesture that returns to
        // its origin preserves even the original numeric spelling and redo.
        for (field, original) in originals {
            let value = &values[&field.key];
            if !original.equivalent(value) {
                access.write(&mut state, field, value).map_err(invalid)?;
            }
        }
        if self.parameter_binding(instance)?.1 != binding {
            return Err(denied());
        }
        let proposal = Proposal {
            binding,
            values,
            host: None,
        };
        proposal.verify(access, &state)?;
        Ok((proposal, Some(state)))
    }
}

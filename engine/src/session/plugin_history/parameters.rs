//! Control-thread access to fields exposed by a bound adapter. Only the
//! adapter interprets the streams. History still owns staging and publication.
use super::{Outcome, Session, Snapshot, Target, invalid};
use crate::{
    api::Command,
    model::parameters::{Definition, Kind, ParameterValue, Provider},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[path = "parameters/fixture.rs"]
mod fixture;
#[cfg(test)]
#[path = "parameters/tests.rs"]
mod tests;

pub(in crate::session) const MAX_EDITS: usize = 128;

#[derive(PartialEq)]
pub(crate) struct Module {
    pub id: String,
    pub fingerprint: String,
}

#[derive(PartialEq)]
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
    pub fallback: Option<&'static str>,
    pub fields: Vec<Definition>,
}

/// Recheck grants and expose only implemented sources on each call. A binding
/// describes a single instance. It cannot be constructed by a wire request.
pub(crate) trait Access {
    fn binding(&self) -> Result<Binding, String>;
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
                // No file, window or other execution provider is authorized.
                _ => continue,
            };
            if rank != 0 && self.registration.is_none() {
                continue;
            }
            // Offline edits must be readable and reversible. No callback,
            // MIDI transmission or plugin automation is installed here.
            field.writable &= field.readable && field.undoable;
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

    fn describe(&self, instance: &str, field: &Definition, value: ParameterValue) -> Value {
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
        Ok((access, binding))
    }

    pub(in crate::session) fn plugin_parameters(
        &self,
        instance: Option<&str>,
    ) -> Outcome<Vec<Value>> {
        let mut rows = self.hosts.parameters(instance);
        let hosted = !rows.is_empty();
        let mut append = |id: &str| -> Outcome<()> {
            let (access, binding) = self.parameter_binding(id)?;
            let state = self.plugin_snapshot(self.doc.revision, binding.target(id))?;
            for field in &binding.fields {
                rows.push(binding.describe(id, field, read(access, &state, field)?));
            }
            Ok(())
        };
        if let Some(id) = instance {
            if !hosted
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

    pub(in crate::session) fn get_plugin_parameter(&self, address: &str) -> Outcome<Value> {
        let (id, key) = split(address)?;
        let (access, binding) = self.parameter_binding(id)?;
        let field = binding.field(key)?;
        let state = self.plugin_snapshot(self.doc.revision, binding.target(id))?;
        let value = read(access, &state, field)?;
        let row = binding.describe(id, field, value);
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
            let Command::SetParameter {
                address,
                value,
                record_at: None,
                ..
            } = edit
            else {
                return Err(invalid(
                    "Use only plugin base values for a single instance.",
                ));
            };
            let (id, key) = split(&address)?;
            if instance.is_empty() {
                instance = id.into();
            }
            if instance != id || updates.len() >= MAX_EDITS {
                return Err(invalid(
                    "Use up to 128 parameter edits for one plugin instance.",
                ));
            }
            updates.push((key.to_owned(), value));
        }
        let (access, binding) = self.parameter_binding(&instance)?;
        let target = binding.target(&instance);
        let mut state = self.plugin_snapshot(revision, target)?;
        for (key, value) in &updates {
            let field = binding.field(key)?;
            if !field.writable || !field.undoable {
                return Err(denied());
            }
            if !field.accepts(value) {
                return Err(invalid(format!("Invalid type or constraint for {key}.")));
            }
            if !read(access, &state, field)?.equivalent(value) {
                access.write(&mut state, field, value).map_err(invalid)?;
                if !read(access, &state, field)?.equivalent(value) {
                    return Err(invalid("Plugin parameter readback mismatch."));
                }
            }
        }
        let edit = self.plugin_edit(target, state)?;
        if self.parameter_binding(&instance)?.1 != binding {
            return Err(denied());
        }
        let changed = edit.is_some();
        if preview {
            let source = edit.as_ref().map_or(&self.doc.source, |(s, _)| s);
            let project =
                crate::format::parse_with_id(source, &self.temporary_id).map_err(invalid)?;
            self.verify_source()?;
            return Ok(json!({"revision":revision,"preview":true,"changed":changed,
                "count":updates.len(),"source":source,"project":project,"status":self.state}));
        }
        if let Some((source, change)) = edit {
            // command_events publishes the edit under its original cause.
            self.save(source, change)?;
        } else {
            self.verify_source()?;
        }
        self.state.can_undo = !self.undo.is_empty();
        self.state.can_redo = !self.redo.is_empty();
        Ok(
            json!({"revision":self.doc.revision,"preview":false,"changed":changed,
            "count":updates.len(),"status":self.state}),
        )
    }
}

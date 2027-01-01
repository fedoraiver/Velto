//! Included by plugin_history::parameters so macro edits reuse the same
//! detached adapter staging, grant checks and verified history publication.
use super::{
    Access, Binding, Change, Command, Definition, Outcome, Session, Value, changes::Update, denied,
    invalid, json, registry, split,
};
use crate::{
    edit::parameter_macros as edit,
    format,
    model::{
        parameter_macros::{MacroChange, MacroTarget, ParameterMacro, bounds, project_definition},
        parameters::{Parameter, ParameterValue},
    },
    plugin_state::{Index, StateRef, resources::Store},
    session::{
        io_error,
        plugin_history::{Instances, restore},
    },
};
use std::collections::{BTreeMap, HashSet};

fn host_key(key: &str) -> Option<&str> {
    let (generation, name) = key.strip_prefix("host.")?.split_once('.')?;
    generation.parse::<u64>().ok()?;
    Some(name)
}

impl Binding {
    /// Like a structured edit ID, this pins the entire descriptor. Only the
    /// transient host generation is excluded from the persistent identity.
    pub(super) fn macro_binding_id(
        &self,
        instance: &str,
        field: &Definition,
        access: Option<&dyn Access>,
    ) -> Value {
        if bounds(field).is_none() || self.fallback.is_some() {
            return Value::Null;
        }
        let mut stable = field.clone();
        let route = if let Some(adapter) = access {
            let mut route = adapter.write_source(field);
            if let Some(table) = adapter.macro_cc_table(field) {
                route["cc_sha256"] = json!(registry::digest(table));
            }
            route
        } else {
            let Some(key) = host_key(&field.key) else {
                return Value::Null;
            };
            stable.key = key.to_owned();
            json!({"host":true})
        };
        let identity = json!([
            "parameter_macro",
            Definition::VERSION,
            instance,
            self.module,
            self.class_id,
            self.plugin_version,
            self.plugin_id,
            self.state_version,
            self.registration,
            stable,
            route
        ]);
        json!(registry::digest(identity.to_string().as_bytes()))
    }
}

type Updates = Vec<(String, Update)>;

/// Keep the exact generation for this operation, including unchanged targets
/// and binding-only edits. Those have no new snapshot to trigger verification.
#[derive(Default)]
pub(in crate::session) struct Batch {
    pins: BTreeMap<String, Vec<(String, String)>>,
    changes: BTreeMap<String, Change>,
}

impl Batch {
    fn check_pins(
        &self,
        instance: &str,
        binding: &Binding,
        access: Option<&dyn Access>,
    ) -> Outcome<()> {
        let pins = self.pins.get(instance).ok_or_else(denied)?;
        for (key, pin) in pins {
            let field = binding.field(key)?;
            if binding.macro_binding_id(instance, field, access) != pin.as_str() {
                return Err(denied());
            }
        }
        Ok(())
    }
}

impl Session {
    pub(in crate::session) fn get_parameter_macro(
        &self,
        address: &str,
        beat: Option<f64>,
    ) -> Outcome<Value> {
        if beat.is_some() {
            return Err(invalid("A parameter macro has no beat-addressed value."));
        }
        let control = ParameterMacro::resolve(self.project()?, address)
            .ok_or_else(|| invalid("Unknown parameter macro."))?;
        Ok(
            json!({"revision":self.doc.revision,"parameter":control.describe(),
            "beat":null,"value":control.value}),
        )
    }

    fn macro_fields<'a>(
        &'a self,
        instance: &str,
        states: &Index,
    ) -> Outcome<(Option<&'a dyn Access>, Binding)> {
        if self.plugins.hosted.contains_key(instance) {
            let (_, binding) = self.host_binding(instance, states)?;
            Ok((None, binding))
        } else {
            let (access, binding) = self.parameter_binding(instance)?;
            Ok((Some(access), binding))
        }
    }

    fn macro_updates(
        &self,
        instance: &str,
        targets: &[&MacroTarget],
        position: f64,
        new_address: Option<&str>,
        batch: &mut Batch,
    ) -> Outcome<Updates> {
        let (access, binding) = self.macro_fields(instance, &self.plugins.index)?;
        let mut endpoints = HashSet::new();
        let mut updates = Vec::new();
        for target in targets {
            let (_, key) = split(&target.address)?;
            // A new binding must match the requested generation exactly.
            // Reopening an existing one still requires an independently
            // authorized live binding and an identical persistent identity.
            let field = if access.is_none() && new_address != Some(target.address.as_str()) {
                let name = host_key(key).ok_or_else(denied)?;
                binding
                    .fields
                    .iter()
                    .find(|f| host_key(&f.key) == Some(name))
                    .ok_or_else(denied)?
            } else {
                binding.field(key)?
            };
            let pin = target.binding_id.as_deref().ok_or_else(denied)?;
            if binding.macro_binding_id(instance, field, access) != pin {
                return Err(denied());
            }
            let route = access.map_or_else(
                || json!({"provider":field.provider,"source":field.source}),
                |a| a.write_source(field),
            );
            if !endpoints.insert(json!([route["provider"], route["source"]]).to_string()) {
                return Err(invalid("Duplicate macro write destination."));
            }
            let value = target.map(field, position).map_err(invalid)?;
            updates.push((field.key.clone(), Update::Set(value)));
            batch
                .pins
                .entry(instance.to_owned())
                .or_default()
                .push((field.key.clone(), pin.to_owned()));
        }
        Ok(updates)
    }

    fn check_macro_pins(&self, batch: &Batch, states: &Index) -> Outcome<()> {
        for instance in batch.pins.keys() {
            let (access, binding) = self.macro_fields(instance, states)?;
            batch.check_pins(instance, &binding, access)?;
        }
        Ok(())
    }

    fn stage_macro_change(&self, change: &MacroChange, batch: &mut Batch) -> Outcome<String> {
        let source = edit::change(self.project()?, &self.doc.source, change).map_err(invalid)?;
        let project = format::parse_with_id(&source, &self.temporary_id).map_err(invalid)?;
        if let MacroChange::Bind { address, .. } | MacroChange::Remap { address, .. } = change
            && address.starts_with("plugin:")
        {
            let (instance, _) = split(address)?;
            let control = project
                .parameter_macros
                .iter()
                .find(|m| m.id == change.id())
                .ok_or_else(|| invalid("Unknown parameter macro."))?;
            let targets: Vec<_> = control
                .targets
                .iter()
                .filter(|t| split(&t.address).is_ok_and(|(id, _)| id == instance))
                .collect();
            let new_address =
                matches!(change, MacroChange::Bind { .. }).then_some(address.as_str());
            self.macro_updates(instance, &targets, control.value, new_address, batch)?;
        }
        Ok(source)
    }

    fn stage_macro_value(
        &mut self,
        revision: u64,
        address: &str,
        value: ParameterValue,
        batch: &mut Batch,
    ) -> Outcome<String> {
        let position = value
            .number()
            .filter(|n| (0.0..=1.0).contains(n))
            .ok_or_else(|| invalid("Use a numeric macro value between 0 and 1."))?;
        let project = self.project()?;
        let control = ParameterMacro::resolve(project, address)
            .ok_or_else(|| invalid("Unknown parameter macro."))?
            .clone();
        let mut project_edits = Vec::new();
        let mut mix_values = Vec::new();
        let mut plugins: BTreeMap<&str, Vec<&MacroTarget>> = BTreeMap::new();
        let mut switches = HashSet::new();
        for target in &control.targets {
            if target.address.starts_with("plugin:") {
                let (instance, _) = split(&target.address)?;
                plugins.entry(instance).or_default().push(target);
                continue;
            }
            let field = project_definition(project, &target.address)
                .ok_or_else(|| invalid("Unknown project parameter in macro."))?;
            let value = target.map(&field, position).map_err(invalid)?;
            if value == ParameterValue::Switch(true)
                && let Some((track, Parameter::Mute | Parameter::Solo)) =
                    Parameter::resolve(project, &target.address)
                && !switches.insert(&track.id)
            {
                return Err(invalid("A macro cannot enable both mute and solo."));
            }
            if Parameter::resolve(project, &target.address).is_some() {
                mix_values.push((&target.address, value.clone()));
            }
            project_edits
                .push(json!({"op":"set_parameter","address":target.address,"value":value}));
        }

        // Resolve the entire fan-out before asking even a detached instance
        // to stage a write. The project preview enforces the shared work budget.
        let mut updates = Vec::new();
        for (instance, targets) in plugins {
            let edits = self.macro_updates(instance, &targets, position, None, batch)?;
            updates.push((instance, edits));
        }
        let source = if project_edits.is_empty() {
            self.doc.source.clone()
        } else {
            let preview = self.transaction(revision, project_edits, true)?;
            let source = preview["source"]
                .as_str()
                .ok_or_else(|| invalid("Missing staged project source."))?;
            // Group moves and implicit switch clears may overwrite an earlier
            // target. Compare final base values at the track's native precision.
            if !mix_values.is_empty() && !self.project()?.track_groups.is_empty() {
                let staged = format::parse_with_id(source, &self.temporary_id).map_err(invalid)?;
                for (address, value) in mix_values {
                    let (track, parameter) = Parameter::resolve(&staged, address)
                        .ok_or_else(|| invalid("Missing staged track parameter."))?;
                    let expected = value
                        .number()
                        .map_or_else(|| json!(value), |n| json!(n as f32));
                    if parameter.value(track) != expected {
                        return Err(invalid("Linked tracks have conflicting macro targets."));
                    }
                }
            }
            source.to_owned()
        };
        let mut references = Index::new();
        let mut remaining = 256 * 1024 * 1024_usize;
        for (instance, edits) in updates {
            let (proposal, state) = if self.plugins.hosted.contains_key(instance) {
                self.stage_host_parameters(instance, edits)?
            } else {
                self.stage_offline_parameters(instance, edits, revision)?
            };
            let Some(state) = state else {
                continue;
            };
            let binding = &proposal.binding;
            let reference = StateRef::capture(&binding.plugin_id, binding.state_version, &state)
                .map_err(invalid)?;
            if self.plugins.index.get(instance) == Some(&reference) {
                continue;
            }
            remaining = remaining
                .checked_sub(state.component.len() + state.controller.as_ref().map_or(0, Vec::len))
                .ok_or_else(|| invalid("Macro plug-in snapshots exceed 256 MiB."))?;
            references.insert(instance.to_owned(), reference);
            batch.changes.insert(
                instance.to_owned(),
                Change::Plugin {
                    instance: instance.to_owned(),
                    state,
                    proposal: Some(Box::new(proposal)),
                },
            );
        }
        edit::apply(self.project()?, &source, &control, position, &references).map_err(invalid)
    }

    pub(in crate::session) fn parameter_macro_transaction(
        &mut self,
        revision: u64,
        command: Command,
        preview: bool,
    ) -> Outcome<Value> {
        self.check_plugin_revision(revision)?;
        let mut batch = Batch::default();
        let source = match command {
            Command::EditParameterMacro { change, .. } => {
                self.stage_macro_change(&change, &mut batch)?
            }
            Command::SetParameter {
                address,
                value,
                record_at: None,
                ..
            } => self.stage_macro_value(revision, &address, value, &mut batch)?,
            _ => return Err(invalid("Edit one macro base value without record_at.")),
        };
        self.check_macro_hosts(&batch)?;
        let changed = source != self.doc.source;
        if preview {
            let (project, states) =
                format::parse_document(&source, &self.temporary_id).map_err(invalid)?;
            self.verify_macro_instances(&batch, &states)?;
            self.check_macro_pins(&batch, &self.plugins.index)?;
            self.verify_source()?;
            return Ok(json!({"revision":revision,"preview":true,"changed":changed,
                "count":1,"source":source,"project":project,"status":self.state}));
        }
        let change = if batch.pins.is_empty() {
            Change::Edit
        } else {
            Change::ParameterMacros(batch)
        };
        self.save(source, change)?;
        self.state.can_undo = !self.undo.is_empty();
        self.state.can_redo = !self.redo.is_empty();
        Ok(
            json!({"revision":self.doc.revision,"preview":false,"changed":changed,
            "count":1,"status":self.state}),
        )
    }

    /// Validate every detached readback and undo image before publishing even
    /// the first immutable resource. Preview uses exactly the same checks.
    fn verify_macro_instances(&self, batch: &Batch, next: &Index) -> Outcome<Instances> {
        let mut prepared = Instances::new();
        let mut expected = self.plugins.index.clone();
        for (id, change) in &batch.changes {
            let Change::Plugin {
                state,
                proposal: Some(proposal),
                ..
            } = change
            else {
                return Err(invalid("Missing macro proposal."));
            };
            let binding = &proposal.binding;
            let reference = StateRef::capture(&binding.plugin_id, binding.state_version, state)
                .map_err(invalid)?;
            expected.insert(id.clone(), reference);
            if proposal.host.is_none() {
                let active = self.plugins.active.get(id).ok_or_else(denied)?;
                let staged = restore(active.as_ref(), state)?;
                self.verify_parameter_restore(id, staged.as_ref(), state, proposal)?;
                batch.check_pins(id, binding, staged.parameters())?;
                prepared.insert(id.clone(), staged);
            }
            if let Some(old) = self.plugins.index.get(id) {
                self.checked_snapshot(id, old)?;
            }
        }
        if &expected != next {
            return Err(invalid("Mismatched macro state references."));
        }
        Ok(prepared)
    }

    pub(in crate::session) fn prepare_parameter_macros(
        &self,
        batch: &Batch,
        next: &Index,
    ) -> Outcome<Instances> {
        let prepared = self.verify_macro_instances(batch, next)?;
        self.check_macro_pins(batch, &self.plugins.index)?;
        self.verify_source()?;
        let store = Store::beside(&self.path);
        for (id, change) in &batch.changes {
            if let Change::Plugin { state, .. } = change {
                next[id].save(&store, state).map_err(io_error)?;
            }
        }
        Ok(prepared)
    }

    pub(in crate::session) fn check_macro_hosts(&self, batch: &Batch) -> Outcome<()> {
        self.check_macro_pins(batch, &self.plugins.index)?;
        for change in batch.changes.values() {
            self.check_host_write(change)?;
        }
        Ok(())
    }

    pub(in crate::session) fn recheck_parameter_macros(
        &mut self,
        batch: &Batch,
        prepared: &Instances,
        next: &Index,
    ) -> Outcome<()> {
        for (id, change) in &batch.changes {
            self.recheck_plugin_write(change, prepared, next)?;
            if let Some(staged) = prepared.get(id) {
                let access = staged.parameters().ok_or_else(denied)?;
                let binding = self.resolve_binding(id, access)?;
                batch.check_pins(id, &binding, Some(access))?;
            }
        }
        self.check_macro_pins(batch, next)
    }
}

#[cfg(test)]
#[path = "parameter_macros/tests.rs"]
mod tests;

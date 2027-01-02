//! Control-thread bridge for trusted adapters. The only history entries remain
//! the source strings owned by Session. A staged instance cannot publish edits.
use super::{Change, Outcome, Session, edit, format, invalid, io_error};
use crate::plugin_state::{Index, Snapshot, StateRef, resources::Store};
use std::collections::BTreeMap;

#[path = "plugin_history/devices.rs"]
mod devices;
#[path = "plugin_history/parameters.rs"]
pub(crate) mod parameters;

#[derive(Clone, Copy)]
pub(crate) struct Target<'a> {
    pub instance: &'a str,
    pub plugin: &'a str,
    pub version: u32,
}

/// Restore into a detached instance. Keep notifications muted and leave the
/// original untouched until the session installs the verified replacement.
pub(crate) trait Adapter {
    fn stage(&self, state: &Snapshot) -> Result<Box<dyn Adapter>, String>;
    fn capture(&self) -> Result<Snapshot, String>;
    fn parameters(&self) -> Option<&dyn parameters::Access> {
        None
    }
}

type Instances = BTreeMap<String, Box<dyn Adapter>>;

#[derive(Default)]
pub(super) struct Plugins {
    pub(super) index: Index,
    active: Instances,
    hosted: BTreeMap<String, parameters::HostGrant>,
}

impl Plugins {
    pub(super) fn reset(&mut self, index: Index) {
        self.active.clear();
        self.hosted.clear();
        self.index = index;
    }

    pub(super) fn install(&mut self, index: Index, prepared: Instances) {
        self.active
            .retain(|id, _| index.get(id) == self.index.get(id));
        self.active.extend(prepared);
        self.index = index;
    }
}

fn restore(adapter: &dyn Adapter, state: &Snapshot) -> Outcome<Box<dyn Adapter>> {
    let staged = adapter.stage(state).map_err(invalid)?;
    if staged.capture().map_err(invalid)? != *state {
        return Err(invalid("Plugin state readback did not match the snapshot."));
    }
    Ok(staged)
}

impl Session {
    /// Runs before the project rename for edits and for native Undo/Redo.
    /// Dropping the prepared objects rolls back every fallible operation.
    pub(super) fn prepare_plugin_change(
        &self,
        next: &Index,
        change: &Change,
    ) -> Outcome<Instances> {
        if let Change::ParameterMacros(batch) = change {
            return self.prepare_parameter_macros(batch, next);
        }
        let mut prepared = Instances::new();
        if matches!(
            change,
            Change::Device | Change::DeleteTrackDevices(_) | Change::Undo | Change::Redo
        ) {
            for (id, reference) in &self.plugins.index {
                if !next.contains_key(id) {
                    self.checked_snapshot(id, reference)?;
                }
            }
        }
        let store = Store::beside(&self.path);
        for (id, new) in next {
            let old = self.plugins.index.get(id);
            if old == Some(new) {
                continue;
            }
            match change {
                Change::Edit if self.doc.error.is_some() => continue,
                Change::Edit | Change::DeleteTrackDevices(_) => {
                    return Err(invalid(
                        "Use a trusted adapter to add or change plugin state.",
                    ));
                }
                Change::Plugin {
                    instance,
                    state,
                    proposal,
                } if instance == id => {
                    if let Some(active) = self.plugins.active.get(id) {
                        let staged = restore(active.as_ref(), state)?;
                        if let Some(proposal) = proposal {
                            self.verify_parameter_restore(id, staged.as_ref(), state, proposal)?;
                        }
                        prepared.insert(id.clone(), staged);
                    }
                    // An edit or a slow adapter may have raced an external change
                    // to the preimage. It must still be usable for the next undo.
                    if let Some(old) = old {
                        self.checked_snapshot(id, old)?;
                    }
                    self.verify_source()?;
                    new.save(&store, state).map_err(io_error)?;
                }
                Change::ParameterMacros(_) | Change::Plugin { .. } => {
                    return Err(invalid("Unexpected plugin instance."));
                }
                Change::ReusePlugin {
                    instance,
                    reference,
                } => {
                    if old.is_some() || instance != id || new != reference {
                        return Err(invalid("Unexpected plugin state change."));
                    }
                    // Reuse verifies both streams but never binds an adapter.
                    new.load(&store).map_err(io_error)?;
                }
                Change::Device | Change::Undo | Change::Redo => {
                    // Restoring a removed declaration never grants permission to
                    // load a plugin. It remains an inert placeholder until bound.
                    let Some(old) = old else {
                        new.load(&store).map_err(io_error)?;
                        continue;
                    };
                    if old.plugin != new.plugin || old.version != new.version {
                        return Err(invalid("Incompatible plugin state version."));
                    }
                    self.checked_snapshot(id, old)?;
                    let state = new.load(&store).map_err(io_error)?;
                    if let Some(active) = self.plugins.active.get(id) {
                        // Whole-state recall must not bypass a revoked field
                        // provider or retarget a newly discovered module.
                        let binding = if active.parameters().is_some() {
                            Some(self.restore_binding(id, old, matches!(change, Change::Device))?)
                        } else {
                            None
                        };
                        let staged = restore(active.as_ref(), &state)?;
                        if let Some(expected) = binding {
                            self.recheck_binding(id, staged.as_ref(), &expected)?;
                        }
                        prepared.insert(id.clone(), staged);
                    }
                }
            }
        }
        Ok(prepared)
    }

    fn restore_binding(
        &self,
        id: &str,
        reference: &StateRef,
        preset: bool,
    ) -> Outcome<parameters::Binding> {
        let (_, binding) = self.parameter_binding(id)?;
        // History may restore opaque bytes while an offline binding remains
        // read-only. A new preset selection still requires an active grant.
        if (preset && binding.fallback.is_some())
            || binding.plugin_id != reference.plugin
            || binding.state_version != reference.version
        {
            return Err(("denied", "Plugin state restore is not authorized.".into()));
        }
        Ok(binding)
    }

    pub(super) fn checked_snapshot(&self, id: &str, reference: &StateRef) -> Outcome<Snapshot> {
        let state = reference
            .load(&Store::beside(&self.path))
            .map_err(io_error)?;
        if let Some(active) = self.plugins.active.get(id)
            && active.capture().map_err(invalid)? != state
        {
            return Err((
                "conflict",
                "Plugin state changed outside this revision.".into(),
            ));
        }
        Ok(state)
    }
}

// Native entry points for the host. No filesystem path or raw state operation
// is accepted from the command protocol.
#[cfg_attr(not(test), allow(dead_code))]
impl Session {
    pub(super) fn check_plugin_revision(&self, revision: u64) -> Outcome<()> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        self.verify_source()
    }

    pub(super) fn commit_host_gesture(
        &mut self,
        instance: &str,
        reference: &StateRef,
        state: Snapshot,
    ) -> Outcome<()> {
        self.check_plugin_revision(self.doc.revision)?;
        if let Some(old) = self.plugins.index.get(instance) {
            if old.version != reference.version || old.plugin != reference.plugin {
                return Err(invalid("Incompatible plugin state version."));
            }
            if self
                .plugins
                .active
                .get(instance)
                .is_some_and(|a| a.parameters().is_some())
            {
                self.restore_binding(instance, old, true)?;
            }
        }
        self.write_plugin_state(
            Target {
                instance,
                plugin: &reference.plugin,
                version: reference.version,
            },
            state,
        )
    }

    pub(crate) fn plugin_snapshot(&self, revision: u64, target: Target<'_>) -> Outcome<Snapshot> {
        self.check_plugin_revision(revision)?;
        let reference = self
            .plugins
            .index
            .get(target.instance)
            .ok_or_else(|| invalid("Unknown plugin instance."))?;
        if reference.plugin != target.plugin || reference.version != target.version {
            return Err(invalid("Plugin identity or state version does not match."));
        }
        self.checked_snapshot(target.instance, reference)
    }

    pub(crate) fn attach_plugin(
        &mut self,
        revision: u64,
        target: Target<'_>,
        adapter: &dyn Adapter,
    ) -> Outcome<()> {
        let state = self.plugin_snapshot(revision, target)?;
        if let Some(access) = adapter.parameters() {
            let binding = access.binding().map_err(|e| ("denied", e))?;
            self.check_device_binding(target.instance, &binding)?;
        }
        let staged = restore(adapter, &state)?;
        self.verify_source()?;
        self.plugins.active.insert(target.instance.into(), staged);
        Ok(())
    }

    pub(crate) fn insert_plugin_state(
        &mut self,
        revision: u64,
        target: Target<'_>,
        state: Snapshot,
    ) -> Outcome<()> {
        self.check_plugin_revision(revision)?;
        if !format::identifier(target.instance)
            || !format::identifier(target.plugin)
            || target.version == 0
            || self.plugins.index.contains_key(target.instance)
        {
            return Err(invalid("Invalid or duplicate plugin instance."));
        }
        self.write_plugin_state(target, state)
    }

    /// One closure may change several fields, including both state streams.
    /// It receives owned scratch bytes and cannot reenter the session.
    pub(crate) fn edit_plugin_state(
        &mut self,
        revision: u64,
        target: Target<'_>,
        edit: impl FnOnce(&mut Snapshot) -> Result<(), String>,
    ) -> Outcome<()> {
        let mut state = self.plugin_snapshot(revision, target)?;
        if !self.plugins.active.contains_key(target.instance) {
            return Err((
                "denied",
                "Cannot edit an unbound plugin placeholder.".into(),
            ));
        }
        edit(&mut state).map_err(invalid)?;
        self.write_plugin_state(target, state)
    }

    // An unchanged capture skips prepare_plugin_change. Its saved streams
    // still have to be readable before we report success or close the editor.
    pub(super) fn verify_unchanged_plugin_state(&self, instance: &str) -> Outcome<()> {
        if let Some(saved) = self.plugins.index.get(instance) {
            self.checked_snapshot(instance, saved)?;
        }
        self.verify_source()
    }

    fn write_plugin_state(&mut self, target: Target<'_>, state: Snapshot) -> Outcome<()> {
        let Some(source) = self.plugin_edit(target, &state)? else {
            return self.verify_unchanged_plugin_state(target.instance);
        };
        self.save_plugin_change(
            source,
            Change::Plugin {
                instance: target.instance.into(),
                state,
                proposal: None,
            },
        )?;
        self.state.can_undo = !self.undo.is_empty();
        self.state.can_redo = !self.redo.is_empty();
        Ok(())
    }

    fn plugin_edit(&self, target: Target<'_>, state: &Snapshot) -> Outcome<Option<String>> {
        let id = target.instance;
        let reference = StateRef::capture(target.plugin, target.version, state).map_err(invalid)?;
        let old = self.plugins.index.get(id);
        if old == Some(&reference) {
            return Ok(None);
        }
        let row = reference.declaration(id);
        let mut source = String::with_capacity(self.doc.source.len() + row.len() + 2);
        for line in self.doc.source.split_inclusive('\n') {
            let mut words = line.split("//").next().unwrap().split_whitespace();
            match words.next() {
                Some("plugin_state") if words.next() == Some(id) => {
                    source.push_str(&edit::replace_body(line, &row));
                }
                Some("finish") if old.is_none() => {
                    source.push_str(&row);
                    source.push_str(if self.doc.source.contains("\r\n") {
                        "\r\n"
                    } else {
                        "\n"
                    });
                    source.push_str(line);
                }
                _ => source.push_str(line),
            }
        }
        Ok(Some(source))
    }
}

#[cfg(test)]
#[path = "plugin_history/tests.rs"]
mod tests;

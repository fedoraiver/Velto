//! Offline device control. A project may select a class and pin bytes, never
//! a module path, executable adapter, native load permission or editor grant.
use super::{Change, Index, Outcome, Session, edit, format, invalid, parameters::Binding};
use crate::{
    api::PluginDeviceEdit,
    model::{Project, plugins::PluginDevice},
    resource_pool::Content,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

fn locations(project: &Project) -> BTreeMap<&str, (&str, &str, &PluginDevice)> {
    project
        .plugin_devices()
        .map(|(t, _, slot, device)| {
            (
                device.instance_id.as_str(),
                (t.id.as_str(), slot.id.as_str(), device),
            )
        })
        .collect()
}

fn matches(device: &PluginDevice, binding: &Binding) -> bool {
    device.format == crate::model::plugins::PluginFormat::Vst3
        && device.class_id.eq_ignore_ascii_case(&binding.class_id)
        && device.fingerprint.as_deref() == binding.module.as_ref().map(|m| m.fingerprint.as_str())
}

impl Session {
    pub(super) fn check_device_binding(&self, id: &str, binding: &Binding) -> Outcome<()> {
        let placed = self
            .project()?
            .plugin_devices()
            .find(|(_, _, _, d)| d.instance_id == id);
        if placed.is_some_and(|(_, _, _, device)| !matches(device, binding))
            || (binding.editor_generation.is_some() && placed.is_none())
        {
            return Err((
                "denied",
                "The bound processor does not match this device.".into(),
            ));
        }
        Ok(())
    }

    pub(in crate::session) fn check_device_change(
        &self,
        project: &Project,
        states: &Index,
        change: &Change,
    ) -> Outcome<()> {
        if self.doc.error.is_some() {
            return Ok(());
        }
        let before = locations(self.project()?);
        let after = locations(project);
        if matches!(change, Change::Edit)
            && (before != after
                || before
                    .keys()
                    .any(|id| self.plugins.index.get(*id) != states.get(*id)))
        {
            return Err(invalid(
                "Use edit_plugin_device to change a plugin device or its state.",
            ));
        }
        for (id, (_, _, device)) in after {
            if before.get(id).is_some_and(|(_, _, old)| {
                old.format == device.format
                    && old.class_id == device.class_id
                    && old.fingerprint == device.fingerprint
            }) {
                continue;
            }
            if let Some(active) = self.plugins.active.get(id)
                && let Some(access) = active.parameters()
            {
                let binding = access.binding().map_err(|e| ("denied", e))?;
                if !matches(device, &binding) {
                    return Err((
                        "denied",
                        "Cannot move an adapter to another processor.".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    pub(in crate::session) fn device_rows(&self, project: &Project) -> Vec<Value> {
        project.plugin_devices().map(|(track, position, slot, device)| {
            let id = &device.instance_id;
            let state = self.plugins.index.get(id);
            let (resource, version) = state.map(|s| Content::PluginState { state: s.clone() }.preset()).unzip();
            json!({"instance_id":id, "track":track.id, "slot":slot.id, "position":position,
                "format":device.format,"class_id":device.class_id,"fingerprint":device.fingerprint,
                "bypassed":device.bypassed,"plugin_id":state.map(|s|s.plugin.clone()).unwrap_or_else(||device.plugin_id()),
                "state_version":state.map(|s|s.version),"preset":resource,"preset_version":version,
                "status":self.discovery.processor_status(device.format,&device.class_id,device.fingerprint.as_deref()),
                "bound":self.plugins.active.contains_key(id), "load_authorized":self.hosts.running(id), "gui_authorized":false})
        }).collect()
    }

    pub(in crate::session) fn list_plugin_devices(&self) -> Outcome<Value> {
        let project = self.project()?;
        let mut devices = self.device_rows(project);
        let editors = self.editor_status();
        for row in &mut devices {
            if let Some(id) = row["instance_id"].as_str()
                && let Some(view) = editors.get(id)
            {
                row["load_authorized"] = true.into();
                row["gui_authorized"] = view["editor_open"].clone();
            }
        }
        let placed: HashSet<_> = project
            .plugin_devices()
            .map(|(_, _, _, d)| &d.instance_id)
            .collect();
        let unplaced: Vec<_> = self.plugins.index.iter().filter(|(id,_)| !placed.contains(id))
            .map(|(id,state)| {
                let binding = self.plugins.active.get(id).and_then(|a| a.parameters()).and_then(|a|a.binding().ok());
                let (resource, version) = Content::PluginState { state: state.clone() }.preset();
                json!({"instance_id":id,"format":if state.plugin.starts_with("clap_") {"clap"} else {"vst3"},"plugin_id":state.plugin,"state_version":state.version,"bound":binding.is_some(),
                    "preset":resource,"preset_version":version,
                    "class_id":binding.as_ref().map(|b|b.class_id.as_str()).or_else(||state.plugin.strip_prefix("vst3_")),
                    "fingerprint":binding.as_ref().and_then(|b|b.module.as_ref()).map(|m| &m.fingerprint)})
            }).collect();
        let presets: Vec<_> = self.resource_pool()?.plugin_presets().collect();
        Ok(
            json!({"revision":self.doc.revision,"project_id":project.id,"devices":devices,
            "parts":project.instrument_parts,"unplaced":unplaced,"presets":presets,"editors":editors}),
        )
    }

    pub(in crate::session) fn edit_plugin_device(
        &mut self,
        e: PluginDeviceEdit,
        preview: bool,
    ) -> Outcome<Value> {
        self.check_plugin_revision(e.revision)?;
        if e.action == crate::api::PluginDeviceAction::Copy
            && let Some(id) = e.instance.as_deref()
            && self.plugins.active.contains_key(id)
            && let Some(reference) = self.plugins.index.get(id)
        {
            self.checked_snapshot(id, reference)?;
        }
        let preset = if let Some(id) = &e.preset {
            let pool = self.resource_pool()?;
            let Some(Content::PluginState { state }) = pool.resolve(id, None) else {
                return Err(invalid(
                    "Expected a plugin_state resource ID from this project.",
                ));
            };
            Some(state.clone())
        } else {
            None
        };
        let (source, id) = edit::plugin_devices::candidate(
            self.project()?,
            &self.doc.source,
            &self.plugins.index,
            &e,
            preset.as_ref(),
        )
        .map_err(invalid)?;
        let changed = self.doc.source != source;
        if preview {
            let (project, states) =
                format::parse_document(&source, &self.temporary_id).map_err(invalid)?;
            self.check_device_change(&project, &states, &Change::Device)?;
            self.prepare_plugin_change(&states, &Change::Device)?;
            self.verify_source()?;
            return Ok(
                json!({"revision":e.revision,"preview":true,"changed":changed,"count":1,
                "instance_id":id,"source":source,"project":project,"status":self.state}),
            );
        }
        self.save(source, Change::Device)?;
        self.state.can_undo = !self.undo.is_empty();
        self.state.can_redo = !self.redo.is_empty();
        Ok(
            json!({"revision":self.doc.revision,"preview":false,"changed":changed,"count":1,
            "instance_id":id,"status":self.state}),
        )
    }
}

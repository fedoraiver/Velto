//! Offline device control. A project may select a class and pin bytes, never
//! a module path, executable adapter, native load permission or editor grant.
use super::{Change, Index, Outcome, Session, edit, format, invalid, parameters::Binding};
use crate::{
    api::PluginDeviceEdit,
    model::{
        Project,
        plugins::{PluginDevice, PluginFormat},
    },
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
    device.format == PluginFormat::Vst3
        && device.class_id.eq_ignore_ascii_case(&binding.class_id)
        && device.fingerprint.as_deref() == binding.module.as_ref().map(|m| m.fingerprint.as_str())
}

impl Session {
    pub(super) fn check_device_binding(&self, id: &str, binding: &Binding) -> Outcome<()> {
        let placed = self
            .project()?
            .plugin_devices()
            .find(|(_, _, _, d)| d.instance_id == id);
        let state_format = self
            .plugins
            .index
            .get(id)
            .and_then(|state| format::plugin_state_format(&state.plugin));
        if state_format.is_some_and(|format| format != PluginFormat::Vst3)
            || placed.is_some_and(|(_, _, _, device)| !matches(device, binding))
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
            if matches!(change, Change::Device)
                && device.format == PluginFormat::Vst2
                && let Some(hash) = &device.fingerprint
                && self
                    .discovery
                    .unsupported_vst2_layout(&device.class_id, hash)
            {
                return Err(invalid(
                    "The scanned VST2 layout is unsupported. Choose a compatible processor.",
                ));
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
                let format = format::plugin_state_format(&state.plugin).unwrap_or_default();
                let binding = self.plugins.active.get(id)
                    .filter(|_| format == PluginFormat::Vst3)
                    .and_then(|a| a.parameters()).and_then(|a|a.binding().ok());
                let class_id = match format {
                    PluginFormat::Vst2 => state.plugin.strip_prefix("vst2_"),
                    PluginFormat::Vst3 => binding.as_ref().map(|b|b.class_id.as_str())
                        .or_else(|| state.plugin.strip_prefix("vst3_")),
                    PluginFormat::Clap => None,
                };
                let (resource, version) = Content::PluginState { state: state.clone() }.preset();
                json!({"instance_id":id,"format":format,"plugin_id":state.plugin,"state_version":state.version,"bound":binding.is_some(),
                    "preset":resource,"preset_version":version,
                    "class_id":class_id,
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
            |device| self.discovery.device_comment(device),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::Command,
        plugin_state::{Snapshot, StateRef},
        session::plugin_history::Target,
    };
    use std::fs;

    #[test]
    fn vst2_snapshots_keep_their_identity_through_placement_capture_and_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("silent.velto");
        let settings = dir.path().join("settings.json");
        let source = "velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack t \"Keys\"\nend\nfinish\n";
        fs::write(&path, source).unwrap();
        let mut s = Session::open(path.clone(), settings.clone());
        let target = Target {
            instance: "rack",
            plugin: "vst2_FFFFFFFF",
            version: 1,
        };
        let initial = Snapshot {
            component: vec![0, 1, 255],
            controller: None,
        };
        s.insert_plugin_state(s.doc.revision, target, initial.clone())
            .unwrap();
        let unplaced = s.list_plugin_devices().unwrap()["unplaced"][0].clone();
        assert_eq!(unplaced["format"], "vst2");
        assert_eq!(unplaced["class_id"], "FFFFFFFF");
        assert_eq!(unplaced["plugin_id"], target.plugin);
        assert_eq!(unplaced["bound"], false);
        assert!(unplaced["fingerprint"].is_null());
        let binding = Binding {
            class_id: "FFFFFFFF".into(),
            plugin_id: target.plugin.into(),
            state_version: 1,
            plugin_version: "1".into(),
            module: None,
            registration: None,
            editor_generation: None,
            fallback: None,
            fields: Vec::new(),
        };
        assert_eq!(
            s.check_device_binding("rack", &binding).unwrap_err().0,
            "denied"
        );
        let revision = s.doc.revision;
        let place = |format: &str, class: &str| {
            serde_json::from_value(json!({"op":"edit_plugin_device","revision":revision,
                "action":"place","track":"t","instance":"rack","format":format,"class_id":class}))
            .unwrap()
        };
        for (format, class) in [
            ("vst2", "00000000"),
            ("vst2", "FFFFFFFFF"),
            ("vst2", "FFFFFFFE"),
            ("vst3", "0123456789ABCDEF0123456789ABCDEF"),
            ("clap", "FFFFFFFF"),
        ] {
            assert_eq!(s.execute(place(format, class)).unwrap_err().0, "invalid");
            assert_eq!(s.doc.revision, revision);
        }
        s.execute(place("vst2", "ffffffff")).unwrap();
        assert_eq!(
            s.execute(place("vst2", "ffffffff")).unwrap_err().0,
            "conflict"
        );
        assert_eq!(
            s.check_device_binding("rack", &binding).unwrap_err().0,
            "denied"
        );
        let placed = s.doc.source.clone();
        let invalid = Snapshot {
            component: vec![42],
            controller: Some(Vec::new()),
        };
        let reference = StateRef::capture(target.plugin, 1, &invalid).unwrap();
        let revision = s.doc.revision;
        assert_eq!(
            s.commit_host_gesture("rack", &reference, invalid)
                .unwrap_err()
                .0,
            "invalid"
        );
        assert_eq!(s.doc.revision, revision);
        assert_eq!(fs::read_to_string(&path).unwrap(), placed);
        let updated = Snapshot {
            component: vec![42, 0, 128],
            controller: None,
        };
        let reference = StateRef::capture(target.plugin, 1, &updated).unwrap();
        s.commit_host_gesture("rack", &reference, updated.clone())
            .unwrap();
        let saved = s.doc.source.clone();
        let revision = s.doc.revision;
        s.commit_host_gesture("rack", &reference, updated.clone())
            .unwrap();
        assert_eq!(s.doc.revision, revision);
        assert_eq!(s.plugin_snapshot(revision, target).unwrap(), updated);
        s.execute(Command::Undo {
            transaction_id: None,
            revision,
        })
        .unwrap();
        assert_eq!(s.doc.source, placed);
        assert_eq!(s.plugin_snapshot(s.doc.revision, target).unwrap(), initial);
        s.execute(Command::Redo {
            transaction_id: None,
            revision: s.doc.revision,
        })
        .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        drop(s);
        let s = Session::open(path, settings);
        assert_eq!(s.plugin_snapshot(s.doc.revision, target).unwrap(), updated);
        let row = &s.list_plugin_devices().unwrap()["devices"][0];
        assert_eq!(row["plugin_id"], target.plugin);
        assert_eq!(row["state_version"], 1);
        assert_eq!(row["load_authorized"], false);
        assert_eq!(row["gui_authorized"], false);
        assert!(s.audio.is_none());
    }
}

//! Offline device control. A project may select a class and pin bytes, never
//! a module path, executable adapter, native load permission or editor grant.
use super::{Change, Index, Outcome, Session, edit, format, invalid, parameters::Binding};
use crate::{
    api::{PluginDeviceEdit, TrackAction, TrackEdit},
    model::{
        Project,
        history::Operation,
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

// A freeze adds just one media declaration and the printed placement. Undo
// reverses the same source pair. A thaw retains the declaration. Comparing
// the inverse byte for byte also checks the original (masked) device switches,
// every slot, state reference, wire and all unrelated tracks.
fn exact_freeze_edit(
    active: (&Project, &str, &Index),
    frozen: (&Project, &str, &Index),
    operation: Operation,
) -> bool {
    let (before, original, states) = active;
    let (after, printed, retained) = frozen;
    if states != retained {
        return false;
    }
    let Some(track) = after
        .tracks
        .iter()
        .zip(&before.tracks)
        .find_map(|(new, old)| {
            (new.id == old.id && !new.frozen_clips.is_empty() && old.frozen_clips.is_empty())
                .then_some(new)
        })
    else {
        return false;
    };
    let Ok(restored) = edit::thaw(after, printed, &track.id) else {
        return false;
    };
    if operation == Operation::ThawTrack {
        return restored.source == original;
    }
    let Some(region) = &track.clips[0].media else {
        return false;
    };
    let Some(member) = after.media.iter().find(|m| m.id == region.source) else {
        return false;
    };
    // edit_media inserts the new declaration immediately before the first
    // track, so removing the printed clip cannot change its row number.
    operation == Operation::FreezeTrack
        && member.line + 1 == after.tracks[0].line
        && !before.media.iter().any(|m| m.id == member.id)
        && crate::package::freeze_path(&member.path)
        && member
            .id
            .strip_prefix("frozen_")
            .is_some_and(|nonce| member.path == format!("Media/freeze_{nonce}.wav"))
        && restored
            .source
            .split_inclusive('\n')
            .enumerate()
            .filter_map(|(i, line)| (i + 1 != member.line).then_some(line))
            .eq(original.split_inclusive('\n'))
}

impl Session {
    // Only a typed track deletion can remove these instances. A source write
    // with the same resulting text still goes through the ordinary edit guard.
    pub(in crate::session) fn track_change<'a>(
        &self,
        edits: impl Iterator<Item = &'a TrackEdit>,
    ) -> Change {
        let deleted: HashSet<_> = edits
            .filter(|e| e.action == TrackAction::Delete)
            .filter_map(|e| e.track.as_deref())
            .collect();
        if deleted.is_empty() {
            return Change::Edit;
        }
        let devices: HashSet<_> = self
            .doc
            .project
            .iter()
            .flat_map(Project::plugin_devices)
            .filter(|(track, ..)| deleted.contains(track.id.as_str()))
            .map(|(_, _, _, device)| device.instance_id.clone())
            .collect();
        if devices.is_empty() {
            Change::Edit
        } else {
            Change::DeleteTrackDevices(devices)
        }
    }

    pub(in crate::session) fn check_device_write(
        &self,
        project: &Project,
        text: &str,
        states: &Index,
        change: &Change,
    ) -> Outcome<()> {
        let operation = match change {
            Change::Edit => self.history_edit.as_ref(),
            Change::Undo => self.undo.last().map(|step| &step.edit),
            Change::Redo => self.redo.last().map(|step| &step.edit),
            _ => None,
        }
        .map(|edit| edit.operation);
        if self.doc.error.is_none() {
            let current = self.project()?;
            if let Some(op @ (Operation::FreezeTrack | Operation::ThawTrack)) = operation {
                let old = (current, self.doc.source.as_str(), &self.plugins.index);
                let new = (project, text, states);
                let freezing = (op == Operation::FreezeTrack) != matches!(change, Change::Undo);
                let (active, frozen) = if freezing { (old, new) } else { (new, old) };
                if !exact_freeze_edit(active, frozen, op) {
                    return Err(invalid(
                        "Unexpected change to a frozen track or its devices.",
                    ));
                }
                return Ok(());
            }
            if matches!(change, Change::Edit | Change::DeleteTrackDevices(_))
                && [current, project]
                    .into_iter()
                    .any(|p| p.plugin_devices().any(|(t, ..)| !t.frozen_clips.is_empty()))
            {
                let mut switches = edit::device_switches(&self.doc.source);
                if let Change::DeleteTrackDevices(removed) = change {
                    switches.retain(|id, _| !removed.contains(*id));
                }
                if switches != edit::device_switches(text) {
                    return Err(invalid(
                        "Use edit_plugin_device to change a plugin device or its state.",
                    ));
                }
            }
        }
        self.check_device_change(project, states, change)
    }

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
        let mut before = locations(self.project()?);
        let after = locations(project);
        let unexpected = match change {
            Change::Edit => {
                before != after
                    || before
                        .keys()
                        .any(|id| self.plugins.index.get(*id) != states.get(*id))
            }
            Change::DeleteTrackDevices(removed) => {
                before.retain(|id, _| !removed.contains(*id));
                before != after
                    || !self
                        .plugins
                        .index
                        .iter()
                        .filter(|(id, _)| !removed.contains(*id))
                        .eq(states.iter())
            }
            _ => false,
        };
        if unexpected {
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
            // Cover copies, replacements, chain presets and network edits. History
            // replay can restore an existing project exactly on every platform.
            if matches!(change, Change::Device) && !device.format.can_add() {
                return Err((
                    "unsupported",
                    "Audio Units require the macOS arm64 host.".into(),
                ));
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
            let processor = self.discovery.processor_status(
                device.format,
                &device.class_id,
                device.fingerprint.as_deref(),
            );
            let running = self.hosts.running(id);
            // No parameter request or worker call. Only the current chain can
            // supply this instance's product version.
            let target = if running && device.format == PluginFormat::Vst3 && self.doc.error.is_none()
            {
                self.hosts.mapping_target(
                    id,
                    project,
                    &self.plugins.index,
                    &self.discovery,
                    std::iter::empty(),
                )
            } else {
                None
            };
            let expected = target.as_ref().and_then(|target| {
                self.plugins.hosted.get(id)?.expected_plugin_version(target)
            });
            let (resource, version) = state.map(|s| Content::PluginState { state: s.clone() }.preset()).unzip();
            json!({"instance_id":id, "track":track.id, "slot":slot.id, "position":position,
                "format":device.format,"class_id":device.class_id,"fingerprint":device.fingerprint,
                "bypassed":device.bypassed,"plugin_id":state.map(|s|s.plugin.clone()).unwrap_or_else(||device.plugin_id()),
                "state_version":state.map(|s|s.version),"preset":resource,"preset_version":version,
                "status":if device.format.can_add() { processor.status } else { "macos_only" },
                "diagnostics":processor.diagnostics(device, state, target.as_ref(), expected),
                "bound":self.plugins.active.contains_key(id), "load_authorized":running, "gui_authorized":false})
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
                    PluginFormat::Auv2 | PluginFormat::Auv3 => state.plugin.split_once('_').map(|(_, cid)| cid),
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

    pub(in crate::session) fn edit_network(
        &mut self,
        revision: u64,
        network: Value,
        preview: bool,
    ) -> Outcome<Value> {
        use crate::model::network::{Kind, Network};
        self.check_plugin_revision(revision)?;
        let network: Network =
            serde_json::from_value(network).map_err(|e| invalid(e.to_string()))?;
        network.validate().map_err(invalid)?;
        let project = self.project()?;
        let existing = crate::model::network::read(&self.doc.source).map_err(invalid)?;
        let previous = existing.iter().find(|n| n.id == network.id);
        for node in &network.nodes {
            if let Some(device) = &node.device
                && !previous.is_some_and(|n| {
                    n.nodes.iter().any(|old| {
                        old.id == node.id && old.kind == node.kind && old.device == node.device
                    })
                })
                && !self
                    .discovery
                    .network_role(device, node.kind == Kind::Instrument)
            {
                return Err(invalid(
                    "A new network device must match the class, role and fingerprint of a successful scan.",
                ));
            }
        }
        let candidate = edit::edit_network(project, &self.doc.source, network).map_err(invalid)?;
        let source = candidate.source;
        let changed = source != self.doc.source;
        let (after, states) =
            format::parse_document(&source, &self.temporary_id).map_err(invalid)?;
        let before = locations(project);
        let next = locations(&after);
        if changed
            && (self.hosts.busy()
                || before.iter().any(|(id, location)| {
                    next.get(id) != Some(location)
                        && (self.hosts.running(id) || self.plugins.active.contains_key(*id))
                }))
        {
            return Err(invalid(
                "Stop the affected processor before changing this mixer network.",
            ));
        }
        if preview {
            self.check_device_change(&after, &states, &Change::Device)?;
            self.prepare_plugin_change(&states, &Change::Device)?;
            self.verify_source()?;
            return Ok(
                json!({"revision":revision,"preview":true,"changed":changed,"count":1,"source":source,"project":after,"status":self.state}),
            );
        }
        self.save(source, Change::Device)?;
        self.state.can_undo = !self.undo.is_empty();
        self.state.can_redo = !self.redo.is_empty();
        Ok(
            json!({"revision":self.doc.revision,"preview":false,"changed":changed,"count":1,"status":self.state}),
        )
    }

    pub(in crate::session) fn edit_plugin_device(
        &mut self,
        e: PluginDeviceEdit,
        preview: bool,
    ) -> Outcome<Value> {
        self.check_plugin_revision(e.revision)?;
        if e.format.is_some_and(|format| !format.can_add()) {
            return Err((
                "unsupported",
                "Audio Units require the macOS arm64 host.".into(),
            ));
        }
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
    fn mixer_network_requires_verified_devices_and_is_one_reversible_edit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("network.velto");
        let text = "velto 1\ntitle \"Mix\"\ntempo 120\nmeter 4/4\nbars 2\ntrack keys \"Keys\"\nend\nfinish\n";
        fs::write(&path, text).unwrap();
        let mut session = Session::open(path.clone(), dir.path().join("settings.json"));
        let base = session.doc.revision;
        let pin = "a".repeat(64);
        let graph = json!({"id":"rack","source":"keys","target":null,"groups":[],
            "nodes":[{"id":"room","name":"Room","kind":"effect","device":{
                "format":"clap","class_id":"org.example.room","instance_id":"room_instance",
                "bypassed":false,"fingerprint":pin}}],
            "edges":[{"id":"inlet","from":"input","to":"room"},{"id":"outlet","from":"room","to":"output"}]});
        let row = json!({"format":"clap","id":"room","path":"dummy","fingerprint":pin,
            "source":"cache","duplicates":[],
            "classes":[{"cid":"org.example.room","name":"Room","vendor":"Test","role":"effect"}]});
        for outcome in [None, Some("crash"), Some("success")] {
            let mut module = row.clone();
            module["scan"] = json!(outcome.map(|name| json!({"outcome":name})));
            session.discovery.set_test_catalog(
                serde_json::from_value(json!({
                "busy":false,"discovered":true,"modules":[module]}))
                .unwrap(),
            );
            let result = session.edit_network(base, graph.clone(), true);
            if outcome == Some("success") {
                assert_eq!(result.unwrap()["changed"], true);
            } else {
                assert!(result.is_err());
            }
            assert_eq!(session.doc.revision, base);
            assert!(session.undo.is_empty());
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        let command = |revision| {
            serde_json::from_value(json!({
            "op":"edit_network","network":graph,"revision":revision}))
            .unwrap()
        };
        session.execute(command(base)).unwrap();
        let applied = session.doc.source.clone();
        assert!(applied.contains("# velto-network "));
        assert_eq!(session.undo.len(), 1);
        assert!(session.execute(command(base)).is_err());
        let revision = session.doc.revision;
        session.execute(command(revision)).unwrap();
        assert_eq!(session.doc.revision, revision);
        assert_eq!(session.undo.len(), 1);
        session
            .execute(Command::Undo {
                revision,
                transaction_id: None,
            })
            .unwrap();
        assert_eq!(session.doc.source, text);
        session
            .execute(Command::Redo {
                revision: session.doc.revision,
                transaction_id: None,
            })
            .unwrap();
        assert_eq!(session.doc.source, applied);
        assert_eq!(fs::read_to_string(path).unwrap(), applied);
    }

    #[test]
    fn vst2_snapshots_keep_their_identity_through_placement_capture_and_undo() {
        check_component_state("vst2", "FFFFFFFF", "vst2_FFFFFFFF");
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn audio_unit_snapshots_survive_offline_placement_undo_and_reopen() {
        check_component_state(
            "auv2",
            "61756D756162636441424344",
            "auv2_61756D756162636441424344",
        );
        check_component_state(
            "auv3",
            "61756D756162636441424344",
            "auv3_61756D756162636441424344",
        );
    }

    #[test]
    fn audio_unit_edits_follow_the_host_platform_and_preserve_existing_projects() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("offline.velto");
        let cid = "61756D756162636441424344";
        for key in ["auv2", "auv3"] {
            let line = format!("plugin_device rack t slot {key} {cid} - bypass");
            let text = format!(
                "velto 1\ntitle \"Offline\"\ntempo 120\nmeter 4/4\nbars 2\ntrack t \"Track\"\ninsert slot 0\nend\n{line}\nfinish\n"
            );
            fs::write(&path, &text).unwrap();
            let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
            let rev = s.doc.revision;
            assert_eq!(
                s.list_plugin_devices().unwrap()["devices"][0]["class_id"],
                cid
            );
            let add=serde_json::from_value(json!({"op":"edit_plugin_device","action":"add","format":key,"class_id":cid,"track":"t","revision":rev})).unwrap();
            let copy = serde_json::from_value(
                json!({"op":"edit_plugin_device","action":"copy","instance":"rack","revision":rev}),
            )
            .unwrap();
            if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
                s.execute(add).unwrap();
                s.execute(Command::Undo {
                    transaction_id: None,
                    revision: s.doc.revision,
                })
                .unwrap();
            } else {
                for cmd in [add, copy] {
                    assert_eq!(s.execute(cmd).unwrap_err().0, "unsupported");
                    assert_eq!(s.doc.revision, rev);
                }
            }
            s.execute(Command::SetTempo {
                revision: s.doc.revision,
                tempo: 125.,
            })
            .unwrap();
            assert!(fs::read_to_string(&path).unwrap().contains(&line));
            assert!(s.audio.is_none());
        }
    }

    fn check_component_state(key: &str, cid: &str, plugin: &str) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("silent.velto");
        let settings = dir.path().join("settings.json");
        let source = "velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack t \"Keys\"\nend\nfinish\n";
        fs::write(&path, source).unwrap();
        let mut s = Session::open(path.clone(), settings.clone());
        let target = Target {
            instance: "rack",
            plugin,
            version: 1,
        };
        let initial = Snapshot {
            component: vec![0, 1, 255],
            controller: None,
        };
        s.insert_plugin_state(s.doc.revision, target, initial.clone())
            .unwrap();
        let unplaced = s.list_plugin_devices().unwrap()["unplaced"][0].clone();
        assert_eq!(unplaced["format"], key);
        assert_eq!(unplaced["class_id"], cid);
        assert_eq!(unplaced["plugin_id"], target.plugin);
        assert_eq!(unplaced["bound"], false);
        assert!(unplaced["fingerprint"].is_null());
        let binding = Binding {
            class_id: cid.into(),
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
            ("auv2", "61756D756162636441424345"),
            ("auv3", "61756D756162636441424345"),
        ] {
            let allowed = PluginFormat::from_key(format).unwrap().can_add();
            assert_eq!(
                s.execute(place(format, class)).unwrap_err().0,
                if allowed { "invalid" } else { "unsupported" }
            );
            assert_eq!(s.doc.revision, revision);
        }
        if let Some(other) = match key {
            "auv2" => Some("auv3"),
            "auv3" => Some("auv2"),
            _ => None,
        } {
            assert_eq!(s.execute(place(other, cid)).unwrap_err().0, "invalid");
            assert_eq!(s.doc.revision, revision);
        }
        let lower = cid.to_ascii_lowercase();
        s.execute(place(key, &lower)).unwrap();
        assert_eq!(s.execute(place(key, &lower)).unwrap_err().0, "conflict");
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
        assert_eq!(row["format"], key);
        assert_eq!(row["class_id"], cid);
        assert_eq!(row["plugin_id"], target.plugin);
        assert_eq!(row["state_version"], 1);
        assert_eq!(row["load_authorized"], false);
        assert_eq!(row["gui_authorized"], false);
        assert!(s.audio.is_none());
    }
}

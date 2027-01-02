//! Inspector controls share the discovery view. Opening the section requests
//! project metadata only. Native discovery and scanning remain explicit.
use super::{Manager, hosts::Hosts, parts, placement, tr};
use egui::{Button, Label, RichText, Sense, Ui};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use velto_protocol::{Document, Project, Track, plugins::PluginFormat, routing::MAX_INSERTS};

#[derive(Default)]
pub(super) struct Devices {
    requested: Option<u64>,
    summary: bool,
    parts: Option<Vec<parts::Part>>,
    page: Value,
    refresh: Option<Instant>,
    poll: bool,
    hosts: Hosts,
    class_id: String,
    format: PluginFormat,
}

impl Devices {
    pub(super) fn receive(&mut self, reply: &Value) {
        self.page = reply["result"].clone();
        self.parts = serde_json::from_value(self.page["parts"].clone()).ok();
        self.hosts = Hosts::from_editors(&self.page["editors"]);
        self.poll = self.page["devices"]
            .as_array()
            .is_some_and(|d| !d.is_empty())
            && !self.editor_pending();
        self.refresh = Some(Instant::now() + Duration::from_secs(1));
    }

    fn editor_pending(&self) -> bool {
        self.page["editors"]
            .as_object()
            .is_some_and(|v| v.values().any(|r| r["pending"] == true))
    }

    pub(super) fn changed(&mut self) {
        self.requested = None;
        self.summary = false;
        self.parts = None;
        self.page = Value::Null;
        self.refresh = None;
        self.poll = false;
        self.hosts = Hosts::default();
    }
}

pub(super) fn edit(revision: u64, action: &str, instance: Option<&str>, mut args: Value) -> Value {
    args["op"] = json!("edit_plugin_device");
    args["revision"] = revision.into();
    args["action"] = action.into();
    if let Some(id) = instance {
        args["instance"] = id.into();
    }
    args
}

fn choose(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    replace: Option<&str>,
    class_id: &mut String,
    format: &mut PluginFormat,
    zh: bool,
) -> Option<Value> {
    let t = |key| tr(zh, key);
    let project = doc.project.as_ref()?;
    if replace.is_some_and(|id| placement::shared(project, id)) {
        ui.weak(t(placement::SHARED));
        return None;
    }
    let targets = placement::inspector_targets(ui.ctx(), track, replace);
    ui.weak(t("Use Settings → Plug-ins to discover processors."));
    let choice = placement::choose(ui, doc, track, &targets, true, zh);
    if let Some((target, payload)) = choice {
        ui.close();
        return placement::place(ui, doc, track, target, payload, zh);
    }
    ui.separator();
    ui.collapsing(t("Offline placeholder"), |ui| {
        placeholder(ui, doc.revision, track, replace, class_id, format, zh)
    })
    .body_returned
    .flatten()
}

fn placeholder(
    ui: &mut Ui,
    revision: u64,
    track: &Track,
    replace: Option<&str>,
    class_id: &mut String,
    format: &mut PluginFormat,
    zh: bool,
) -> Option<Value> {
    let t = |key| tr(zh, key);
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(format, PluginFormat::Vst3, "VST3");
        ui.selectable_value(format, PluginFormat::Vst2, "VST2");
        ui.selectable_value(format, PluginFormat::Clap, "CLAP");
        if PluginFormat::Auv2.can_add() {
            ui.selectable_value(format, PluginFormat::Auv2, "AUv2");
            ui.selectable_value(format, PluginFormat::Auv3, "AUv3");
        }
    });
    let hint = match format {
        PluginFormat::Vst3 => "Offline class ID (32 hex digits)",
        PluginFormat::Vst2 => "VST2 class ID (8 hex digits, nonzero)",
        PluginFormat::Clap => "CLAP descriptor ID",
        PluginFormat::Auv2 | PluginFormat::Auv3 => {
            "Audio Unit type, subtype and manufacturer (24 hex digits)"
        }
    };
    ui.add(egui::TextEdit::singleline(class_id).hint_text(t(hint)));
    let valid = format.can_add() && format.valid_id(class_id);
    if ui
        .add_enabled(valid, Button::new(t("Use placeholder")))
        .clicked()
    {
        ui.close();
        let mut args = json!({"format":format,"class_id":class_id});
        if let Some(id) = replace {
            return Some(edit(revision, "replace", Some(id), args));
        }
        args["track"] = json!(track.id);
        return Some(edit(revision, "add", None, args));
    }
    None
}

impl Manager {
    pub(crate) fn buses(&self, revision: u64, instance: &str) -> Option<(usize, usize)> {
        (self.devices.page["revision"] == revision)
            .then(|| self.devices.hosts.buses(instance))
            .flatten()
    }
    // Keep Inspector metadata reads and host polls out of the command palette.
    pub(crate) fn take_status_request(&mut self, tools: &[Value]) -> Option<Value> {
        if let Some(request) = self.catalog_request(tools) {
            return Some(request);
        }
        if std::mem::take(&mut self.devices.summary) {
            return Some(json!({"op":"list_plugin_devices"}));
        }
        let check = self.check_formats && !self.catalog.busy && !self.batch.active();
        if !std::mem::take(&mut self.devices.poll) && (!check || self.devices.editor_pending()) {
            return None;
        }
        if self.devices.editor_pending() {
            return Some(json!({"op":"list_plugin_devices"}));
        }
        if !tools.iter().any(|t| t["name"] == "list_plugin_hosts") {
            return None;
        }
        self.check_formats = false;
        Some(json!({"op":"list_plugin_hosts"}))
    }

    pub(super) fn host_status(&mut self, op: &str, reply: &Value) {
        let result = &reply["result"];
        let page = &mut self.devices.page;
        let hosts = &mut self.devices.hosts;
        if op == "control_plugin_host" && reply["ok"] != true {
            hosts.rejected(reply);
            self.devices.poll = true;
            return;
        }
        if page.is_null() || result["revision"] != page["revision"] {
            *hosts = Hosts::default();
            if let Some(views) = page.get_mut("editors") {
                *views = json!({});
            }
            return;
        }
        hosts.observe(result, op == "control_plugin_host");
        let mut views = serde_json::Map::new();
        if result["available"] == true {
            for host in result["hosts"].as_array().into_iter().flatten() {
                let Some(generation) = host["generation"].as_u64() else {
                    continue;
                };
                for row in host["instances"].as_array().into_iter().flatten() {
                    let Some(id) = row["instance"].as_str() else {
                        continue;
                    };
                    if row["editor_supported"] == false {
                        continue;
                    }
                    let old = &page["editors"][id];
                    let same = old["generation"] == generation;
                    let error = same.then_some(&old["error"]);
                    views.insert(id.to_owned(),json!({"generation":generation,"editor_open":row["editor_open"],
                        "pending":same && old["pending"] == true,
                        "auto_save_pending":same && old["auto_save_pending"] == true,
                        "can_auto_save":row["can_auto_save"],"auto_save":row["auto_save"],"auto_save_error":row["auto_save_error"],
                        "editor_focused":row["editor_focused"],"text_input":row["text_input"],"error":error}));
                }
            }
        }
        page["editors"] = Value::Object(views);
    }

    pub(crate) fn inspector(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        project: &Project,
        track: &Track,
        zh: bool,
    ) -> Option<Value> {
        if let Some(request) = self.chain_presets.show(ui, doc, track, zh) {
            return Some(request);
        }
        let t = |key| tr(zh, key);
        let mut request = None;
        let state = &mut self.devices;
        let rev = doc.revision;
        let catalog = &self.catalog;
        let key = egui::Id::new((
            "plugin-devices",
            &project.id,
            &track.id,
            ui.ctx().viewport_id(),
        ));
        let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
        if ui.toggle_value(&mut open, t("Plug-in devices")).changed() {
            ui.data_mut(|d| d.insert_temp(key, open));
        }
        let current = state.page["revision"] == rev && state.page["project_id"] == project.id;
        if doc.error.is_none()
            && current
            && let Some(parts) = &state.parts
        {
            parts::summary(ui, parts, project, track, zh);
        }
        if !open {
            // Show the part on its own track even if its device lives elsewhere.
            if doc.error.is_none()
                && !current
                && state.requested != Some(rev)
                && project
                    .plugin_devices()
                    .any(|(_, i, _, d)| i == 0 && d.format.supports_instrument_parts())
            {
                state.requested = Some(rev);
                state.summary = true;
            }
            return None;
        }
        ui.weak(t("Parameter controls never start a plug-in."));
        if doc.error.is_some() {
            return None;
        }
        if state.requested != Some(rev) || ui.small_button(t("Refresh devices")).clicked() {
            state.requested = Some(rev);
            return Some(json!({"op":"list_plugin_devices"}));
        }
        let page = &state.page;
        if !current {
            return None;
        }
        state.hosts.notice(ui, zh);
        if let Some(part) = state
            .parts
            .as_deref()
            .unwrap_or_default()
            .iter()
            .find(|p| p.track == track.id && p.output != 1)
            && let Some(cmd) = super::native::buttons(
                ui,
                &page["editors"][&part.instance],
                &part.instance,
                rev,
                zh,
            )
        {
            request = Some(cmd);
        }
        ui.add_enabled_ui(track.inserts.len() < MAX_INSERTS, |ui| {
            egui::containers::menu::MenuButton::new(t("Add plug-in")).config(egui::containers::menu::MenuConfig::default().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)).ui(ui, |ui| {
                for row in page["unplaced"].as_array().into_iter().flatten() {
                    if row["format"].as_str().and_then(PluginFormat::from_key).is_some_and(|format| !format.can_add()) {
                        continue;
                    }
                    if let (Some(id), Some(cid)) = (row["instance_id"].as_str(),row["class_id"].as_str())
                        && ui.button(format!("{} · {id}",t("Place state"))).clicked()
                    {
                        let args=json!({"track":track.id,"format":row["format"],"class_id":cid,"fingerprint":row["fingerprint"]});
                        request=Some(edit(rev,"place",Some(id),args));
                        ui.close();
                    }
                }
                if let Some(cmd) = choose(ui, doc, track, None, &mut state.class_id, &mut state.format, zh) {
                    request = Some(cmd);
                }
            });
        });
        for state in page["unplaced"].as_array().into_iter().flatten() {
            if let Some(id) = state["instance_id"].as_str()
                && state["bound"] == true
            {
                ui.push_id(id, |ui| {
                    ui.strong(format!("{} · {id}", t("Unplaced state")));
                    if let Some(cmd) = self.parameters.inspector(ui, doc, id, zh) {
                        request = Some(cmd);
                    }
                });
            }
        }
        for row in page["devices"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| d["track"] == track.id)
        {
            let Some(id) = row["instance_id"].as_str() else {
                continue;
            };
            let i = row["position"].as_u64().unwrap_or_default() as usize;
            let action = |key, args| edit(rev, key, Some(id), args);
            ui.push_id(id, |ui| {
                ui.separator();
                let name = catalog
                    .modules
                    .iter()
                    .filter(|m| row["format"] == m.format.key() && m.fingerprint.as_deref() == row["fingerprint"].as_str())
                    .flat_map(|m| &m.classes)
                    .find(|c| row["class_id"] == c.cid)
                    .map(|c| c.name.as_str())
                    .unwrap_or(id);
                let cid = row["class_id"].as_str().unwrap_or_default();
                let fingerprint = row["fingerprint"].as_str().unwrap_or("-");
                let format = row["format"].as_str().unwrap_or_default().to_ascii_uppercase();
                let title = RichText::new(format!("{}. {name} · {format}", i + 1)).strong();
                let response = ui.add(Label::new(title).selectable(false).sense(Sense::click()))
                    .on_hover_text(format!("{id}\n{cid}\n{fingerprint}"));
                let plugin_format = row["format"].as_str().and_then(PluginFormat::from_key);
                if plugin_format.is_some_and(|format| !format.can_add()) {
                    ui.weak(t("Audio Units are available only on macOS arm64. This device is preserved offline."));
                    return;
                }
                placement::open_editor(&response, doc, track, id);
                // A pinned discovery match says nothing about why a host has
                // not started. Show its current preflight or approval status below.
                let label = match row["status"].as_str() {
                    _ if row["bound"] == true => Some("Bound offline"),
                    Some("scan_required") => Some(super::AU_SCAN),
                    Some("missing") => Some("Missing processor"),
                    Some("unauthorized") if row["fingerprint"].is_string() => None,
                    Some("unauthorized") => Some("Missing module fingerprint"),
                    Some("fingerprint_mismatch") => Some("Module changed"),
                    _ => Some("Offline placeholder"),
                };
                if !state.hosts.contains(id) && let Some(label) = label {
                    ui.weak(t(label));
                }
                if let Some(cmd) = state.hosts.buttons(ui, row, id, rev, zh) {
                    request = Some(cmd);
                }
                let view = &page["editors"][id];
                let no_editor = match plugin_format {
                    Some(PluginFormat::Auv2 | PluginFormat::Auv3) => Some("Audio Units use the generic parameter controls. Native editors are unavailable."),
                    Some(PluginFormat::Clap) => Some("CLAP native editor unavailable"),
                    Some(PluginFormat::Vst2) if state.hosts.running(id) => Some("VST2 native editor unavailable"),
                    _ => None,
                };
                if (view.is_null() || plugin_format.is_some_and(PluginFormat::is_audio_unit)) && let Some(label) = no_editor {
                    ui.weak(t(label));
                } else if let Some(cmd) = super::native::buttons(ui, view, id, rev, zh) {
                    request = Some(cmd);
                }
                if plugin_format.is_some_and(PluginFormat::supports_instrument_parts) && row["position"] == 0
                    && let Some(parts) = &state.parts
                    && let Some(cmd) = parts::editor(
                        ui, parts, project, track, id, rev,
                        state.hosts.buses(id).and_then(|(_, n)| u32::try_from(n).ok()),
                        zh,
                    )
                {
                    request = Some(cmd);
                }
                if row["bound"] == true || state.hosts.contains(id) || page["editors"][id]["generation"].is_u64() {
                    if let Some(cmd) = self.parameters.inspector(ui, doc, id, zh) {
                        request = Some(cmd);
                    }
                } else {
                    ui.weak(t("Parameters unavailable"));
                }
                ui.horizontal_wrapped(|ui| {
                    let mut bypass = row["bypassed"] == true;
                    if ui.toggle_value(&mut bypass, t("Bypass")).changed() {
                        request = Some(action("bypass", json!({"bypassed":bypass})));
                    }
                    let positions = [
                        ("Earlier", i.checked_sub(1)),
                        ("Later", (i + 1 < track.inserts.len()).then_some(i + 1)),
                    ];
                    for (label, pos) in positions {
                        if ui
                            .add_enabled(pos.is_some(), Button::new(t(label)).small())
                            .clicked()
                        {
                            request = Some(action("move", json!({"position":pos})));
                        }
                    }
                    ui.menu_button(t("Move to track"), |ui| {
                        for target in &project.tracks {
                            if target.id != track.id
                                && target.inserts.len() < MAX_INSERTS
                                && ui
                                    .button(format!("{} · {}", target.name, target.id))
                                    .clicked()
                            {
                                request = Some(action("move", json!({"track":target.id})));
                                ui.close();
                            }
                        }
                    });
                    if ui
                        .add_enabled(
                            track.inserts.len() < MAX_INSERTS,
                            Button::new(t("Copy")).small(),
                        )
                        .clicked()
                    {
                        request = Some(action("copy", json!({})));
                    }
                    egui::containers::menu::MenuButton::new(t("Replace plug-in")).config(egui::containers::menu::MenuConfig::default().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)).ui(ui, |ui| {
                        if let Some(cmd) = choose(ui, doc, track, Some(id), &mut state.class_id, &mut state.format, zh) {
                            request = Some(cmd);
                        }
                    });
                    let key = format!("{}:{}", track.id, row["slot"].as_str().unwrap_or_default());
                    let connected = project
                        .tracks
                        .iter()
                        .flat_map(|t| &t.sends)
                        .any(|s| s.targets(&key)) || track.sends.iter().any(|s|
                            matches!(&s.tap, velto_protocol::routing::Tap::Output { insert, .. } if row["slot"] == *insert));
                    let delete = ui.add_enabled(!connected, Button::new(t("Delete")).small());
                    if delete
                        .on_disabled_hover_text(t("Disconnect sidechains and auxiliary outputs first."))
                        .clicked()
                    {
                        request = Some(action("delete", json!({})));
                    }
                });
                ui.menu_button(t("State presets"), |ui| {
                    if let Some(cmd) = presets(ui, page, row, id, rev, zh) {
                        request = Some(cmd);
                        ui.close();
                    }
                });
            });
        }
        if request.is_none() && state.refresh.is_some_and(|at| at <= Instant::now()) {
            state.refresh = Some(Instant::now() + Duration::from_secs(1));
            state.poll = true;
        }
        request
    }
}

fn presets(ui: &mut Ui, page: &Value, row: &Value, id: &str, rev: u64, zh: bool) -> Option<Value> {
    let mut request = None;
    let mut found = false;
    for preset in page["presets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| {
            p["plugin_id"] == row["plugin_id"]
                && (row["state_version"].is_null() || row["state_version"] == p["state_version"])
        })
    {
        found = true;
        let hash = preset["version"].as_str().unwrap_or_default();
        let selected = row["preset"] == preset["id"];
        let pinned = preset["protected"] == true;
        ui.horizontal(|ui|{
            let label=format!("{} · {} B", hash.get(..10).unwrap_or(hash),preset["size_bytes"]);
            if ui.selectable_label(selected,label).on_hover_text(hash).clicked(){
                let args=json!({"preset":preset["id"]});
                request=Some(edit(rev,"preset",Some(id),args));
            }
            if ui.small_button(tr(zh,if pinned {"Unprotect"} else {"Protect"})).clicked(){
                request=Some(json!({"op":"protect_resource","revision":rev,"id":preset["id"],"protected":!pinned}));
            }
        });
    }
    if !found {
        ui.weak(tr(zh, "No saved states"));
    }
    request
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Id, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

    #[test]
    fn host_refresh_follows_restarts_closure_and_revocation_without_replaying_input() {
        let mut manager = Manager::default();
        manager.receive(
            "list_plugin_devices",
            &json!({"ok":true,"result":{
                "project_id":"mock","revision":42,"editors":{},"devices":[{"instance_id":"fx"}]
            }}),
        );
        let refresh =
            |manager: &mut Manager, generation: u64, open: bool| {
                manager.devices.poll = true;
                assert_eq!(
                    manager.take_status_request(&[json!({"name":"list_plugin_hosts"})]),
                    Some(json!({"op":"list_plugin_hosts"}))
                );
                manager.receive("list_plugin_hosts",&json!({"ok":true,"result":{
                "revision":42,"available":true,"hosts":[{"generation":generation,"instances":[{
                    "instance":"fx","editor_open":open,"editor_focused":open,"text_input":false
                }]}]
            }}));
            };
        refresh(&mut manager, 7, true);
        assert_eq!(manager.devices.page["editors"]["fx"]["editor_open"], true);
        refresh(&mut manager, 7, false);
        assert_eq!(manager.devices.page["editors"]["fx"]["editor_open"], false);
        refresh(&mut manager, 8, false);
        assert_eq!(manager.devices.page["editors"]["fx"]["generation"], 8);
        manager.receive(
            "list_plugin_hosts",
            &json!({"ok":true,"result":{
                "revision":42,"available":true,"hosts":[]
            }}),
        );
        assert_eq!(manager.devices.page["editors"], json!({}));
    }

    #[test]
    fn host_refresh_keeps_auto_save_consent_and_diagnostics_scoped_to_the_view() {
        let mut manager = Manager::default();
        manager.receive(
            "list_plugin_devices",
            &json!({"ok":true,"result":{
                "project_id":"mock","revision":42,"editors":{},"devices":[{"instance_id":"fx"}]
            }}),
        );
        let mut reply = status();
        reply["result"]["hosts"] = json!([{"generation":7,"instances":[{
            "instance":"fx","editor_open":true,"can_auto_save":true,"auto_save":true,
            "auto_save_error":"Finish the pending editor change before saving"
        }]}]);
        manager.receive("list_plugin_hosts", &reply);
        let view = &manager.devices.page["editors"]["fx"];
        assert_eq!(view["auto_save"], true);
        assert!(view["auto_save_error"].is_string());
        reply["result"]["hosts"] = json!([{"generation":8,"instances":[{
            "instance":"fx","editor_open":false,"can_auto_save":false,"auto_save":false
        }]}]);
        manager.receive("list_plugin_hosts", &reply);
        let view = &manager.devices.page["editors"]["fx"];
        assert_eq!(view["auto_save"], false);
        assert_eq!(view["can_auto_save"], false);
        assert!(view["auto_save_error"].is_null());
    }

    fn document() -> Document {
        serde_json::from_value(json!({
            "file":"mock.velto","revision":42,"source":"",
            "project":{"id":"test","id_persisted":true,"title":"Mock","tempo":120.,"meter":[4,4],
                "bars":1,"sections":[],"tracks":[{"id":"keys","name":"Keys","sound":"sine","color":[0,0,0],"line":1,
                "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[],
                "inserts":[{"id":"slot","latency_frames":0}]}]}
        })).unwrap()
    }

    fn frame(
        ctx: &Context,
        manager: &mut Manager,
        events: Vec<Event>,
    ) -> (egui::FullOutput, Option<Value>) {
        frame_for(ctx, manager, &document(), 0, events, vec2(410., 640.))
    }

    fn frame_for(
        ctx: &Context,
        manager: &mut Manager,
        doc: &Document,
        selected: usize,
        events: Vec<Event>,
        size: egui::Vec2,
    ) -> (egui::FullOutput, Option<Value>) {
        manager.parameters.sync(doc);
        let p = doc.project.as_ref().unwrap();
        let mut request = None;
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| request = manager.inspector(ui, doc, p, &p.tracks[selected], false),
        );
        output.textures_delta.clear();
        (output, request)
    }

    fn find(ctx: &Context, manager: &mut Manager, label: &str) -> Option<Pos2> {
        let (view, command) = frame(ctx, manager, vec![]);
        assert_eq!(command, None);
        locate(&view, label)
    }

    fn locate(view: &egui::FullOutput, label: &str) -> Option<Pos2> {
        view.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
    }

    fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    fn click_label(ctx: &Context, manager: &mut Manager, label: &str) -> Option<Value> {
        let pos = find(ctx, manager, label).unwrap_or_else(|| panic!("Missing {label}"));
        assert!(frame(ctx, manager, pointer(pos, true)).1.is_none());
        frame(ctx, manager, pointer(pos, false)).1
    }

    fn placed(ctx: &Context) -> Manager {
        let mut manager = Manager::default();
        assert_eq!(
            click_label(ctx, &mut manager, "Plug-in devices"),
            Some(json!({"op":"list_plugin_devices"}))
        );
        manager.receive(
            "list_plugin_devices",
            &json!({"ok":true,"result":{
                "project_id":"test","revision":42,"editors":{},
                "devices":[{"instance_id":"fx","track":"keys","slot":"slot","position":0,"format":"vst3",
                    "status":"unauthorized","fingerprint":"digest","bypassed":false}],
                "unplaced":[{"instance_id":"other","bound":false}]
            }}),
        );
        assert_eq!(
            manager.take_status_request(&[json!({"name":"list_plugin_hosts"})]),
            Some(json!({"op":"list_plugin_hosts"}))
        );
        manager
    }

    fn status() -> Value {
        json!({"ok":true,"result":{"revision":42,"available":true,"busy":false,
            "formats":{"vst3":true,"clap":true,"vst2":true},
            "hosts":[],"failed":[],"error":null}})
    }

    #[test]
    fn host_launch_requires_the_exact_device_format_and_its_availability() {
        let ctx = Context::default();
        let mut manager = placed(&ctx);
        for format in ["vst3", "clap", "vst2"] {
            let mut reply = status();
            reply["result"]["formats"]
                .as_object_mut()
                .unwrap()
                .remove(format);
            manager.devices.page["devices"][0]["format"] = format.into();
            manager.receive("list_plugin_hosts", &reply);
            assert_eq!(click_label(&ctx, &mut manager, "Start chain…"), None);
        }
        manager.devices.page["devices"][0]
            .as_object_mut()
            .unwrap()
            .remove("format");
        manager.receive("list_plugin_hosts", &status());
        assert_eq!(click_label(&ctx, &mut manager, "Start isolated…"), None);
    }

    #[test]
    fn vst2_placeholder_rejects_zero_and_writes_only_the_offline_device() {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let mut manager = placed(&ctx);
        assert_eq!(click_label(&ctx, &mut manager, "Add plug-in"), None);
        for format in ["VST2", "VST3", "CLAP"] {
            assert!(find(&ctx, &mut manager, format).is_none());
        }
        assert_eq!(click_label(&ctx, &mut manager, "Offline placeholder"), None);
        assert_eq!(click_label(&ctx, &mut manager, "VST2"), None);
        let id = find(&ctx, &mut manager, "VST2 class ID (8 hex digits, nonzero)").unwrap();
        assert!(frame(&ctx, &mut manager, pointer(id, true)).1.is_none());
        assert!(frame(&ctx, &mut manager, pointer(id, false)).1.is_none());
        assert!(
            frame(&ctx, &mut manager, vec![Event::Text("00000000".into())])
                .1
                .is_none()
        );
        assert_eq!(click_label(&ctx, &mut manager, "Use placeholder"), None);
        manager.devices.class_id = "1234abcd".into();
        assert_eq!(
            click_label(&ctx, &mut manager, "Use placeholder"),
            Some(
                json!({"op":"edit_plugin_device","action":"add","revision":42,
                "track":"keys","format":"vst2","class_id":"1234abcd"})
            )
        );
    }

    #[test]
    fn inspector_device_title_uses_the_effective_editor_binding_without_editing() {
        let defaults = crate::Desktop::default();
        let mut rebound = defaults.clone();
        let binding = rebound
            .mouse_bindings
            .iter_mut()
            .find(|b| b.command == "plugin.open_editor")
            .unwrap();
        binding.key = "left".into();
        binding.when = "mouseTarget == plugin_device && panel == inspector".into();
        let mut cleared = defaults.clone();
        cleared.mouse_bindings.clear();
        for (desktop, panel, open_on) in [
            (&defaults, "inspector", Some(2)),
            (&cleared, "inspector", None),
            (&rebound, "inspector", Some(1)),
            (&rebound, "mixer", None),
        ] {
            let ctx = Context::default();
            let mut manager = placed(&ctx);
            manager.devices.page["devices"][0]["format"] = json!("vst3");
            let mut doc = document();
            doc.project.as_mut().unwrap().tracks[0].inserts[0].device = Some(
                velto_protocol::plugins::PluginDevice::vst3(
                    "fx".into(),
                    "0123456789ABCDEF0123456789ABCDEF",
                    None,
                    false,
                )
                .unwrap(),
            );
            let project = doc.project.as_ref().unwrap();
            let view = json!({"window":"main","panel":panel,"track":"keys",
                "windowFocus":true,"terminalFocus":false,"revision":doc.revision});
            let mut draw = |events| {
                let mut output = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(410., 640.))),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        crate::mouse::prepare(ui.ctx(), desktop, &Default::default(), &view, false);
                        assert_eq!(
                            manager.inspector(ui, &doc, project, &project.tracks[0], false),
                            None
                        );
                    },
                );
                output.textures_delta.clear();
                output
            };
            let pos = locate(&draw(vec![]), "1. fx · VST3").unwrap();
            for count in 1..=2 {
                draw(pointer(pos, true));
                draw(pointer(pos, false));
                let intent =
                    ctx.data_mut(|d| d.remove_temp::<(u64, String)>(Id::new("velto-open-plugin")));
                assert_eq!(
                    intent,
                    (open_on == Some(count)).then(|| (doc.revision, "fx".to_owned()))
                );
            }
        }
    }

    #[test]
    fn instrument_parts_summary_requests_metadata_once_and_hides_stale_results() {
        parts_summary(PluginFormat::Vst3, "0123456789ABCDEF0123456789ABCDEF");
        parts_summary(PluginFormat::Vst2, "1234ABCD");
        parts_summary(PluginFormat::Clap, "org.example.Instrument");
    }

    fn parts_summary(format: PluginFormat, class_id: &str) {
        let ctx = Context::default();
        let mut manager = Manager::default();
        let mut doc = document();
        doc.project.as_mut().unwrap().tracks[0].inserts[0].device = Some(
            velto_protocol::plugins::PluginDevice::new(format, "fx".into(), class_id, None, false)
                .unwrap(),
        );
        let frame = |manager: &mut Manager, doc: &Document| {
            let (view, request) = frame_for(&ctx, manager, doc, 0, vec![], vec2(310., 640.));
            assert_eq!(request, None);
            locate(&view, "Shared instrument · Strings").is_some()
        };
        assert!(!frame(&mut manager, &doc));
        assert_eq!(
            manager.take_status_request(&[]),
            Some(json!({"op":"list_plugin_devices"}))
        );
        assert!(!frame(&mut manager, &doc));
        assert_eq!(manager.take_status_request(&[]), None);
        manager.receive(
            "list_plugin_devices",
            &json!({"ok":true,"result":{
                "project_id":"test","revision":42,"parts":[{"id":"strings","name":"Strings",
                "instance":"fx","track":"keys","output":1,"midi_channel":4}]
            }}),
        );
        assert!(frame(&mut manager, &doc));
        doc.revision += 1;
        assert!(!frame(&mut manager, &doc));
        assert_eq!(
            manager.take_status_request(&[]),
            Some(json!({"op":"list_plugin_devices"}))
        );
    }

    #[test]
    fn instrument_parts_template_edits_and_removal_require_explicit_apply() {
        parts_template("vst3");
        parts_template("vst2");
        parts_template("clap");
    }

    fn parts_template(format: &str) {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let mut manager = placed(&ctx);
        let mut doc = document();
        let tracks = &mut doc.project.as_mut().unwrap().tracks;
        for id in ["bass", "lead", "taken"] {
            let mut track = tracks[0].clone();
            track.id = id.into();
            track.name = id.into();
            track.inserts.clear();
            tracks.push(track);
        }
        let mut page = manager.devices.page.clone();
        page["devices"][0]["format"] = format.into();
        page["parts"] = json!([{"id":"part_42_1","name":"Other","instance":"other","track":"taken","output":1,"midi_channel":1}]);
        manager.receive("list_plugin_devices", &json!({"ok":true,"result":page}));
        let mut report = status();
        report["result"]["hosts"] = json!([{"generation":7,"instances":[{
            "instance":"fx","audio_inputs":0,"audio_outputs":64000
        }]}]);
        manager.receive("list_plugin_hosts", &report);
        let size = vec2(310., 1600.);
        let click = |manager: &mut Manager, doc: &Document, label: &str| {
            let frame =
                |manager: &mut Manager, events| frame_for(&ctx, manager, doc, 0, events, size);
            let (view, request) = frame(manager, vec![]);
            assert_eq!(request, None);
            let pos = locate(&view, label).unwrap_or_else(|| panic!("Missing {label}"));
            assert_eq!(frame(manager, pointer(pos, true)).1, None);
            frame(manager, pointer(pos, false)).1
        };
        assert_eq!(click(&mut manager, &doc, "Instrument parts"), None);
        assert_eq!(click(&mut manager, &doc, "Add part"), None);
        assert_eq!(click(&mut manager, &doc, "Add part"), None);
        assert_eq!(
            click(&mut manager, &doc, "Apply parts").unwrap()["parts"],
            json!([
                {"id":"part_42_2","name":"Keys","instance":"fx","track":"keys","output":1,"midi_channel":1},
                {"id":"part_42_3","name":"bass","instance":"fx","track":"bass","output":2,"midi_channel":2}
            ])
        );
        assert_eq!(click(&mut manager, &doc, "OUT 64000"), None);
        let sparse = click(&mut manager, &doc, "Apply parts").unwrap();
        assert_eq!(sparse["parts"].as_array().unwrap().len(), 2);
        assert_eq!(sparse["parts"][1]["output"], 64000);
        assert_eq!(sparse["parts"][1]["midi_channel"], 2);
        report["result"]["hosts"][0]["instances"][0]["audio_outputs"] = 32.into();
        manager.receive("list_plugin_hosts", &report);
        assert_eq!(click(&mut manager, &doc, "Apply parts"), None);
        assert_eq!(click(&mut manager, &doc, "OUT 32"), None);
        assert_eq!(
            click(&mut manager, &doc, "Apply parts").unwrap()["parts"][1]["output"],
            32
        );
        assert_eq!(click(&mut manager, &doc, "Cancel"), None);
        assert_eq!(
            click(&mut manager, &doc, "FLEX · Sytrus · Harmor template"),
            None
        );
        let request = click(&mut manager, &doc, "Apply parts").unwrap();
        assert_eq!(
            request,
            json!({"op":"set_instrument_parts","revision":42,"instance":"fx","parts":[
                {"id":"part_42_2","name":"FLEX","instance":"fx","track":"keys","output":1,"midi_channel":1,"mixer_insert":1},
                {"id":"part_42_3","name":"Sytrus","instance":"fx","track":"bass","output":2,"midi_channel":2,"mixer_insert":2},
                {"id":"part_42_4","name":"Harmor","instance":"fx","track":"lead","output":3,"midi_channel":3,"mixer_insert":3}
            ]})
        );
        doc.revision = 43;
        let (stale, refresh) = frame_for(&ctx, &mut manager, &doc, 0, vec![], size);
        assert_eq!(refresh, Some(json!({"op":"list_plugin_devices"})));
        assert!(locate(&stale, "Apply parts").is_none());
        page["revision"] = 43.into();
        page["parts"] = request["parts"].clone();
        manager.receive("list_plugin_devices", &json!({"ok":true,"result":page}));
        let (view, cmd) = frame_for(&ctx, &mut manager, &doc, 1, vec![], size);
        assert!(cmd.is_none());
        assert!(locate(&view, "Shared instrument · Sytrus").is_some());
        assert!(locate(&view, "MIDI 2 → OUT 2 · fx · Mixer insert note 2").is_some());
        assert_eq!(click(&mut manager, &doc, "Remove"), None);
        let edited = click(&mut manager, &doc, "Apply parts").unwrap();
        assert_eq!(edited["revision"], 43);
        assert_eq!(
            edited["parts"],
            json!([request["parts"][0], request["parts"][2]])
        );
        assert_eq!(click(&mut manager, &doc, "Clear parts"), None);
        assert_eq!(
            click(&mut manager, &doc, "Remove all parts"),
            Some(json!({"op":"set_instrument_parts","revision":43,"instance":"fx","parts":[]}))
        );
    }

    #[test]
    fn inspector_requests_each_host_launch_explicitly_and_reports_approval_errors() {
        let ctx = Context::default();
        let mut manager = placed(&ctx);
        assert_eq!(click_label(&ctx, &mut manager, "Start chain…"), None);
        manager.receive("list_plugin_hosts", &status());
        assert_eq!(
            click_label(&ctx, &mut manager, "Start chain…"),
            Some(
                json!({"op":"control_plugin_host","revision":42,"instance":"fx","action":"start","isolated":false})
            )
        );
        let mut reply = status();
        reply["result"]["busy"] = true.into();
        manager.receive("control_plugin_host", &reply);
        assert!(find(&ctx, &mut manager, "Starting plug-in host…").is_some());
        assert_eq!(click_label(&ctx, &mut manager, "Start isolated…"), None);
        manager.devices.refresh = Some(Instant::now());
        assert!(frame(&ctx, &mut manager, vec![]).1.is_none());
        assert_eq!(
            manager.take_status_request(&[json!({"name":"list_plugin_hosts"})]),
            Some(json!({"op":"list_plugin_hosts"}))
        );
        reply["result"]["busy"] = false.into();
        reply["result"]["error"] = "Local approval denied".into();
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, "Local approval denied").is_some());
        assert_eq!(
            click_label(&ctx, &mut manager, "Start isolated…"),
            Some(
                json!({"op":"control_plugin_host","revision":42,"instance":"fx","action":"start","isolated":true})
            )
        );
        manager.receive(
            "control_plugin_host",
            &json!({"ok":false,"error":"Startup rejected"}),
        );
        manager.receive("list_plugin_hosts", &status());
        assert!(find(&ctx, &mut manager, "Startup rejected").is_some());
    }

    #[test]
    fn restart_uses_the_failed_generation_and_requires_a_checkpoint() {
        let ctx = Context::default();
        let mut manager = placed(&ctx);
        let mut reply = status();
        reply["result"]["failed"] =
            json!([{"generation":77,"instances":["fx"],"fallback":"dry","restartable":false}]);
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, "Restart group…").is_none());
        reply["result"]["failed"][0]["restartable"] = json!(true);
        manager.receive("list_plugin_hosts", &reply);
        assert_eq!(
            click_label(&ctx, &mut manager, "Restart group…"),
            Some(
                json!({"op":"control_plugin_host","revision":42,"action":"restart","instance":"fx","generation":77})
            )
        );
    }

    #[test]
    fn inspector_keeps_parameters_when_clap_and_vst2_native_views_are_unavailable() {
        for (format, notice) in [
            ("clap", "CLAP native editor unavailable"),
            ("vst2", "VST2 native editor unavailable"),
        ] {
            unsupported_native_view(format, notice);
        }
    }

    fn unsupported_native_view(format: &str, notice: &str) {
        let ctx = Context::default();
        let mut manager = placed(&ctx);
        manager.devices.page["devices"][0]["format"] = json!(format);
        let mut reply = status();
        reply["result"]["hosts"] = json!([{"generation":7,"track":"keys","instances":[{
            "instance":"fx","format":format,"editor_supported":false,"editor_open":false
        }]}]);
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, "Parameters").is_some());
        assert!(find(&ctx, &mut manager, notice).is_some());
        assert!(find(&ctx, &mut manager, "Open native editor…").is_none());
        reply["result"]["hosts"][0]["instances"][0]["editor_supported"] = json!(true);
        manager.receive("list_plugin_hosts", &reply);
        assert_eq!(
            click_label(&ctx, &mut manager, "Open native editor…"),
            Some(json!({
                "op":"control_plugin_editor","revision":42,"instance":"fx","generation":7,"action":"open"
            }))
        );
    }

    #[test]
    fn inspector_saves_only_the_current_verified_generation() {
        verified_save("vst3", "notified_gestures");
        verified_save("vst2", "explicit_capture");
    }

    fn verified_save(format: &str, history: &str) {
        let ctx = Context::default();
        let mut manager = placed(&ctx);
        manager.devices.page["devices"][0]["format"] = json!(format);
        let mut reply = status();
        reply["result"]["hosts"] = json!([{"generation":7,"track":"keys",
            "instances":[{"instance":"fx","format":format,"editor_open":false,
                "state_history":history,"can_save_state":false}]}]);
        manager.receive("list_plugin_hosts", &reply);
        let label = "Save plug-in state";
        assert!(find(&ctx, &mut manager, label).is_none());
        reply["result"]["hosts"][0]["instances"][0]["can_save_state"] = true.into();
        manager.receive("list_plugin_hosts", &reply);
        let pos = find(&ctx, &mut manager, label).unwrap();
        assert!(frame(&ctx, &mut manager, pointer(pos, true)).1.is_none());
        reply["result"]["hosts"][0]["generation"] = 8.into();
        manager.receive("list_plugin_hosts", &reply);
        assert!(frame(&ctx, &mut manager, pointer(pos, false)).1.is_none());
        assert_eq!(
            click_label(&ctx, &mut manager, label),
            Some(
                json!({"op":"control_plugin_host","action":"save_state","revision":42,"instance":"fx","generation":8})
            )
        );
    }

    #[test]
    fn stop_group_hides_the_generation_and_rejects_clicks_across_restarts() {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let mut manager = placed(&ctx);
        let mut reply = status();
        reply["result"]["hosts"] = json!([{"generation":7,"track":"keys",
            "instances":[{"instance":"fx","editor_open":false}]}]);
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, "Start chain…").is_none());
        let label = "Stop group";
        let pos = find(&ctx, &mut manager, label).unwrap();
        assert!(frame(&ctx, &mut manager, pointer(pos, true)).1.is_none());
        reply["result"]["hosts"][0]["generation"] = 8.into();
        manager.receive("list_plugin_hosts", &reply);
        let (view, request) = frame(&ctx, &mut manager, pointer(pos, false));
        assert_eq!(locate(&view, label), Some(pos));
        assert_eq!(request, None);
        assert_eq!(
            click_label(&ctx, &mut manager, label),
            Some(
                json!({"op":"control_plugin_host","revision":42,"action":"stop","instance":"fx","generation":8})
            )
        );
        manager.receive("control_plugin_host", &status());
        assert!(find(&ctx, &mut manager, "Host running").is_none());
        reply["result"]["hosts"] = json!([]);
        reply["result"]["failed"] =
            json!([{"generation":9,"track":"keys","instances":["fx"],"fallback":"silence"}]);
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, "Host failed · Silence").is_some());
        assert_eq!(
            click_label(&ctx, &mut manager, label),
            Some(
                json!({"op":"control_plugin_host","revision":42,"action":"stop","instance":"fx","generation":9})
            )
        );
        reply["result"]["revision"] = 41.into();
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, label).is_none());
    }

    #[test]
    fn inspector_refreshes_bridge_diagnostics_without_blocking_clap_or_vst2() {
        let ctx = Context::default();
        let mut manager = placed(&ctx);
        let mut reply = status();
        let reason = "Missing velto_vst3.dll. Install the matching VST3 bridge beside the engine.";
        reply["result"]["formats"] = json!({"vst3":false,"clap":true,"vst2":true});
        reply["result"]["format_diagnostics"] = json!({"vst3":reason,"clap":null});
        manager.devices.page["devices"][0]["format"] = json!("vst3");
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, reason).is_some());
        assert!(find(&ctx, &mut manager, "Missing module fingerprint").is_none());
        assert_eq!(click_label(&ctx, &mut manager, "Start isolated…"), None);
        manager.devices.refresh = Some(Instant::now());
        assert!(frame(&ctx, &mut manager, vec![]).1.is_none());
        assert_eq!(
            manager.take_status_request(&[json!({"name":"list_plugin_hosts"})]),
            Some(json!({"op":"list_plugin_hosts"}))
        );
        reply["result"]["formats"]["vst3"] = json!(true);
        reply["result"]["format_diagnostics"]["vst3"] = Value::Null;
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, reason).is_none());
        assert!(find(&ctx, &mut manager, "Ready to start").is_some());
        assert_eq!(
            click_label(&ctx, &mut manager, "Start isolated…").unwrap()["action"],
            "start"
        );

        reply["result"]["formats"]["vst3"] = json!(false);
        reply["result"]["format_diagnostics"]["vst3"] = json!(reason);
        for format in ["clap", "vst2"] {
            manager.devices.page["devices"][0]["format"] = json!(format);
            manager.receive("list_plugin_hosts", &reply);
            assert!(find(&ctx, &mut manager, reason).is_none());
            assert_eq!(
                click_label(&ctx, &mut manager, "Start isolated…").unwrap()["isolated"],
                true
            );
        }
        reply["result"]["formats"]["vst2"] = Value::Null;
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, "VST2 host unavailable.").is_some());
        assert_eq!(click_label(&ctx, &mut manager, "Start isolated…"), None);
    }

    #[test]
    fn inspector_distinguishes_refused_approval_from_a_failed_start() {
        let ctx = Context::default();
        let mut manager = placed(&ctx);
        let mut reply = status();
        let refusal = "Local plugin permission was not granted";
        let failure = "Plug-in host failed to start.";
        reply["result"]["error"] = json!(refusal);
        reply["result"]["error_kind"] = json!("approval_denied");
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, refusal).is_some());
        assert!(find(&ctx, &mut manager, failure).is_none());
        reply["result"]["error"] = json!("Handshake timed out");
        reply["result"]["error_kind"] = json!("startup_failed");
        manager.receive("list_plugin_hosts", &reply);
        assert!(find(&ctx, &mut manager, refusal).is_none());
        assert!(find(&ctx, &mut manager, failure).is_some());
        assert!(find(&ctx, &mut manager, "Handshake timed out").is_some());
    }

    #[test]
    fn inspector_requires_a_pinned_enabled_device_and_an_available_bridge() {
        let ctx = Context::default();
        let mut manager = placed(&ctx);
        let mut unavailable = status();
        unavailable["result"]["available"] = false.into();
        manager.receive("list_plugin_hosts", &unavailable);
        assert_eq!(click_label(&ctx, &mut manager, "Start chain…"), None);
        manager.receive("list_plugin_hosts", &status());
        manager.devices.page["devices"][0]["bypassed"] = true.into();
        assert_eq!(click_label(&ctx, &mut manager, "Start isolated…"), None);
        manager.devices.page["devices"][0]["bypassed"] = false.into();
        manager.devices.page["devices"][0]["fingerprint"] = Value::Null;
        assert!(find(&ctx, &mut manager, "Start chain…").is_none());
        manager.devices.page["devices"][0]["fingerprint"] = "digest".into();
        manager.devices.page["devices"][0]["status"] = "fingerprint_mismatch".into();
        assert!(find(&ctx, &mut manager, "Start isolated…").is_none());
    }

    #[test]
    fn pending_editor_approval_keeps_the_host_generation_without_authorizing_launch() {
        let ctx = Context::default();
        let mut manager = placed(&ctx);
        let mut page = manager.devices.page.clone();
        page["editors"]["fx"] = json!({"generation":7,"editor_open":false,"pending":true});
        manager.receive("list_plugin_devices", &json!({"ok":true,"result":page}));
        manager.devices.refresh = Some(Instant::now());
        assert!(find(&ctx, &mut manager, "Opening plug-in editor…").is_some());
        assert_eq!(
            manager.take_status_request(&[json!({"name":"list_plugin_hosts"})]),
            Some(json!({"op":"list_plugin_devices"}))
        );
        assert!(find(&ctx, &mut manager, "Start chain…").is_none());
        assert_eq!(
            click_label(&ctx, &mut manager, "Stop group"),
            Some(
                json!({"op":"control_plugin_host","action":"stop","revision":42,"instance":"fx","generation":7})
            )
        );
    }

    #[test]
    fn inspector_requests_only_metadata_and_explicit_device_edits() {
        let ctx = Context::default();
        let click = |manager: &mut Manager, label: &str| click_label(&ctx, manager, label).unwrap();
        let mut manager = Manager::default();
        assert_eq!(
            click(&mut manager, "Plug-in devices"),
            json!({"op":"list_plugin_devices"})
        );
        manager.receive("list_plugin_devices",&json!({"ok":true,"result":{"project_id":"test","revision":42,
            "devices":[{"instance_id":"fx","track":"keys","slot":"slot","position":0,"bypassed":false,"status":"missing"}]}}));
        assert_eq!(
            click(&mut manager, "Bypass"),
            json!({"op":"edit_plugin_device","revision":42,"action":"bypass","instance":"fx","bypassed":true})
        );
        assert_eq!(
            click(&mut manager, "Copy"),
            json!({"op":"edit_plugin_device","revision":42,"action":"copy","instance":"fx"})
        );
        assert_eq!(
            click(&mut manager, "Delete"),
            json!({"op":"edit_plugin_device","revision":42,"action":"delete","instance":"fx"})
        );
        assert!(!manager.catalog.discovered);
        for (open, label, action) in [
            (false, "Open native editor…", "open"),
            (true, "Focus editor", "focus"),
            (true, "Close editor", "close"),
        ] {
            manager.receive(
                "list_plugin_devices",
                &json!({"ok":true,"result":{
                    "project_id":"test","revision":42,
                    "devices":[{"instance_id":"fx","track":"keys","slot":"slot","position":0}],
                    "editors":{"fx":{"generation":7,"editor_open":open,"editor_focused":false}}
                }}),
            );
            assert_eq!(
                click(&mut manager, label),
                json!({"op":"control_plugin_editor","revision":42,
                "instance":"fx","generation":7,"action":action})
            );
        }
    }
}

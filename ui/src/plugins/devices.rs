//! Inspector controls share the discovery view. Opening the section requests
//! project metadata only. Native discovery and scanning remain explicit.
use super::{Manager, tr};
use egui::{Button, Ui};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use velto_protocol::{Document, Project, Track, plugins::PluginCatalog, routing::MAX_INSERTS};

#[derive(Default)]
pub(super) struct Devices {
    requested: Option<u64>,
    page: Value,
    refresh: Option<Instant>,
    poll: bool,
    class_id: String,
}

impl Devices {
    pub(super) fn receive(&mut self, reply: &Value) {
        self.page = reply["result"].clone();
        self.refresh = Some(Instant::now() + Duration::from_secs(1));
    }

    pub(super) fn changed(&mut self) {
        self.requested = None;
        self.page = Value::Null;
        self.refresh = None;
        self.poll = false;
    }
}

fn edit(revision: u64, action: &str, instance: Option<&str>, mut args: Value) -> Value {
    args["op"] = json!("edit_plugin_device");
    args["revision"] = revision.into();
    args["action"] = action.into();
    if let Some(id) = instance {
        args["instance"] = id.into();
    }
    args
}

fn choose(ui: &mut Ui, catalog: &PluginCatalog, class_id: &mut String, zh: bool) -> Option<Value> {
    let mut choice = None;
    let t = |key| tr(zh, key);
    ui.weak(t("Use Settings → Plug-ins to discover processors."));
    egui::ScrollArea::vertical()
        .max_height(170.)
        .show(ui, |ui| {
            for module in &catalog.modules {
                if module.error.is_some() || module.fingerprint.is_none() {
                    continue;
                }
                for class in &module.classes {
                    if ui
                        .button(format!("{} · {}", class.name, class.vendor))
                        .on_hover_text(&class.cid)
                        .clicked()
                    {
                        choice =
                            Some(json!({"class_id":class.cid,"fingerprint":module.fingerprint}));
                    }
                }
            }
        });
    ui.separator();
    ui.add(egui::TextEdit::singleline(class_id).hint_text(t("Offline class ID (32 hex digits)")));
    let valid = class_id.len() == 32
        && class_id.bytes().all(|c| c.is_ascii_hexdigit())
        && class_id.bytes().any(|c| c != b'0');
    if ui
        .add_enabled(valid, Button::new(t("Use placeholder")))
        .clicked()
    {
        choice = Some(json!({"class_id":class_id}));
    }
    if choice.is_some() {
        ui.close();
    }
    choice
}

impl Manager {
    // Keep background reads out of the command palette. Only a pending local
    // decision needs the full device page. Host polls carry no input events.
    pub(crate) fn take_status_request(&mut self, tools: &[Value]) -> Option<Value> {
        if !std::mem::take(&mut self.devices.poll) {
            return None;
        }
        let views = &self.devices.page["editors"];
        if views
            .as_object()
            .is_some_and(|v| v.values().any(|r| r["pending"] == true))
        {
            return Some(json!({"op":"list_plugin_devices"}));
        }
        tools
            .iter()
            .any(|t| t["name"] == "list_plugin_hosts")
            .then(|| json!({"op":"list_plugin_hosts"}))
    }

    pub(super) fn host_status(&mut self, result: &Value) {
        let page = &mut self.devices.page;
        if page.is_null() || result["revision"] != page["revision"] {
            self.keys.observe(&Value::Null);
            if let Some(views) = page.get_mut("editors") {
                *views = json!({});
            }
            return;
        }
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
                    let old = &page["editors"][id];
                    let error = (old["generation"] == generation).then_some(&old["error"]);
                    views.insert(id.to_owned(),json!({"generation":generation,"editor_open":row["editor_open"],
                        "editor_focused":row["editor_focused"],"text_input":row["text_input"],"error":error}));
                }
            }
        }
        page["editors"] = Value::Object(views);
        self.keys.observe(page);
    }

    pub(crate) fn inspector(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        project: &Project,
        track: &Track,
        zh: bool,
    ) -> Option<Value> {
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
        if !open {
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
        if page["revision"] != rev || page["project_id"] != project.id {
            return None;
        }
        ui.add_enabled_ui(track.inserts.len() < MAX_INSERTS, |ui| {
            ui.menu_button(t("Add plug-in"), |ui| {
                for row in page["unplaced"].as_array().into_iter().flatten() {
                    if let (Some(id), Some(cid)) = (row["instance_id"].as_str(),row["class_id"].as_str())
                        && ui.button(format!("{} · {id}",t("Place state"))).clicked()
                    {
                        let args=json!({"track":track.id,"class_id":cid,"fingerprint":row["fingerprint"]});
                        request=Some(edit(rev,"place",Some(id),args));
                        ui.close();
                    }
                }
                if let Some(mut args)=choose(ui,catalog,&mut state.class_id,zh) {
                    args["track"]=json!(track.id);
                    request=Some(edit(rev,"add",None,args));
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
                    .filter(|m| m.fingerprint.as_deref() == row["fingerprint"].as_str())
                    .flat_map(|m| &m.classes)
                    .find(|c| row["class_id"] == c.cid)
                    .map(|c| c.name.as_str())
                    .unwrap_or(id);
                let cid = row["class_id"].as_str().unwrap_or_default();
                let fingerprint = row["fingerprint"].as_str().unwrap_or("-");
                ui.strong(format!("{}. {name}", i + 1))
                    .on_hover_text(format!("{id}\n{cid}\n{fingerprint}"));
                let label = match row["status"].as_str() {
                    _ if page["editors"][id]["generation"].is_u64() => "Host running",
                    _ if row["bound"] == true => "Bound offline",
                    Some("missing") => "Missing processor",
                    Some("unauthorized") => "Not authorized",
                    Some("fingerprint_mismatch") => "Module changed",
                    _ => "Offline placeholder",
                };
                ui.weak(t(label));
                if let Some(cmd) = super::native::buttons(ui, &page["editors"][id], id, rev, zh) {
                    request = Some(cmd);
                }
                if row["bound"] == true || page["editors"][id]["generation"].is_u64() {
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
                    ui.menu_button(t("Replace plug-in"), |ui| {
                        if let Some(args) = choose(ui, catalog, &mut state.class_id, zh) {
                            request = Some(action("replace", args));
                        }
                    });
                    let key = format!("{}:{}", track.id, row["slot"].as_str().unwrap_or_default());
                    let connected = project
                        .tracks
                        .iter()
                        .flat_map(|t| &t.sends)
                        .any(|s| s.target == key);
                    let delete = ui.add_enabled(!connected, Button::new(t("Delete")).small());
                    if delete
                        .on_disabled_hover_text(t("Disconnect incoming sidechains first."))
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
    use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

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
    fn inspector_requests_only_metadata_and_explicit_device_edits() {
        let doc:Document=serde_json::from_value(json!({
            "file":"mock.velto","revision":42,"source":"",
            "project":{"id":"test","id_persisted":true,"title":"Mock","tempo":120.,"meter":[4,4],
                "bars":1,"sections":[],"tracks":[{"id":"keys","name":"Keys","sound":"sine","color":[0,0,0],"line":1,
                "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[],
                "inserts":[{"id":"slot","latency_frames":0}]}]}
        })).unwrap();
        let p = doc.project.as_ref().unwrap();
        let ctx = Context::default();
        let click = |manager: &mut Manager, label: &str| {
            let mut frame = |events| {
                let mut request = None;
                let mut output = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(410., 640.))),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        request = manager.inspector(ui, &doc, p, &p.tracks[0], false);
                    },
                );
                output.textures_delta.clear();
                (output, request)
            };
            let (view, command) = frame(vec![]);
            assert_eq!(command, None);
            let pos = view
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"));
            let input = |pressed| {
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    },
                ]
            };
            assert!(frame(input(true)).1.is_none());
            frame(input(false)).1.unwrap()
        };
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

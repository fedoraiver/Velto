use super::*;
use crate::preview;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

mod body_switch;

struct Rig {
    ctx: Context,
    controls: Controls,
    prefs: Preferences,
    parameters: plugins::parameters::Editor,
    doc: Document,
    group: Value,
    row: Value,
    mode: Mode,
    labels: Vec<(String, Pos2)>,
    remaining: f32,
}

fn devices() -> Value {
    json!({
        "project_id":"project","revision":42,
        "devices":[{"instance_id":"fx","class_id":"demo","format":"vst3","bypassed":false,
            "plugin_id":"processor","state_version":1,"preset":"plugin_state:first"}],
        "presets":[
            {"id":"plugin_state:first","version":"first","plugin_id":"processor","state_version":1},
            {"id":"plugin_state:second","version":"second","plugin_id":"processor","state_version":1},
            {"id":"plugin_state:incompatible","version":"incompatible","plugin_id":"processor","state_version":2},
            {"id":"plugin_state:foreign","version":"foreign","plugin_id":"other","state_version":1}
        ]
    })
}

impl Rig {
    fn new() -> Self {
        let doc = serde_json::from_value(json!({
            "file":"mock.velto","revision":42,"source":"",
            "project":{"id":"project","id_persisted":true,"title":"Mock","tempo":120.,"meter":[4,4],
                "bars":1,"sections":[],"tracks":[{"id":"keys","name":"Keys","sound":"sine","color":[0,0,0],"line":1,
                "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[],
                "inserts":[{"id":"slot","latency_frames":0,"device":{"instance_id":"fx","format":"vst3","class_id":"demo","bypassed":false}}]}]}
        })).unwrap();
        let mut controls = Controls::default();
        controls.devices(&devices());
        Self {
            ctx: Context::default(),
            doc,
            controls,
            prefs: Default::default(),
            parameters: Default::default(),
            mode: Mode::Native,
            labels: vec![],
            remaining: 0.,
            group: json!({"generation":7,"latency_frames":1029,"pipeline_frames":1024}),
            row: json!({"instance":"fx","editor_supported":true,"can_save_state":true,"latency_frames":5}),
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Intent> {
        let mut result = None;
        self.parameters.sync(&self.doc);
        let mut out = self.ctx.run_ui(
            RawInput {
                focused: true,
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(950., 420.))),
                ..Default::default()
            },
            |ui| {
                result = self.controls.show(
                    ui,
                    &mut self.prefs,
                    &self.doc,
                    "fx",
                    &self.group,
                    &self.row,
                    false,
                    self.mode,
                    1.,
                    None,
                    &mut self.parameters,
                );
                self.remaining = ui.available_rect_before_wrap().height();
            },
        );
        out.textures_delta.clear();
        self.labels = out
            .shapes
            .iter()
            .filter_map(|s| {
                if let Shape::Text(t) = &s.shape {
                    Some((
                        t.galley.text().to_owned(),
                        t.pos + t.galley.rect.center().to_vec2(),
                    ))
                } else {
                    None
                }
            })
            .collect();
        result
    }

    fn has(&self, label: &str) -> bool {
        self.labels.iter().any(|(s, _)| s == label)
    }

    fn click(&mut self, label: &str) -> Option<Intent> {
        assert!(self.frame(vec![]).is_none());
        assert!(self.frame(vec![]).is_none());
        let pos = self
            .labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("Missing {label} in {:?}", self.labels))
            .1;
        let pointer = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    modifiers: Modifiers::NONE,
                    button: PointerButton::Primary,
                },
            ]
        };
        assert!(self.frame(pointer(true)).is_none());
        self.frame(pointer(false))
    }

    fn command(&mut self, label: &str) -> Value {
        let Some(Intent::Command(command)) = self.click(label) else {
            panic!("Missing command for {label}");
        };
        command
    }
}

#[test]
fn toolbar_preserves_explicit_empty_and_custom_order() {
    for tools in [json!([]), json!(["routing", "presets", "bypass"])] {
        let stored = json!({"tools":tools});
        let prefs: Preferences = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(serde_json::to_value(prefs).unwrap(), stored);
    }
    assert_eq!(
        serde_json::from_value::<Preferences>(json!({})).unwrap(),
        Preferences::default()
    );
}

#[test]
fn native_leaves_room_and_uses_only_reported_capabilities() {
    let mut r = Rig::new();
    assert!(r.frame(vec![]).is_none());
    assert!(r.remaining > 300.);
    assert!(r.has("CPU Unknown  ·  Latency 5 frames"));
    assert!(r.parameters.take_request().is_none());
    assert!(matches!(
        r.click("External"),
        Some(Intent::Mode(Mode::External))
    ));
    assert!(matches!(
        r.click("Parameters"),
        Some(Intent::Mode(Mode::Parameters))
    ));
    assert_eq!(
        r.command("Bypass"),
        json!({"op":"edit_plugin_device","revision":42,
        "instance":"fx","action":"bypass","bypassed":true})
    );
    assert!(r.click("Presets").is_none());
    assert_eq!(
        r.command("Save plug-in state"),
        json!({"op":"control_plugin_host","revision":42,
        "instance":"fx","generation":7,"action":"save_state"})
    );
    r.row = Value::Null;
    assert!(r.click("External").is_none());
    assert!(!r.has("Save plug-in state"));
    assert!(r.has("CPU Unknown  ·  Latency Unknown"));
}

#[test]
fn comparison_checks_compatibility_revision_project_and_generation() {
    let mut r = Rig::new();
    assert!(r.click("A").is_none());
    assert_eq!(r.controls.slots[0].as_deref(), Some("plugin_state:first"));
    r.controls.slots[1] = Some("plugin_state:second".into());
    assert_eq!(
        r.command("B"),
        json!({"op":"edit_plugin_device","action":"preset",
        "revision":42,"instance":"fx","preset":"plugin_state:second"})
    );
    assert!(r.click("Presets").is_none());
    r.frame(vec![]);
    assert!(r.has("first") && r.has("second"));
    assert!(!r.has("incompatible") && !r.has("foreign"));
    r.doc.revision += 1;
    assert!(r.click("B").is_none());
    let mut page = devices();
    page["revision"] = 43.into();
    page["project_id"] = "other".into();
    r.controls.devices(&page);
    assert!(r.click("B").is_none());
    page["project_id"] = "project".into();
    r.controls.devices(&page);
    assert_eq!(r.command("B")["revision"], 43);
    r.group["generation"] = 8.into();
    r.frame(vec![]);
    assert_eq!(r.controls.slots, [None, None]);
}

#[test]
fn routing_shows_reported_channels_and_only_offers_parts_for_instruments() {
    let mut r = Rig::new();
    r.row["audio_inputs"] = 0.into();
    r.row["audio_outputs"] = 2.into();
    r.row["instrument"] = true.into();
    r.row["signal"] = json!({"sources":[{"track":"keys","midi_channel":3,"output_pair":2}]});
    assert!(r.click("MIDI / I/O").is_none());
    assert!(r.frame(vec![]).is_none());
    assert!(r.has("Stereo inputs / outputs  0 / 2"));
    assert!(r.has("keys · MIDI 3 → OUT 2"));
    assert!(r.has("Instrument parts"));
    r.row["instrument"] = false.into();
    r.row["signal"] = Value::Null;
    assert!(r.frame(vec![]).is_none());
    assert!(!r.has("Instrument parts"));
    assert!(!r.has("keys · MIDI 3 → OUT 2"));
}

#[test]
fn sparse_wrapper_parts_follow_the_current_output_report_without_an_input_count() {
    let mut r = Rig::new();
    r.ctx.global_style_mut(|style| style.animation_time = 0.);
    r.row["instrument"] = true.into();
    r.row["audio_outputs"] = 64.into();
    assert!(r.click("MIDI / I/O").is_none());
    assert!(r.click("Instrument parts").is_none());
    assert!(r.frame(vec![]).is_none());
    assert!(r.has("Available outputs 64"));
    r.row["audio_outputs"] = 32.into();
    assert!(r.frame(vec![]).is_none());
    assert!(r.has("Available outputs 32"));
    r.row["audio_outputs"] = Value::Null;
    assert!(r.frame(vec![]).is_none());
    assert!(!r.has("Available outputs 32"));
    assert!(r.has("Output layout unknown. Existing assignments are preserved."));
}

#[test]
fn restart_requires_a_verified_failed_generation() {
    let mut r = Rig::new();
    r.row = Value::Null;
    r.group = json!({"generation":11,"instances":["fx"],"restartable":false,
        "error":"Checkpoint restore failed"});
    assert!(r.click("Reload").is_none());
    assert!(r.click("Restart group…").is_none());
    assert!(r.has("Checkpoint restore failed"));
    r.group["restartable"] = true.into();
    assert_eq!(
        r.command("Restart group…"),
        json!({"op":"control_plugin_host","revision":42,
        "instance":"fx","generation":11,"action":"restart"})
    );
}

#[test]
fn browser_automates_only_current_effective_fields_in_one_edit() {
    let mut r = Rig::new();
    r.mode = Mode::Parameters;
    assert!(r.frame(vec![]).is_none());
    let (ticket, request) = r.parameters.take_request().unwrap();
    assert_eq!(request["filter"]["instance_id"], "fx");
    let parameter = |id: u32, generation: u64, enabled: bool| {
        json!({
            "instance_id":"fx","class_id":"demo","address":format!("plugin:fx:vst3_{id}"),
            "key":format!("vst3_{id}"),"generation":generation,"type":"number","provider":"vst3",
            "source":id,"min":0.,"max":1.,"value":0.25,"readable":true,"writable":false,
            "undoable":false,"declared_automatable":true,"automatable":enabled,"realtime":enabled
        })
    };
    r.parameters.receive(
        ticket,
        json!({"ok":true,"result":{"revision":42,"total":3,"offset":0,
        "items":[parameter(1,6,true),parameter(2,7,false),parameter(3,7,true)]}}),
    );
    let cmd = r.command("+ Lane");
    assert_eq!(r.labels.iter().filter(|(s, _)| s == "+ Lane").count(), 1);
    assert_eq!(cmd["op"], "edit_curves");
    assert_eq!(cmd["revision"], 42);
    assert_eq!(cmd["changes"][0]["source"]["points"][0]["value"], 0.25);
    assert_eq!(cmd["changes"][1]["instance"]["target"], "plugin:fx:vst3_3");
    let project = r.doc.project.as_mut().unwrap();
    project.curves = project
        .curves
        .edited(
            project,
            serde_json::from_value(cmd["changes"].clone()).unwrap(),
        )
        .unwrap();
    assert!(automation::create(&r.doc, "plugin:fx:vst3_3", 0.25).is_err());
}

#[test]
fn wrapper_parameter_release_survives_device_polls_and_rolls_back_on_rejection() {
    let mut r = Rig::new();
    r.mode = Mode::Parameters;
    assert!(r.frame(vec![]).is_none());
    let (query, _) = r.parameters.take_request().unwrap();
    let row = json!({
        "instance_id":"fx","class_id":"demo","generation":7,"address":"plugin:fx:host.7.voices",
        "key":"host.7.voices","type":"integer","min":1,"max":32,"step":1,
        "provider":"vst3","source":123,"value":4,"readable":true,"writable":true,
        "undoable":true,"declared_automatable":false,"automatable":false,"realtime":false
    });
    r.parameters.receive(
        query,
        json!({"ok":true,"result":{
            "revision":42,"total":1,"offset":0,"items":[row]
        }}),
    );
    assert!(r.frame(vec![]).is_none());
    assert!(r.frame(vec![]).is_none());
    let start = r.labels.iter().find(|(text, _)| text == "4").unwrap().1;
    let end = start + vec2(12., 0.);
    let pointer = |pos, pressed| {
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
    assert!(r.frame(pointer(start, true)).is_none());
    assert!(r.frame(vec![Event::PointerMoved(end)]).is_none());
    assert!(r.frame(vec![]).is_none());
    let drag = r.labels.clone();
    let Some(Intent::Command(edit)) = r.frame(pointer(end, false)) else {
        panic!("Expected one parameter edit on release");
    };
    assert_eq!(edit["op"], "set_parameter");
    assert_eq!(edit["address"], "plugin:fx:host.7.voices");
    assert_eq!(edit["revision"], 42);
    assert!(edit["value"].as_i64().unwrap() > 4);
    let shown = edit["value"].to_string();
    assert!(drag.iter().any(|(s, _)| s == &shown) && r.has(&shown));
    let ticket = preview::dispatch(&r.ctx, Some(&edit)).unwrap();
    for _ in 0..12 {
        r.controls.devices(&devices());
        assert!(r.frame(vec![]).is_none());
        assert!(r.has(&shown) && !r.has("4"));
    }
    // The same binding in a different panel has a different widget ID.
    let binding = serde_json::from_value(json!({
        "project":"project","class_id":"demo","address":"plugin:fx:host.7.voices",
        "provider":"vst3","source":123
    }))
    .unwrap();
    let mut panel = r.ctx.run_ui(RawInput::default(), |ui| {
        ui.horizontal(|ui| {
            assert!(
                r.parameters
                    .panel(ui, &r.doc, &binding, "Voices", false)
                    .is_none()
            );
        });
    });
    panel.textures_delta.clear();
    assert!(
        panel
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == shown))
    );
    r.group["generation"] = 8.into();
    assert!(r.frame(vec![]).is_none());
    assert!(!r.has(&shown) && r.has("No matching parameters"));
    r.group["generation"] = 7.into();
    assert!(r.frame(vec![]).is_none());
    assert!(r.has(&shown));
    preview::reply(&r.ctx, ticket, &json!({"ok":false,"code":"denied"}));
    assert!(r.frame(vec![]).is_none());
    assert!(r.has("4") && !r.has(&shown));
}

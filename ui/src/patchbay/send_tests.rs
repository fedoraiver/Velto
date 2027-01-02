use super::*;
use crate::preview;
use serde_json::json;
use velto_protocol::{
    plugins::{PluginCatalog, PluginDevice, PluginFormat},
    routing::{Insert, MAX_SENDS, SendRoute, Tap},
};

fn fixture() -> Document {
    let track = |id: &str| {
        json!({"id":id,"name":id,"color":[91,150,240],"line":1,"sound":"sine",
            "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[]})
    };
    let mut keys = track("keys");
    keys["output"] = json!("bus");
    keys["sends"] = json!([{"id":"wet","tap":"pre","target":"room","gain_db":-9}]);
    let mut room = track("room");
    room["inserts"] = json!([{"id":"duck","latency_frames":0}]);
    room["sends"] = json!([{"id":"echo","tap":"post","target":"hall","gain_db":-6}]);
    serde_json::from_value(json!({
        "file":"sends.velto","source":"","revision":7,
        "project":{"id":"p","id_persisted":true,"title":"Routes","tempo":120,
            "meter":[4,4],"bars":1,"sections":[],"tracks":[keys,track("bus"),room,track("hall")]}
    }))
    .unwrap()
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

struct Panel {
    ctx: Context,
    doc: Document,
    mode: Mode,
}

impl Panel {
    fn new(mode: Mode) -> Self {
        let ctx = Context::default();
        ctx.global_style_mut(|style| style.animation_time = 0.);
        let panel = Self {
            ctx,
            doc: fixture(),
            mode,
        };
        panel.idle(vec![]);
        panel
    }

    fn frame(&self, events: Vec<Event>) -> (FullOutput, Option<Value>) {
        let mut command = None;
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 520.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                let status = Status {
                    track: Some("room".into()),
                    ..Default::default()
                };
                let owner = ui
                    .id()
                    .with(("patchbay", ui.ctx().viewport_id(), Surface::Mixer));
                ui.data_mut(|d| d.insert_temp(owner, self.mode));
                let mut view = View::new(ui, &self.doc, &status, false, Surface::Mixer);
                for (i, track) in self.doc.project.as_ref().unwrap().tracks.iter().enumerate() {
                    let rect = Rect::from_min_size(pos2(40., 40. + i as f32 * 50.), vec2(42., 50.));
                    view.ports(ui, Some(track), rect);
                }
                if let Some(edit) = view.finish(ui) {
                    assert!(command.replace(edit).is_none());
                }
            },
        );
        output.textures_delta.clear();
        (output, command)
    }

    fn idle(&self, events: Vec<Event>) -> FullOutput {
        let (output, edit) = self.frame(events);
        assert_eq!(edit, None);
        output
    }

    fn click(&self, at: Pos2) -> Option<Value> {
        self.idle(pointer(at, true));
        self.frame(pointer(at, false)).1
    }

    fn label(&self, label: &str) -> Pos2 {
        self.idle(vec![]);
        self.idle(vec![])
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing {label}"))
    }

    fn drag(&self, to: Pos2) {
        self.idle(pointer(pos2(71.5, 65.), true));
        self.idle(vec![Event::PointerMoved(to)]);
        assert!(DragAndDrop::has_payload_of_type::<Drag>(&self.ctx));
    }
}

#[test]
fn parallel_menu_and_drop_append_one_send_without_replacing_output() {
    let panel = Panel::new(Mode::Send);
    let target = pos2(50.5, 115.);
    let add = json!({"op":"edit_routing","revision":7,"track":"keys","kind":"send",
        "action":"add","tap":"post","target":"bus","gain_db":0});
    panel.drag(target);
    assert_eq!(panel.frame(pointer(target, false)).1, Some(add.clone()));
    panel.idle(vec![]);
    assert_eq!(panel.click(pos2(71.5, 65.)), None);
    assert_eq!(panel.click(panel.label("bus · bus")), Some(add));
    panel.idle(vec![]);
    assert_eq!(panel.click(pos2(71.5, 65.)), None);
    assert_eq!(
        panel.click(panel.label("Pre-fader")),
        Some(json!({
            "op":"edit_routing","revision":7,"track":"keys","kind":"send",
            "action":"update","tap":"post","id":"wet"
        }))
    );
}

#[test]
fn send_and_sidechain_previews_keep_the_added_cable_until_sync() {
    for (mode, target) in [(Mode::Send, "room"), (Mode::Sidechain, "room:duck")] {
        let mut panel = Panel::new(mode);
        panel.doc.project.as_mut().unwrap().tracks[0].sends.clear();
        let marks = |out: &FullOutput| {
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::LineSegment { points, .. } if mode == Mode::Send => Some(points[0]),
                    Shape::Circle(c) if mode == Mode::Sidechain && c.radius == 1.5 => {
                        Some(c.center)
                    }
                    _ => None,
                })
                .filter(|p| (70.0..160.0).contains(&p.y))
                .collect::<Vec<_>>()
        };
        assert!(marks(&panel.idle(vec![])).is_empty());
        let to = pos2(50.5, 165.);
        panel.idle(pointer(pos2(71.5, 65.), true));
        let wire = marks(&panel.idle(vec![Event::PointerMoved(to)]));
        assert!(!wire.is_empty());
        let (release, request) = panel.frame(pointer(to, false));
        assert_eq!(
            request,
            Some(json!({"op":"edit_routing","revision":7,"track":"keys",
            "kind":"send","action":"add","tap":"post","target":target,"gain_db":0}))
        );
        assert_eq!(marks(&release), wire);
        assert!(
            !release
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Circle(c) if c.radius == 8.))
        );
        let ticket = preview::dispatch(&panel.ctx, request.as_ref()).unwrap();
        for _ in 0..12 {
            assert_eq!(marks(&panel.idle(vec![])), wire);
        }
        preview::reply(
            &panel.ctx,
            ticket,
            &json!({"ok":true,"result":{"revision":8}}),
        );
        assert_eq!(marks(&panel.idle(vec![])), wire);
        let keys = &mut panel.doc.project.as_mut().unwrap().tracks[0];
        assert!(keys.sends.is_empty());
        assert_eq!(output(keys), "bus");
        keys.sends.push(SendRoute {
            id: "added".into(),
            target: target.into(),
            tap: Tap::Post,
            gain_db: 0.,
        });
        panel.doc.revision += 1;
        preview::document(&panel.ctx, panel.doc.revision);
        assert_eq!(marks(&panel.idle(vec![])), wire);
    }
}

#[test]
fn send_gain_drag_commits_only_the_addressed_level_on_release() {
    let panel = Panel::new(Mode::Send);
    assert_eq!(panel.click(pos2(71.5, 65.)), None);
    panel.idle(vec![]);
    let at = panel
        .idle(vec![])
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().ends_with(" dB") => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap();
    panel.idle(pointer(at, true));
    panel.idle(vec![Event::PointerMoved(at + vec2(12., 0.))]);
    let end = at + vec2(28., 0.);
    panel.idle(vec![Event::PointerMoved(end)]);
    let edit = panel.frame(pointer(end, false)).1.unwrap();
    assert_eq!(edit["op"], "set_parameter");
    assert_eq!(edit["revision"], 7);
    assert_eq!(edit["address"], "send:keys:wet:gain");
    let gain = edit["value"].as_f64().unwrap() as f32;
    assert!(gain > -9.);
    let ticket = preview::dispatch(&panel.ctx, Some(&edit)).unwrap();
    let check_hint = |db: f32| {
        let mut output = panel.ctx.run_ui(RawInput::default(), |ui| {
            let status = Status::default();
            let view = View::new(ui, &panel.doc, &status, false, Surface::Mixer);
            let room = &panel.doc.project.as_ref().unwrap().tracks[2];
            view.inlet_hint(ui, Some(room), Mode::Send);
        });
        output.textures_delta.clear();
        let expected = format!("keys · wet → room · Pre-fader · {db} dB");
        assert!(output.shapes.iter().any(|s| matches!(&s.shape,
            Shape::Text(t) if t.galley.text() == expected)));
    };
    panel.idle(vec![]);
    check_hint(gain);
    preview::reply(&panel.ctx, ticket, &json!({"ok":false,"code":"conflict"}));
    check_hint(-9.);
}

#[test]
fn parallel_routes_match_both_directions_and_reject_cycles_capacity_and_stale_drops() {
    let mut panel = Panel::new(Mode::Send);
    let tracks = &panel.doc.project.as_ref().unwrap().tracks;
    let mut connections = Vec::new();
    for track in tracks {
        Mode::Send.each_target(track, |to| {
            connections.push((track.id.clone(), to.to_owned()))
        });
    }
    assert_eq!(
        connections,
        [
            ("keys".to_owned(), "room".to_owned()),
            ("room".to_owned(), "hall".to_owned())
        ]
    );
    for to in ["hall", "keys", "room", MASTER, "missing", "room:duck"] {
        assert!(Mode::Send.command(&panel.doc, &tracks[3], to).is_none());
    }
    let to = pos2(50.5, 165.);
    panel.drag(to);
    panel.doc.revision += 1;
    panel.idle(pointer(to, false));
    let keys = &mut panel.doc.project.as_mut().unwrap().tracks[0];
    keys.sends = (0..MAX_SENDS)
        .map(|n| SendRoute {
            id: format!("send{n}"),
            tap: Tap::Post,
            target: "room".into(),
            gain_db: 0.,
        })
        .collect();
    let project = panel.doc.project.as_ref().unwrap();
    assert!(project.routing().is_ok());
    assert!(Mode::Send.choices(project, &project.tracks[0]).is_empty());
}

fn device(id: &str, format: PluginFormat) -> Insert {
    let class = match format {
        PluginFormat::Vst3 => "ABCDEF00112233445566778899ABCDEF",
        PluginFormat::Vst2 => "DEADBEEF",
        PluginFormat::Clap => "org.example.FX",
        PluginFormat::Auv2 | PluginFormat::Auv3 => "617566786162636441424344",
    };
    Insert {
        id: id.into(),
        latency_frames: 0,
        device: Some(PluginDevice::new(format, format!("dev_{id}"), class, None, false).unwrap()),
    }
}

#[test]
fn sidechain_targets_only_the_requested_supported_inlet() {
    let mut doc = fixture();
    let project = doc.project.as_mut().unwrap();
    project.tracks[2].inserts.extend([
        device("fx", PluginFormat::Vst3),
        device("stereo", PluginFormat::Vst3),
        device("legacy", PluginFormat::Vst2),
        device("clap", PluginFormat::Clap),
    ]);
    project.tracks[0]
        .inserts
        .push(device("rack", PluginFormat::Vst3));
    project.instrument_parts = serde_json::from_value(json!([
        {"id":"part","instance":"dev_rack","track":"keys","name":"Keys","midi_channel":1,"output":1}
    ]))
    .unwrap();
    let counts = HashMap::from([
        ("dev_fx".into(), 3),
        ("dev_stereo".into(), 1),
        ("dev_legacy".into(), 1),
    ]);
    let inputs = sidechains::Inputs::collect(project, &PluginCatalog::default(), &counts);
    let mut extended = counts.clone();
    extended.insert("dev_legacy".into(), 4);
    let live = sidechains::Inputs::collect(project, &PluginCatalog::default(), &extended);
    assert_eq!(live.resolve("room:legacy:3"), Some("room"));
    assert_eq!(live.resolve("room:legacy:4"), None);
    extended.insert("dev_legacy".into(), 32);
    extended.insert("dev_fx".into(), 64);
    extended.insert("dev_clap".into(), u32::MAX as usize);
    extended.insert("dev_rack".into(), 64);
    let wide = sidechains::Inputs::collect(project, &PluginCatalog::default(), &extended);
    assert_eq!(wide.on("room").len(), 4);
    assert_eq!(wide.resolve("room:legacy:31"), Some("room"));
    assert_eq!(wide.resolve("room:legacy:32"), None);
    assert_eq!(wide.resolve("room:fx:63"), Some("room"));
    assert_eq!(wide.resolve("room:fx:64"), None);
    assert_eq!(wide.resolve("room:clap:4294967294"), Some("room"));
    assert_eq!(wide.resolve("room:clap:4294967295"), None);
    assert_eq!(wide.resolve("room:clap:031"), None);
    assert_eq!(wide.resolve("room:clap:0"), None);
    assert_eq!(wide.resolve("keys:rack:31"), None);
    let offline = sidechains::Inputs::collect(project, &PluginCatalog::default(), &HashMap::new());
    assert_eq!(offline.on("room").len(), 1);
    assert_eq!(offline.resolve("room:duck"), Some("room"));
    for target in ["room:legacy", "room:fx", "room:clap"] {
        assert_eq!(offline.resolve(target), None);
    }
    assert!(inputs.on("keys").is_empty());
    assert_eq!(inputs.on("room").len(), 3);
    let project = doc.project.as_ref().unwrap();
    let keys = &project.tracks[0];
    let add = |target| Mode::Sidechain.connect(&doc, keys, target, &inputs);
    for invalid in [
        "room",
        "room:legacy",
        "room:clap",
        "room:stereo",
        "room:duck:2",
        "room:fx:0",
        "room:fx:3",
        "room:missing",
        "room:fx:02",
        "keys:rack",
    ] {
        assert!(add(invalid).is_none(), "{invalid}");
    }
    for valid in ["room:duck", "room:fx", "room:fx:2"] {
        assert_eq!(
            add(valid),
            Some(json!({
                "op":"edit_routing","revision":7,"track":"keys","kind":"send",
                "action":"add","tap":"post","target":valid,"gain_db":0
            }))
        );
    }
    assert!(
        Mode::Sidechain
            .connect(&doc, &project.tracks[3], "room:fx", &inputs)
            .is_none()
    );
}

#[test]
fn sparse_sidechains_prefer_live_counts_to_successful_pinned_declarations() {
    let mut doc = fixture();
    let project = doc.project.as_mut().unwrap();
    let mut slot = device("legacy", PluginFormat::Vst2);
    let hash = "c".repeat(64);
    slot.device.as_mut().unwrap().fingerprint = Some(hash.clone());
    project.tracks[2].inserts = vec![slot];
    let catalog: PluginCatalog = serde_json::from_value(json!({
        "busy":false,"discovered":true,"modules":[{
            "format":"vst2","id":"mock","path":"mock","source":"cache","fingerprint":hash,
            "classes":[{"cid":"DEADBEEF","name":"Mock","vendor":"Mock","role":"effect"}],
            "duplicates":[],"scan":{"outcome":"success","declared_io":{"inputs":128,"outputs":2}}
        }]
    }))
    .unwrap();
    for (report, last) in [(None, 63), (Some(32), 31), (Some(1), 0), (Some(0), 0)] {
        let counts = report
            .map(|n| HashMap::from([("dev_legacy".into(), n)]))
            .unwrap_or_default();
        let inputs = sidechains::Inputs::collect(project, &catalog, &counts);
        if last > 0 {
            let target = format!("room:legacy:{last}");
            assert_eq!(inputs.resolve(&target), Some("room"));
            let label = inputs.label(&target, false).unwrap();
            assert_eq!(label.contains("Offline input"), report.is_none());
            assert_eq!(inputs.on("room").len(), 1);
        } else {
            assert!(inputs.on("room").is_empty());
        }
        assert_eq!(inputs.resolve(&format!("room:legacy:{}", last + 1)), None);
    }
}

#[test]
fn sparse_sidechain_drop_waits_for_a_bus_and_rechecks_the_layout() {
    for stale in [false, true] {
        let mut panel = Panel::new(Mode::Sidechain);
        panel.doc.project.as_mut().unwrap().tracks[2].inserts =
            vec![device("gate", PluginFormat::Clap)];
        report(&panel, 64);
        panel.idle(vec![]);
        let to = pos2(50.5, 165.);
        panel.drag(to);
        panel.idle(pointer(to, false));
        let last = panel.label("room:gate:63 · dev_gate · Input 63");
        if stale {
            report(&panel, 32);
        }
        let request = panel.click(last);
        if stale {
            assert_eq!(request, None);
        } else {
            assert_eq!(
                request,
                Some(
                    json!({"op":"edit_routing","revision":7,"track":"keys","kind":"send",
                    "action":"add","tap":"post","target":"room:gate:63","gain_db":0})
                )
            );
        }
    }
}

fn report(panel: &Panel, count: usize) {
    let mut plugins = crate::plugins::Manager::default();
    plugins.receive(
        "list_plugin_devices",
        &json!({"ok":true,"result":{"revision":7}}),
    );
    plugins.receive("list_plugin_hosts", &json!({"ok":true,"result":{"revision":7,"available":true,
        "hosts":[{"generation":3,"instances":[{"instance":"dev_gate","audio_inputs":count,"audio_outputs":1}]}]
    }}));
    publish_inputs(&panel.ctx, &panel.doc, &plugins);
}

#[test]
fn sidechain_menu_and_drop_pick_a_specific_effect_and_cancel_on_layout_change() {
    let mut panel = Panel::new(Mode::Sidechain);
    let to = pos2(50.5, 165.);
    panel.drag(to);
    let edit = panel.frame(pointer(to, false)).1.unwrap();
    assert_eq!(edit["target"], "room:duck");
    panel.doc.project.as_mut().unwrap().tracks[2]
        .inserts
        .push(device("gate", PluginFormat::Vst3));
    report(&panel, 3);
    panel.idle(vec![]);
    panel.drag(to);
    panel.idle(pointer(to, false));
    let label = "room:gate:2 · dev_gate · Input 2";
    let edit = panel.click(panel.label(label)).unwrap();
    assert_eq!(edit["target"], "room:gate:2");
    panel.idle(vec![]);
    assert_eq!(panel.click(pos2(71.5, 65.)), None);
    assert_eq!(panel.click(panel.label(label)), Some(edit));
    panel.idle(vec![]);
    panel.drag(to);
    panel.idle(pointer(to, false));
    let stale = panel.label(label);
    report(&panel, 1);
    assert_eq!(panel.click(stale), None);
    panel.idle(vec![]);
    panel.drag(to);
    report(&panel, 3);
    panel.idle(pointer(to, false));
    assert!(!Popup::is_any_open(&panel.ctx));
}

#[test]
fn selected_sidechain_track_shows_incoming_and_outgoing_dotted_cables() {
    let mut panel = Panel::new(Mode::Sidechain);
    let tracks = &mut panel.doc.project.as_mut().unwrap().tracks;
    tracks[0].sends[0].target = "room:duck".into();
    tracks[2].sends[0].target = "hall:key:1".into();
    tracks[3].inserts.push(Insert {
        id: "key".into(),
        latency_frames: 0,
        device: None,
    });
    let dots: Vec<_> = panel
        .idle(vec![])
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Circle(c) if c.radius == 1.5 => Some(c.center),
            _ => None,
        })
        .collect();
    assert!(dots.iter().any(|p| p.y > 65. && p.y < 165.));
    assert!(dots.iter().any(|p| p.y > 165. && p.y < 215.));
}

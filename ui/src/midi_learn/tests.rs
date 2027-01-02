use super::*;
use crate::{midi_ports::Ports, preferences::Desktop};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};
use velto_protocol::live::MidiAction;
use velto_protocol::midi_ports::{Direction, MidiPort, MidiPortEvent, MidiPorts};

const PORT: &str = "midi:in:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn doc() -> Document {
    serde_json::from_value(json!({"revision":42,"file":"memory.velto","source":"","project":{
        "id":"demo","id_persisted":true,"title":"Demo","tempo":120.0,"meter":[4,4],"bars":4,"sections":[],
        "tracks":[{"id":"keys","name":"Keys","color":[80,90,100],"line":1,"sound":"sine",
            "gain_db":-6.0,"pan":0.0,"mute":false,"solo":false,"clips":[]}]
    }})).unwrap()
}

fn view() -> Value {
    json!({"window":"detached:mixer","panel":"mixer","windowFocus":true,"terminalFocus":false,
        "textInputFocus":false,"hasProject":true, "revision":42,"playing":false,
        "keyboard":{"active_layer":"piano"}})
}

fn page(bytes: &[[u8; 3]]) -> MidiPage {
    let events = bytes
        .iter()
        .enumerate()
        .map(|(i, b)| MidiPortEvent {
            port: PORT.into(),
            stream: 1,
            timestamp_us: 1000 + i as u64,
            sequence: 1 + i as u64,
            channel: (b[0] & 15) + 1,
            bytes: b.to_vec(),
            action: match (b[0] >> 4, b[1], b[2]) {
                (8, _, _) | (9, _, 0) => MidiAction::NoteOff,
                (9, _, _) => MidiAction::NoteOn,
                (11, 120 | 123, _) => MidiAction::Panic,
                (11, _, _) => MidiAction::Cc,
                _ => MidiAction::PitchBend,
            },
        })
        .collect();
    MidiPage {
        events,
        cursor: bytes.len() as u64,
        head: bytes.len() as u64,
        streams: [(PORT.into(), 1)].into(),
        ..Default::default()
    }
}

fn action() -> Mapping {
    serde_json::from_value(json!({"id":"pad","source":{"kind":"note","number":64,"channel":2,"port":PORT},
        "target":{"kind":"action","command":"velto.fit"},"layer":"piano","when":"panel == mixer && !playing"})).unwrap()
}

fn knob() -> Mapping {
    serde_json::from_value(json!({"id":"knob","source":{"kind":"cc","number":7,"channel":2,"port":PORT},
        "target":{"kind":"parameter","project":"demo","address":"track:keys:pan","low":1.0,"high":-1.0}})).unwrap()
}

#[test]
fn learn_arms_at_the_tail_and_ignores_late_replies_focus_loss_and_gaps() {
    let mut c = Controller::default();
    let mut time = Instant::now();
    let mut tick = |c: &mut Controller, mode| {
        time += Duration::from_millis(25);
        c.poll(mode, time, |_, _| true)
    };
    assert!(tick(&mut c, Some(Mode::Learn)).is_none());
    let old = c.reading.unwrap();
    let packet = page(&[[0x91, 64, 1]]);
    c.receive(old, json!({"result":packet}));
    assert!(tick(&mut c, Some(Mode::Learn)).is_none());
    assert_eq!(c.since, Some(1));
    let late = c.reading.unwrap();
    assert!(tick(&mut c, None).is_none());
    c.receive(late, json!({"result":packet}));
    assert!(c.ready.is_none() && c.since.is_none());
    let window = || Some(Mode::Window("main".into()));
    tick(&mut c, window());
    c.receive(c.reading.unwrap(), json!({"result":packet}));
    assert!(tick(&mut c, window()).is_none());
    for key in ["more", "truncated"] {
        let mut release = action();
        if let Target::Action { edge, .. } = &mut release.target {
            *edge = Edge::Release;
        }
        c.gestures.update(
            &[release.clone()],
            &Default::default(),
            &view(),
            &doc(),
            Some(packet.clone()),
            Instant::now(),
        );
        let mut gap = json!(packet);
        gap[key] = json!(true);
        gap["head"] = json!(999);
        c.receive(c.reading.unwrap(), json!({"result":gap}));
        assert!(tick(&mut c, window()).is_none());
        assert!(
            c.gestures
                .update(
                    &[release],
                    &Default::default(),
                    &view(),
                    &doc(),
                    Some(page(&[[0x81, 64, 0]])),
                    Instant::now()
                )
                .is_empty()
        );
        assert_eq!(c.since, Some(999));
    }
    c.receive(c.reading.unwrap(), json!({"result":packet}));
    assert!(tick(&mut c, Some(Mode::Window("detached:mixer".into()))).is_none());
    assert!(c.since.is_none());
}

#[test]
fn silence_mappings_dispatch_only_the_requested_scope() {
    let mut studio = Studio::default();
    let mut view = view();
    let doc = doc();
    let ctx = Context::default();
    for (action_id, request) in [
        (Action::StopSounds, json!({"op":"stop_sounds"})),
        (
            Action::StopTrackSounds,
            json!({"op":"stop_sounds","track":"keys"}),
        ),
    ] {
        let mut mapping = action();
        let Target::Action { command, .. } = &mut mapping.target else {
            unreachable!()
        };
        *command = action_id.id().into();
        mapping.validate().unwrap();
        for selected in [false, true] {
            studio.state.track = selected.then(|| "keys".into());
            view["trackSelected"] = json!(selected);
            let result = Gestures::default().update(
                std::slice::from_ref(&mapping),
                &studio.extensions,
                &view,
                &doc,
                Some(page(&[[0x91, 64, 100]])),
                Instant::now(),
            );
            if action_id == Action::StopTrackSounds && !selected {
                assert!(result.is_empty());
            } else {
                let [Dispatch::Local(local)] = result.as_slice() else {
                    panic!("Expected a single desktop action")
                };
                assert_eq!(*local, action_id);
                assert_eq!(studio.execute(*local, &doc, &ctx).as_ref(), Some(&request));
            }
        }
        if let Target::Action { args, .. } = &mut mapping.target {
            *args = json!({"track":"keys"});
        }
        assert!(mapping.validate().is_err());
    }
}

#[test]
fn note_velocity_zero_and_cc_crossings_have_one_owner_per_edge() {
    let mut g = Gestures::default();
    let mut m = action();
    let mut run = |m: &Mapping, bytes: &[[u8; 3]]| {
        g.update(
            std::slice::from_ref(m),
            &Default::default(),
            &view(),
            &doc(),
            Some(page(bytes)),
            Instant::now(),
        )
    };
    let result = run(
        &m,
        &[
            [0x90, 64, 99],
            [0x91, 65, 99],
            [0x91, 64, 1],
            [0x91, 64, 127],
            [0x91, 64, 0],
            [0x91, 64, 50],
            [0x81, 64, 64],
        ],
    );
    assert!(matches!(
        &result[..],
        [Dispatch::Local(Action::Fit), Dispatch::Local(Action::Fit)]
    ));
    m.source.kind = Kind::Cc;
    m.target = Target::Action {
        command: "velto.fit".into(),
        args: json!({}),
        threshold: 75,
        edge: Edge::Release,
    };
    assert!(
        run(
            &m,
            &[
                [0xb1, 64, 0],
                [0xb1, 64, 74],
                [0xb1, 64, 75],
                [0xb1, 64, 127]
            ]
        )
        .is_empty()
    );
    assert_eq!(run(&m, &[[0xb1, 64, 74], [0xb1, 64, 0]]).len(), 1);
    assert!(run(&m, &[[0xb1, 64, 80], [0xb1, 123, 0], [0xb1, 64, 0]]).is_empty());
    assert_eq!(
        run(&m, &[[0xb1, 64, 80], [0xb0, 123, 0], [0xb1, 64, 0]]).len(),
        1
    );
}

#[test]
fn release_rechecks_layer_when_catalog_arguments_and_revocation() {
    let mut g = Gestures::default();
    let mut ext = Extensions::default();
    ext.registry.push(json!({"kind":"script","id":"user.pad","when":"hasProject","permissions":["ui.read"],
        "inputSchema":{"type":"object","required":["n"],"properties":{"n":{"type":"integer","maximum":3}}}}));
    let mut m = action();
    m.target = Target::Action {
        command: "user.pad".into(),
        args: json!({"n":2}),
        edge: Edge::Release,
        threshold: 64,
    };
    let mut run = |m: &Mapping, ext: &Extensions, v: &Value, bytes: &[[u8; 3]]| {
        g.update(
            std::slice::from_ref(m),
            ext,
            v,
            &doc(),
            Some(page(bytes)),
            Instant::now(),
        )
    };
    let down = [[0x91, 64, 60]];
    let up = [[0x81, 64, 80]];
    for (path, value) in [
        ("/keyboard/active_layer", json!("default")),
        ("/panel", json!("source")),
        ("/playing", json!(true)),
        ("/hasProject", json!(false)),
    ] {
        assert!(run(&m, &ext, &view(), &down).is_empty());
        let mut changed = view();
        *changed.pointer_mut(path).unwrap() = value;
        assert!(run(&m, &ext, &changed, &[]).is_empty());
        assert!(run(&m, &ext, &view(), &up).is_empty());
    }
    for key in ["enabled", "trusted"] {
        run(&m, &ext, &view(), &down);
        ext.registry[0][key] = json!(false);
        assert!(run(&m, &ext, &view(), &up).is_empty());
        ext.registry[0][key] = json!(true);
    }
    run(&m, &ext, &view(), &down);
    ext.registry[0]["inputSchema"]["properties"]["n"]["maximum"] = json!(1);
    assert!(run(&m, &ext, &view(), &up).is_empty());
    ext.registry[0]["inputSchema"]["properties"]["n"]["maximum"] = json!(3);
    run(&m, &ext, &view(), &down);
    let events = run(&m, &ext, &view(), &up);
    let [Dispatch::Request(cmd)] = &events[..] else {
        panic!("Expected one action")
    };
    assert_eq!(cmd["op"], "execute_action");
    assert_eq!(cmd["id"], "user.pad");
    assert_eq!(cmd["arguments"], json!({"n":2}));
    assert_eq!(cmd["window"], "detached:mixer");
    assert_eq!(cmd["ui"], view());
    assert_eq!(cmd["revision"], 42);
    m.enabled = false;
    assert!(run(&m, &ext, &view(), &[[0x91, 64, 60], [0x81, 64, 80]]).is_empty());
}

#[test]
fn knob_samples_commit_only_the_last_base_value_and_cancel_on_interruption() {
    let mut g = Gestures::default();
    let start = Instant::now();
    let mut run = |ms, doc: &Document, page: MidiPage| {
        g.update(
            &[knob()],
            &Default::default(),
            &view(),
            doc,
            Some(page),
            start + Duration::from_millis(ms),
        )
    };
    assert!(run(0, &doc(), page(&[[0xb1, 7, 0], [0xb1, 7, 42]])).is_empty());
    assert!(run(300, &doc(), page(&[[0xb1, 7, 127]])).is_empty());
    assert!(run(649, &doc(), page(&[])).is_empty());
    let result = run(650, &doc(), page(&[]));
    let [Dispatch::Request(cmd)] = &result[..] else {
        panic!("Expected one edit")
    };
    assert_eq!(
        cmd,
        &json!({"op":"set_parameter","revision":42,"address":"track:keys:pan","value":-1.0})
    );
    assert!(run(1000, &doc(), page(&[])).is_empty());
    let start_knob = || page(&[[0xb1, 7, 64]]);
    for change in [
        "revision",
        "project",
        "track",
        "invalid",
        "disconnected",
        "reconnected",
        "panic",
    ] {
        let mut changed = doc();
        let mut end = page(&[]);
        match change {
            "revision" => changed.revision += 1,
            "project" => changed.project.as_mut().unwrap().id = "copy".into(),
            "track" => changed.project.as_mut().unwrap().tracks.clear(),
            "invalid" => changed.error = Some("Invalid source".into()),
            "disconnected" => end.streams.clear(),
            "reconnected" => {
                end.streams.insert(PORT.into(), 2);
            }
            _ => end = page(&[[0xb1, 120, 0]]),
        }
        assert!(run(1200, &doc(), start_knob()).is_empty());
        assert!(run(1550, &changed, end).is_empty(), "{change}");
        assert!(run(1600, &doc(), page(&[])).is_empty());
    }
}

#[test]
fn blocked_input_and_overflow_drop_all_release_and_edit_ownership() {
    let now = Instant::now();
    let mut m = action();
    if let Target::Action { edge, .. } = &mut m.target {
        *edge = Edge::Release;
    }
    let mappings = [m, knob()];
    let mut gestures = Gestures::default();
    let mut update = |context: &Value, data: MidiPage, ms| {
        gestures.update(
            &mappings,
            &Default::default(),
            context,
            &doc(),
            Some(data),
            now + Duration::from_millis(ms),
        )
    };
    for field in ["windowFocus", "textInputFocus", "terminalFocus"] {
        let mut blocked = view();
        blocked[field] = json!(field != "windowFocus");
        assert!(update(&view(), page(&[[0x91, 64, 100], [0xb1, 7, 0]]), 0).is_empty());
        assert!(update(&blocked, page(&[]), 100).is_empty());
        assert!(update(&view(), page(&[[0x91, 64, 0]]), 450).is_empty());
    }
    let mut events = vec![[0xb1, 7, 127]];
    for _ in 0..=velto_protocol::midi_learn::MAX_ACTIONS {
        events.extend([[0x91, 64, 100], [0x81, 64, 1]]);
    }
    assert!(matches!(
        update(&view(), page(&events), 0).as_slice(),
        [Dispatch::Overflow]
    ));
    assert!(update(&view(), page(&[]), 450).is_empty());
}

#[test]
fn simultaneous_knobs_form_a_single_revision_checked_transaction() {
    let now = Instant::now();
    let mut gain = knob();
    gain.id = "gain".into();
    gain.source.number = 8;
    gain.target = Target::Parameter {
        project: "demo".into(),
        address: "track:keys:gain".into(),
        low: -48.0,
        high: 0.0,
    };
    let mappings = [knob(), gain];
    let mut g = Gestures::default();
    let mut run = |data, ms| {
        g.update(
            &mappings,
            &Default::default(),
            &view(),
            &doc(),
            Some(data),
            now + Duration::from_millis(ms),
        )
    };
    assert!(run(page(&[[0xb1, 7, 0], [0xb1, 8, 127]]), 0).is_empty());
    assert!(run(page(&[[0xb1, 8, 0]]), 300).is_empty());
    assert!(run(page(&[]), 350).is_empty());
    let result = run(page(&[]), 650);
    let [Dispatch::Request(cmd)] = &result[..] else {
        panic!("Expected a transaction")
    };
    assert_eq!(
        cmd,
        &json!({"op":"transaction","revision":42,"edits":[
            {"op":"set_parameter","address":"track:keys:pan","value":1.0},
            {"op":"set_parameter","address":"track:keys:gain","value":-48.0}
        ]})
    );
}

#[test]
fn egui_learns_rebinds_disables_and_removes_a_saved_mapping() {
    let ctx = Context::default();
    let mut editor = Editor::default();
    let mut desktop = Desktop::default();
    let mut ports = Ports::default();
    ports.update(MidiPorts {
        enabled: true,
        ports: vec![MidiPort {
            id: PORT.into(),
            name: "Pads".into(),
            direction: Direction::Input,
            connected: true,
            targets: vec![],
        }],
        ..Default::default()
    });
    let click = |editor: &mut Editor, d: &mut Desktop, label: &str| {
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 740.))),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    editor.draw(
                        ui,
                        d,
                        &Default::default(),
                        doc().project.as_ref(),
                        &ports,
                        false,
                    )
                },
            );
            output.textures_delta.clear();
            output
        };
        for _ in 0..3 {
            let _ = frame(vec![]);
        }
        let output = frame(vec![]);
        let labels: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some((t.galley.text(), t.pos + t.galley.rect.center().to_vec2())),
                _ => None,
            })
            .collect();
        let pos = labels
            .iter()
            .rev()
            .find(|(text, _)| *text == label)
            .unwrap_or_else(|| panic!("Missing {label} in {labels:?}"))
            .1;
        for pressed in [true, false] {
            let _ = frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    };
    click(&mut editor, &mut desktop, "Learn control");
    assert!(editor.listening);
    editor.armed = true;
    let mut data = page(&[
        [0x91, 99, 90],
        [0x81, 64, 67],
        [0x91, 64, 0],
        [0xe1, 0, 64],
        [0x91, 64, 1],
    ]);
    data.events[0].stream = 99;
    editor.capture(&data, &desktop.midi_bindings);
    assert!(!editor.listening && desktop.midi_bindings.is_empty());
    click(&mut editor, &mut desktop, "Choose action");
    click(&mut editor, &mut desktop, "New project");
    click(&mut editor, &mut desktop, "Apply mapping");
    assert_eq!(desktop.midi_bindings.len(), 1);
    let first = desktop.midi_bindings[0].clone();
    assert_eq!(first.source, action().source);
    click(&mut editor, &mut desktop, "Edit");
    click(&mut editor, &mut desktop, "Relearn");
    editor.armed = true;
    editor.capture(&page(&[[0xb1, 7, 0]]), &desktop.midi_bindings);
    click(&mut editor, &mut desktop, "Apply mapping");
    assert_eq!(desktop.midi_bindings[0].source, knob().source);
    assert_eq!(desktop.midi_bindings[0].id, first.id);
    assert_eq!(desktop.midi_bindings[0].target, first.target);
    click(&mut editor, &mut desktop, "Edit");
    click(&mut editor, &mut desktop, "Track parameter");
    click(&mut editor, &mut desktop, "Keys · keys · Pan");
    click(&mut editor, &mut desktop, "Apply mapping");
    assert!(
        matches!(&desktop.midi_bindings[0].target, Target::Parameter {project,address,low,high} if project=="demo" && address=="track:keys:pan" && *low == -1. && *high == 1.)
    );
    click(&mut editor, &mut desktop, "Enabled");
    let mut restored = Desktop::load(json!(desktop)).unwrap();
    assert!(!restored.midi_bindings[0].enabled);
    click(&mut editor, &mut restored, "Remove");
    assert!(
        Desktop::load(json!(restored))
            .unwrap()
            .midi_bindings
            .is_empty()
    );
}

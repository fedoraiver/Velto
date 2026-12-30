//! Silent input tests. The recorder never connects to an engine.
use super::*;
use crate::{actions::Action, extensions::Extensions};
use egui::{Context, Event, Modifiers, RawInput};
use std::sync::mpsc::Receiver;

mod customization;
mod layers;
mod piano;
mod presets;

fn key(logical: Key, physical: Key, pressed: bool) -> Event {
    Event::Key {
        key: logical,
        physical_key: Some(physical),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}
fn press(k: Key) -> Event {
    key(k, k, true)
}
fn release(k: Key) -> Event {
    key(k, k, false)
}

struct Rig {
    desktop: Desktop,
    e: Extensions,
    view: Value,
    messages: Receiver<(u64, Instant, Value)>,
}
impl Rig {
    fn new(capacity: usize) -> Self {
        let (output, messages) = Output::recorder(capacity);
        let mut e = Extensions::default();
        e.keyboard.sender.output = Some(output);
        Self {
            desktop: Desktop::default(),
            e,
            messages,
            view: json!({"window":"main","panel":"piano","windowFocus":true,"textInputFocus":false,"terminalFocus":false,"playing":false,"notesSelected":false}),
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> (Option<Action>, Vec<Event>) {
        self.frame_at(0., events)
    }
    fn frame_at(&mut self, time: f64, events: Vec<Event>) -> (Option<Action>, Vec<Event>) {
        let mut out = (None, vec![]);
        let mut output = Context::default().run_ui(
            RawInput {
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                out.0 = self.e.shortcut(ui.ctx(), &self.desktop, &self.view);
                out.1 = ui.input(|i| i.events.clone());
            },
        );
        output.textures_delta.clear();
        out
    }
    fn read(&self) -> Value {
        self.messages.try_recv().unwrap().2
    }
    fn empty(&self) {
        assert!(self.messages.try_recv().is_err());
    }
    fn active(&self) -> &str {
        self.e
            .keyboard
            .windows
            .get(self.view["window"].as_str().unwrap())
            .and_then(|w| w.active(&self.desktop, &self.view))
            .map_or(BASE, |l| &l.id)
    }
    fn bind(&mut self, b: Value) {
        self.desktop.keys.push(serde_json::from_value(b).unwrap());
    }
}

#[test]
fn keyboard_layer_trace() {
    let mut r = Rig::new(8);
    r.frame(vec![press(Key::F8), press(Key::A)]);
    assert_eq!(r.active(), "piano");
    let first = r.read();
    r.frame(vec![press(Key::F9), press(Key::S)]);
    assert_eq!(r.active(), "drums");
    let second = r.read();
    r.frame(vec![release(Key::A)]);
    let off = r.read();
    assert_eq!(off["trigger_id"], first["trigger_id"]);
    assert_eq!(r.active(), "drums");
    r.frame(vec![release(Key::F9)]);
    assert_eq!(r.active(), "piano");
    r.frame(vec![release(Key::S), press(Key::A)]);
    let last = r.read();
    assert_eq!(last["trigger_id"], second["trigger_id"]);
    let held = r.read();
    assert_ne!(held["trigger_id"], first["trigger_id"]);
    r.empty();
    // Leave one key down so the engine test can exercise socket cleanup.
    println!(
        "VELTO_KEYBOARD_TRACE={}",
        json!([first, second, off, last, held])
    );
}

#[test]
fn piano_and_drums_release_the_original_physical_key_across_layers_and_octaves() {
    let mut r = Rig::new(32);
    r.frame(vec![
        press(Key::F8),
        key(Key::Q, Key::A, true),
        press(Key::X),
    ]);
    let a = r.read();
    assert_eq!(
        a,
        json!({"op":"midi_input","action":"note_on","source":"keyboard","window":"main",
        "trigger_id":"0-1","target":"selected_track","note":60,"velocity":100,"channel":1})
    );
    r.frame(vec![press(Key::F9), press(Key::S)]);
    let drum = r.read();
    assert_eq!(r.active(), "drums");
    assert_eq!(drum["note"], 37);
    assert_eq!(drum["channel"], 10);
    r.frame(vec![
        release(Key::F9),
        release(Key::A),
        release(Key::S),
        press(Key::A),
    ]);
    assert_eq!(r.active(), "piano");
    for event in [a, drum] {
        assert_eq!(
            r.read(),
            json!({"op":"midi_input","action":"note_off","source":"keyboard","window":"main","trigger_id":event["trigger_id"]})
        );
    }
    assert_eq!(r.read()["note"], 72);
    r.frame(vec![press(Key::F8), release(Key::A)]);
    assert_eq!(r.active(), BASE);
    assert_eq!(r.read()["trigger_id"], "0-3");
    r.empty();
}

#[test]
fn simultaneous_unisons_remain_distinct_and_repeat_is_ignored() {
    let mut r = Rig::new(12);
    r.bind(json!({"key":"a","command":"midi.note_on","args":{"note":60,"target":"lead","velocity":127,"channel":16}}));
    r.bind(json!({"key":"a","command":"midi.note_off","trigger":"release"}));
    r.bind(json!({"key":"s","command":"midi.note","trigger":"hold","args":{"note":60}}));
    r.frame(vec![press(Key::A), press(Key::S)]);
    r.frame(vec![press(Key::A), release(Key::A), release(Key::S)]);
    let (a, s) = (r.read(), r.read());
    assert_eq!(a["note"], s["note"]);
    assert_eq!(
        (
            a["target"].as_str(),
            a["velocity"].as_u64(),
            a["channel"].as_u64()
        ),
        (Some("lead"), Some(127), Some(16))
    );
    assert_ne!(a["trigger_id"], s["trigger_id"]);
    assert_eq!(r.read()["trigger_id"], a["trigger_id"]);
    assert_eq!(r.read()["trigger_id"], s["trigger_id"]);
    r.empty();
}

#[test]
fn stale_paired_release_does_not_stop_a_new_unison_after_panic_or_disconnect() {
    for disconnect in [false, true] {
        let mut r = Rig::new(12);
        r.bind(json!({"key":"a","command":"midi.note_on","args":{"note":60}}));
        r.bind(json!({"key":"a","command":"midi.note_off","trigger":"release"}));
        r.bind(json!({"key":"s","command":"midi.note","args":{"note":60}}));
        r.bind(json!({"key":"p","command":"midi.panic"}));
        r.frame(vec![press(Key::A)]);
        assert_eq!(r.read()["action"], "note_on");
        if disconnect {
            r.e.keyboard.sender.output.as_ref().unwrap().abort();
            assert!(r.read().is_null());
            r.e.keyboard.poll();
        } else {
            r.frame(vec![press(Key::P)]);
            assert_eq!(r.read()["action"], "panic");
        }
        r.frame(vec![press(Key::S), release(Key::A)]);
        let next = r.read();
        r.empty();
        r.frame(vec![release(Key::S)]);
        assert_eq!(r.read()["trigger_id"], next["trigger_id"]);
    }
}

#[test]
fn text_focus_blur_close_and_reset_do_not_leave_held_keys() {
    let mut r = Rig::new(32);
    for property in ["textInputFocus", "windowFocus", "terminalFocus"] {
        r.frame(vec![press(Key::F9), press(Key::A)]);
        assert_eq!(r.read()["action"], "note_on");
        r.view[property] = json!(property != "windowFocus");
        r.frame(vec![press(Key::A)]);
        assert_eq!(
            r.read(),
            json!({"op":"midi_input","action":"panic","source":"keyboard","window":"main"})
        );
        assert_eq!(r.active(), BASE);
        r.view[property] = json!(property == "windowFocus");
        r.frame(vec![release(Key::A), release(Key::F9)]);
        r.empty();
    }
    r.frame(vec![press(Key::F8), press(Key::A)]);
    let a = r.read();
    r.view["window"] = json!("detached:piano");
    r.frame(vec![release(Key::A), press(Key::F9), press(Key::A)]);
    assert_eq!(r.read()["window"], "detached:piano");
    r.e.keyboard.retain_windows(&r.desktop);
    assert_eq!(r.read()["window"], "detached:piano");
    r.view["window"] = json!("main");
    r.frame(vec![release(Key::A), press(Key::Escape)]);
    assert_eq!(r.read()["trigger_id"], a["trigger_id"]);
    assert_eq!(r.active(), BASE);
    r.empty();
}

#[test]
fn inheritance_conditions_priorities_and_escape_survive_blocking_layers() {
    let mut r = Rig::new(12);
    r.desktop.layers[1].extends = Some("piano".into());
    r.desktop.layers[0].extends = Some("drums".into());
    assert!(Desktop::load(json!(r.desktop)).is_err());
    r.desktop.layers[0].extends = None;
    r.desktop.layers[1].when = "!playing".into();
    r.desktop.layers[0].bindings.push(
        serde_json::from_value(json!({"key":"y","command":"velto.stop","priority":9})).unwrap(),
    );
    r.desktop.layers[0].bindings.push(
        serde_json::from_value(
            json!({"key":"y","command":"velto.play","priority":10,"enabled":false}),
        )
        .unwrap(),
    );
    assert_eq!(
        r.frame(vec![press(Key::F9), press(Key::Y)]).0,
        Some(Action::Stop)
    );
    r.view["playing"] = json!(true);
    assert_eq!(r.active(), BASE);
    r.view["playing"] = json!(false);
    r.desktop.layers[1].fallback = Fallback::Passthrough;
    assert!(!r.frame(vec![press(Key::Y)]).1.is_empty());
    r.desktop.layers[1].fallback = Fallback::Block;
    assert!(r.frame(vec![press(Key::Y)]).1.is_empty());
    r.frame(vec![press(Key::Escape)]);
    assert_eq!(r.active(), BASE);
}

#[test]
fn release_binding_uses_down_context_and_cannot_override_script_permissions() {
    let mut r = Rig::new(10);
    r.e.registry
        .push(json!({"kind":"script","id":"user.test","when":"!playing"}));
    r.bind(json!({"key":"r","command":"user.test","trigger":"release","args":{"amount":5}}));
    r.frame(vec![press(Key::R), press(Key::F8), release(Key::R)]);
    assert_eq!(
        r.e.pending.take().unwrap(),
        json!({"id":"user.test","arguments":{"amount":5}})
    );
    r.frame(vec![press(Key::R)]);
    r.view["playing"] = json!(true);
    r.frame(vec![release(Key::R)]);
    assert!(r.e.pending.is_none());
    r.frame(vec![press(Key::R)]);
    r.view["playing"] = json!(false);
    r.frame(vec![release(Key::R)]);
    assert!(r.e.pending.is_none());
}

#[test]
fn layer_stack_restores_only_the_held_entry_and_cycles_through_default() {
    let mut r = Rig::new(8);
    for (key, command, layer) in [
        ("f1", "layer.activate", "piano"),
        ("f2", "layer.push", "drums"),
        ("f3", "layer.pop", ""),
        ("f4", "layer.next", ""),
        ("f5", "layer.previous", ""),
        ("f6", "layer.reset", ""),
    ] {
        r.bind(json!({"key":key,"command":command,"args":{"layer":layer}}));
    }
    for (event, expected) in [
        (press(Key::F1), "piano"),
        (press(Key::F2), "drums"),
        (press(Key::F3), "piano"),
        (press(Key::F9), "drums"),
        (press(Key::F2), "drums"),
        (release(Key::F9), "drums"),
        (press(Key::F3), "piano"),
        (press(Key::F4), "drums"),
        (press(Key::F4), BASE),
        (press(Key::F5), "drums"),
        (press(Key::F6), BASE),
    ] {
        r.frame(vec![event]);
        assert_eq!(r.active(), expected);
    }
    r.empty();
}

#[test]
fn pitch_velocity_channel_and_target_apply_only_to_future_notes_in_this_window() {
    let mut r = Rig::new(16);
    for (key, command, args) in [
        ("f1", "midi.transpose", json!({"value":3})),
        ("f2", "midi.velocity", json!({"delta":50})),
        ("f3", "midi.channel", json!({"value":14})),
        ("f4", "midi.target", json!({"target":"lead"})),
        ("f5", "midi.note_off", json!({"note":60})),
        ("f6", "midi.octave", json!({"value":10})),
    ] {
        r.bind(json!({"key":key,"command":command,"args":args}));
    }
    r.frame(vec![
        press(Key::F8),
        press(Key::S),
        press(Key::F1),
        press(Key::F2),
        press(Key::F3),
        press(Key::F4),
        press(Key::A),
    ]);
    let (original, changed) = (r.read(), r.read());
    assert_eq!(original["note"], 62);
    assert_eq!(changed["note"], 63);
    assert_eq!(changed["velocity"], 127);
    assert_eq!(changed["channel"], 14);
    assert_eq!(changed["target"], "lead");
    r.frame(vec![
        press(Key::F5),
        release(Key::A),
        press(Key::F6),
        press(Key::A),
        release(Key::S),
    ]);
    assert_eq!(r.read()["trigger_id"], changed["trigger_id"]);
    assert_eq!(r.read()["trigger_id"], original["trigger_id"]);
    r.empty();
    r.view["window"] = json!("detached:piano");
    r.frame(vec![press(Key::F8), press(Key::A)]);
    assert_eq!(r.read()["note"], 60);
}

#[test]
fn overflow_and_reload_invalidate_previous_connection_ownership() {
    let mut r = Rig::new(1);
    r.frame(vec![press(Key::F8), press(Key::A), release(Key::A)]);
    assert!(r.e.keyboard.error().is_some());
    let (old, _, _) = r.messages.try_recv().unwrap();
    r.frame(vec![press(Key::S)]);
    let (current, _, on) = r.messages.try_recv().unwrap();
    assert_ne!(old, current);
    assert_eq!(on["action"], "note_on");
    r.e.keyboard.reload();
    assert_ne!(
        current,
        r.e.keyboard.sender.output.as_ref().unwrap().epoch()
    );
    r.messages
        .try_iter()
        .for_each(|(_, _, message)| assert!(message.is_null()));
    r.frame(vec![release(Key::S)]);
    r.empty();
    assert_eq!(r.active(), BASE);
}

#[test]
fn keyboard_control_trace() {
    let mut r = Rig::new(24);
    for (key, command, args) in [
        ("a", "midi.chord", json!({"notes":[60,64,67]})),
        ("s", "midi.sustain", json!({})),
        (
            "d",
            "midi.cc",
            json!({"controller":11,"value":127,"release_value":35}),
        ),
        ("f", "midi.program_change", json!({"program":2})),
        ("g", "midi.pitch_bend", json!({"value":-8192})),
        ("h", "midi.aftertouch", json!({"value":64})),
        (
            "q",
            "midi.target",
            json!({"targets":["selected_track","pad"]}),
        ),
        ("w", "midi.transpose", json!({"delta":12})),
    ] {
        r.bind(json!({"key":key,"command":command,"args":args,"trigger":"hold"}));
    }
    r.frame(vec![
        press(Key::Q),
        press(Key::W),
        press(Key::F),
        release(Key::F),
        press(Key::S),
        press(Key::A),
        press(Key::D),
        press(Key::G),
        press(Key::H),
    ]);
    r.frame(vec![
        press(Key::A),
        press(Key::F9),
        release(Key::A),
        release(Key::G),
        release(Key::H),
        release(Key::D),
        release(Key::S),
        release(Key::F9),
        press(Key::S),
        press(Key::A),
    ]);
    let trace: Vec<_> = r.messages.try_iter().map(|(_, _, packet)| packet).collect();
    assert_eq!(trace.len(), 13);
    for (packet, action) in trace.iter().zip([
        "program_change",
        "sustain",
        "chord",
        "cc",
        "pitch_bend",
        "aftertouch",
    ]) {
        assert_eq!(packet["action"], action);
        assert_eq!(packet["targets"], json!(["selected_track", "pad"]));
        assert!(packet.get("target").is_none());
        assert_eq!(packet["channel"], 1);
    }
    assert_eq!(trace[2]["notes"], json!([72, 76, 79]));
    assert_eq!(trace[3]["release_value"], 35);
    for (release, press) in [(6, 2), (7, 4), (8, 5), (9, 3), (10, 1)] {
        assert_eq!(trace[release]["action"], "note_off");
        assert_eq!(trace[release]["trigger_id"], trace[press]["trigger_id"]);
        assert!(trace[release].get("targets").is_none());
    }
    assert!(r.e.pending.is_none());
    println!("VELTO_CONTROL_TRACE={}", json!(trace));
}

#[test]
fn layer_routes_per_key_overrides_and_latched_controls_clear_on_blur() {
    let mut r = Rig::new(16);
    let midi = json!({"targets":["keys","bass"],"channel":9,"velocity":75});
    r.desktop.layers[0].midi = serde_json::from_value(midi).unwrap();
    let mut saved = json!(r.desktop);
    r.desktop = Desktop::load(saved.clone()).unwrap();
    saved["layers"][0]["midi"]["target"] = json!("keys");
    assert!(Desktop::load(saved).is_err());
    r.bind(json!({"key":"f1","command":"midi.cc","args":{"controller":64,"value":127,"target":"bass"}}));
    r.bind(json!({"key":"f2","command":"midi.chord","args":{"notes":[60,69],"velocity":66,"channel":3}}));
    r.frame(vec![
        press(Key::F8),
        press(Key::F2),
        press(Key::F1),
        release(Key::F1),
        release(Key::F2),
    ]);
    let (chord, control, off) = (r.read(), r.read(), r.read());
    assert_eq!(chord["targets"], json!(["keys", "bass"]));
    assert_eq!(chord["channel"], 3);
    assert_eq!(chord["velocity"], 66);
    assert_eq!(control["channel"], 9);
    assert_eq!(control["target"], "bass");
    assert!(control.get("targets").is_none());
    assert_eq!(off["trigger_id"], chord["trigger_id"]);
    r.empty();
    r.frame(vec![Event::WindowFocused(false)]);
    assert_eq!(r.read()["action"], "panic");
    r.frame(vec![Event::WindowFocused(false)]);
    r.empty();
}

#[test]
fn invalid_bindings_and_out_of_range_chords_never_send_partial_presses() {
    for (command, args) in [
        ("midi.chord", json!({"notes":[1,"2"]})),
        ("midi.chord", json!({"notes":[1,1]})),
        ("midi.chord", json!({"notes":[60,60.5]})),
        (
            "midi.cc",
            json!({"controller":1,"value":1,"release_value":-1}),
        ),
        (
            "midi.cc",
            json!({"controller":7,"value":2,"source":"other"}),
        ),
        ("midi.target", json!({"targets":[]})),
        ("midi.pitch_bend", json!({"value":8192})),
        ("midi.aftertouch", json!({"value":0,"trigger_id":"x"})),
        ("midi.sustain", json!({"window":"other"})),
        (
            "midi.program_change",
            json!({"program":1,"target":"keys","targets":["pad"]}),
        ),
    ] {
        let binding =
            serde_json::from_value(json!({"command":command,"key":"a","args":args})).unwrap();
        assert!(check_binding(&binding).is_err(), "{command}");
    }
    let mut r = Rig::new(8);
    r.bind(json!({"key":"q","command":"midi.chord","args":{"notes":[60,127]}}));
    r.bind(json!({"key":"q","command":"midi.note_off","trigger":"release"}));
    r.frame(vec![
        press(Key::F8),
        press(Key::X),
        press(Key::A),
        press(Key::Q),
        release(Key::Q),
    ]);
    assert_eq!(r.read()["note"], 72);
    r.empty();
}

#[test]
fn shared_key_names_match_desktop_events() {
    for &key in Key::ALL {
        let parsed = model::normalize(key.name());
        if crate::actions::is_modifier(key) {
            assert!(parsed.is_err());
        } else {
            assert_eq!(parsed.unwrap(), crate::actions::chord(key, Modifiers::NONE));
        }
    }
}

#[test]
fn desktop_applies_only_matching_window_requests_at_the_current_revision() {
    let mut studio = crate::Studio {
        doc: Some(Box::new(velto_protocol::Document {
            revision: 7,
            file: "example.velto".into(),
            source: String::new(),
            project: None,
            error: None,
        })),
        views: vec![json!({"window":"main"}), json!({"window":"detached:mixer"})],
        ..Default::default()
    };
    let event = |window: &str, revision: u64, layer: &str| {
        json!({"topic":"ui","data":{
            "id":"keyboard.activate_layer","revision":revision,"window":window,"arguments":{"layer":layer}
        }})
    };
    studio.automation(
        &Default::default(),
        json!({"events":[
            event("detached:mixer",7,"drums"), event("main",6,"piano"),event("closed",7,"drums"),
            {"topic":"action","data":{"id":"keyboard.activate_layer","state":"completed"}}
        ]}),
    );
    let window = |id: &str| {
        studio
            .extensions
            .keyboard
            .snapshot(&studio.desktop, &json!({"window":id}))
    };
    assert_eq!(window("main")["active_layer"], BASE);
    assert_eq!(window("closed")["active_layer"], BASE);
    assert_eq!(window("detached:mixer")["active_layer"], "drums");
}

#[test]
fn script_activation_is_local_and_preserves_original_release() {
    let mut r = Rig::new(8);
    r.e.activate_layer(&r.desktop, "main", "piano");
    r.frame(vec![press(Key::A), press(Key::X)]);
    let start = r.read();
    let state = r.e.keyboard.snapshot(&r.desktop, &r.view);
    assert_eq!(state["active_layer"], "piano");
    assert_eq!(state["midi"]["octave"], 1);
    r.e.activate_layer(&r.desktop, "detached:mixer", "drums");
    let other = json!({"window":"detached:mixer"});
    let state = r.e.keyboard.snapshot(&r.desktop, &other);
    assert_eq!(state["stack"], json!(["drums"]));
    assert_eq!(state["midi"]["channel"], 10);
    assert_eq!(r.active(), "piano");
    r.e.activate_layer(&r.desktop, "main", "default");
    r.frame(vec![release(Key::A)]);
    let off = r.read();
    assert_eq!(off["action"], "note_off");
    assert_eq!(off["trigger_id"], start["trigger_id"]);
    assert_eq!(r.active(), BASE);
    assert_eq!(
        r.e.keyboard.snapshot(&r.desktop, &other)["active_layer"],
        "drums"
    );
    r.empty();
}

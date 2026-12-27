use super::*;
use crate::keyboard::mapping::{Layout, Mapping, Scale};

fn dual(r: &mut Rig, interrupt: bool) {
    r.bind(json!({"key":"space","command":"velto.play",
        "tap_hold":{"layer":"piano","threshold_ms":250,"on_other_key":interrupt}}));
}

#[test]
fn scale_layouts_follow_intervals_and_stop_at_the_midi_limit() {
    let mut mapping = Mapping {
        scale: Scale::Major,
        root: 2,
        octave: 3,
        layout: Layout::HomeRow,
        ..Default::default()
    };
    let notes = |m: &Mapping| {
        m.bindings()
            .into_iter()
            .map(|b| (b.key, b.args["note"].as_u64().unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        notes(&mapping),
        "asdfghjkl"
            .chars()
            .map(|k| k.to_string())
            .zip([50, 52, 54, 55, 57, 59, 61, 62, 64])
            .collect::<Vec<_>>()
    );
    mapping.layout = Layout::Rows;
    for scale in Scale::ALL {
        mapping.scale = scale;
        let keys = notes(&mapping);
        assert_eq!(keys.len(), 29);
        assert!(keys.windows(2).all(|w| w[0].1 < w[1].1));
        assert!(keys.iter().any(|(_, pitch)| *pitch == 62));
    }
    mapping.octave = 9;
    mapping.root = 7;
    assert_eq!(notes(&mapping), [("a".to_string(), 127)]);
    mapping.root = 8;
    assert!(mapping.validate().is_err());
}

#[test]
fn scale_overrides_follow_conditions_chords_and_the_original_physical_release() {
    let mut r = Rig::new(16);
    let layer = &mut r.desktop.layers[0];
    layer.mapping = Some(
        serde_json::from_value(json!({
            "scale":"minor_pentatonic","root":9,"octave":3,"layout":"custom","keys":"S A D F G H"
        }))
        .unwrap(),
    );
    for binding in [
        json!({"key":"a","physical":true,"command":"midi.note","args":{"note":99},"when":"notesSelected","priority":-3}),
        json!({"key":"s d","physical":true,"command":"velto.stop"}),
    ] {
        layer
            .bindings
            .push(serde_json::from_value(binding).unwrap());
    }
    r.desktop = Desktop::load(json!(r.desktop)).unwrap();
    r.frame(vec![
        press(Key::F8),
        key(Key::Q, Key::A, true),
        press(Key::X),
    ]);
    let original = r.read();
    assert_eq!(original["note"], 60);
    r.view["notesSelected"] = json!(true);
    r.frame(vec![release(Key::A), key(Key::Q, Key::A, true)]);
    assert_eq!(r.read()["trigger_id"], original["trigger_id"]);
    assert_eq!(r.read()["note"], 111);
    r.frame(vec![release(Key::A), press(Key::S)]);
    assert_eq!(r.read()["action"], "note_off");
    assert_eq!(r.frame(vec![press(Key::D)]).0, Some(Action::Stop));
    r.empty();
    r.desktop.layers[0].bindings.retain(|b| b.key != "a");
    r.frame(vec![press(Key::A)]);
    assert_eq!(r.read()["note"], 72);
}

#[test]
fn oneshot_covers_one_sequence_and_keeps_the_captured_note_owner() {
    let mut r = Rig::new(12);
    r.bind(json!({"key":"f7","command":"layer.oneshot","args":{"layer":"drums"}}));
    r.desktop.layers[1].bindings.push(
        serde_json::from_value(json!({
            "key":"q w","command":"midi.note","args":{"note":42}
        }))
        .unwrap(),
    );
    r.frame(vec![
        press(Key::F8),
        press(Key::F7),
        release(Key::F7),
        press(Key::ControlLeft),
    ]);
    assert_eq!(r.active(), "drums");
    r.frame(vec![press(Key::Q), release(Key::Q)]);
    assert_eq!(r.e.waiting(), Some("q"));
    assert_eq!(r.active(), "drums");
    r.frame(vec![press(Key::W), press(Key::A)]);
    let (drum, piano) = (r.read(), r.read());
    assert_eq!((&drum["channel"], &drum["note"]), (&json!(10), &json!(42)));
    assert_eq!(piano["note"], 60);
    assert_eq!(r.active(), "piano");
    r.frame(vec![release(Key::W), release(Key::A)]);
    assert_eq!(r.read()["trigger_id"], drum["trigger_id"]);
    assert_eq!(r.read()["trigger_id"], piano["trigger_id"]);
    r.empty();
}

#[test]
fn oneshot_keeps_its_channel_for_deferred_notes_and_can_rearm() {
    let mut r = Rig::new(6);
    r.bind(json!({"key":"f7","command":"layer.oneshot","args":{"layer":"drums"}}));
    for binding in [
        json!({"key":"q","command":"midi.note","args":{"note":41},"trigger":"release"}),
        json!({"key":"w","command":"midi.note","args":{"note":42},"tap_hold":{"layer":"piano"}}),
    ] {
        r.desktop.layers[1]
            .bindings
            .push(serde_json::from_value(binding).unwrap());
    }
    for k in [Key::Q, Key::W] {
        r.frame(vec![press(Key::F7), press(Key::F7), press(k)]);
        assert_eq!(r.active(), BASE);
        r.empty();
        r.frame(vec![release(k)]);
        assert_eq!(r.read()["channel"], 10);
    }
    r.empty();
}

#[test]
fn oneshot_misses_cancellation_and_timeouts_restore_the_previous_layer() {
    let mut r = Rig::new(4);
    r.bind(json!({"key":"f7","command":"layer.oneshot","args":{"layer":"drums"}}));
    let drums = &mut r.desktop.layers[1];
    drums.fallback = Fallback::Block;
    drums
        .bindings
        .push(serde_json::from_value(json!({"key":"q w","command":"velto.stop"})).unwrap());
    r.frame(vec![press(Key::F8)]);
    for event in [Key::F12, Key::Escape] {
        r.frame(vec![press(Key::F7), press(Key::Q), press(event)]);
        assert_eq!(r.active(), "piano");
        assert!(r.e.waiting().is_none());
    }
    assert!(r.frame(vec![press(Key::F7), press(Key::F12)]).1.is_empty());
    assert_eq!(r.active(), "piano");
    r.frame(vec![press(Key::F7), press(Key::Q)]);
    r.frame_at(2., vec![]);
    assert_eq!(r.active(), "piano");
    r.frame(vec![press(Key::F7)]);
    r.e.keyboard.suspend("main");
    assert_eq!(r.active(), "piano");
    r.frame(vec![press(Key::F7), press(Key::Escape)]);
    assert_eq!(r.active(), BASE);
    r.empty();
}

#[test]
fn tap_hold_deadline_decides_once_without_another_event() {
    let mut r = Rig::new(8);
    dual(&mut r, true);
    assert_eq!(r.frame(vec![press(Key::Space), press(Key::Space)]).0, None);
    assert_eq!(
        r.e.keyboard.next_hold("main", 0.),
        Some(Duration::from_millis(250))
    );
    assert_eq!(
        r.frame_at(0.249, vec![release(Key::Space)]).0,
        Some(Action::Play)
    );
    assert_eq!(r.frame_at(0.250, vec![release(Key::Space)]).0, None);
    r.frame_at(1., vec![press(Key::Space)]);
    r.frame_at(1.25, vec![]);
    assert_eq!(r.active(), "piano");
    assert_eq!(r.e.keyboard.next_hold("main", 1.25), None);
    assert_eq!(r.frame_at(2., vec![release(Key::Space)]).0, None);
    assert_eq!(r.active(), BASE);
    r.frame_at(3., vec![press(Key::Space)]);
    assert_eq!(r.frame_at(3.25, vec![release(Key::Space)]).0, None);
    assert_eq!(r.active(), BASE);
    r.empty();
}

#[test]
fn tap_hold_interrupts_before_lookup_and_can_wait_for_the_threshold_instead() {
    let mut r = Rig::new(8);
    dual(&mut r, true);
    assert_eq!(
        r.frame(vec![
            press(Key::Space),
            press(Key::ShiftLeft),
            release(Key::Space)
        ])
        .0,
        Some(Action::Play)
    );
    let action = r
        .frame(vec![press(Key::Space), press(Key::A), release(Key::Space)])
        .0;
    assert_eq!(action, None);
    assert_eq!(r.active(), BASE);
    let on = r.read();
    assert_eq!(on["note"], 60);
    r.frame(vec![release(Key::A)]);
    assert_eq!(r.read()["trigger_id"], on["trigger_id"]);
    dual(&mut r, false);
    assert_eq!(
        r.frame(vec![press(Key::Space), press(Key::A), release(Key::Space)])
            .0,
        Some(Action::Play)
    );
    r.empty();
}

#[test]
fn tap_hold_checks_conditions_and_installed_permissions_at_release() {
    let mut r = Rig::new(4);
    r.e.registry
        .push(json!({"id":"user.test","kind":"script","when":"!playing"}));
    r.bind(
        json!({"key":"q w","command":"user.test","when":"!notesSelected",
        "tap_hold":{"layer":"drums"},"args":{"amount":2}}),
    );
    for flag in ["playing", "notesSelected"] {
        r.frame(vec![press(Key::Q), press(Key::W)]);
        r.view[flag] = json!(true);
        r.frame(vec![release(Key::W)]);
        assert!(r.e.pending.is_none());
        r.view[flag] = json!(false);
    }
    r.frame(vec![press(Key::Q), press(Key::W), release(Key::W)]);
    assert_eq!(
        r.e.pending.take(),
        Some(json!({"id":"user.test","arguments":{"amount":2}}))
    );
    r.e.registry.clear();
    r.frame(vec![press(Key::Q), press(Key::W), release(Key::W)]);
    assert!(r.e.pending.is_none());
    r.empty();
}

#[test]
fn pending_and_active_gestures_are_window_local_and_cancel_on_blur_or_escape() {
    let mut r = Rig::new(6);
    dual(&mut r, true);
    r.frame(vec![press(Key::Space)]);
    r.view["window"] = json!("detached:piano");
    r.frame_at(1., vec![press(Key::A), release(Key::Space)]);
    assert_eq!(r.active(), BASE);
    r.view["window"] = json!("main");
    assert_eq!(r.active(), BASE);
    r.frame_at(1., vec![]);
    assert_eq!(r.active(), "piano");
    r.view["textInputFocus"] = json!(true);
    r.frame_at(2., vec![]);
    assert_eq!(r.active(), BASE);
    r.view["textInputFocus"] = json!(false);
    for event in [Event::WindowFocused(false), press(Key::Escape)] {
        r.frame(vec![press(Key::Space)]);
        r.frame(vec![event]);
        assert_eq!(r.frame(vec![release(Key::Space)]).0, None);
        assert_eq!(r.active(), BASE);
    }
    r.empty();
}

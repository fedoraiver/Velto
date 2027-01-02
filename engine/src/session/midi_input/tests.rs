//! Input and ownership tests only. No audio device or rendering.
use super::*;
use crate::audio::live::POLYPHONY;

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    std::fs::write(&path, crate::package::sketch_source()).unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    s.audio = Some(Audio::input_only());
    (dir, s)
}

fn send(s: &mut Session, id: u64, request: Value) -> Value {
    serde_json::from_str(&s.dispatch_from(id, serde_json::from_value(request).unwrap(), "client"))
        .unwrap()
}

fn ok(s: &mut Session, id: u64, request: Value) -> Value {
    let result = send(s, id, request);
    assert_eq!(result["ok"], true, "{result}");
    result["result"].clone()
}

fn press(id: &str) -> Value {
    json!({"op":"midi_input","action":"note_on","source":"keyboard","window":"main",
        "trigger_id":id,"note":60,"velocity":100,"channel":16,"target":"selected_track"})
}

fn release(id: &str) -> Value {
    json!({"op":"midi_input","action":"note_off","source":"keyboard","window":"main","trigger_id":id})
}

fn count(s: &Session) -> usize {
    s.audio.as_ref().unwrap().live.len()
}

#[test]
fn selection_repeats_and_interleaved_unisons_keep_the_original_press() {
    let (_dir, mut s) = fixture();
    let beat = 1.23456789;
    ok(&mut s, 1, json!({"op":"seek","beat":beat}));
    let revision = s.doc.revision;
    let source = s.doc.source.clone();
    let first = ok(&mut s, 1, press("a"));
    assert_eq!(first["target"], "keys");
    ok(&mut s, 1, press("b"));
    ok(&mut s, 2, json!({"op":"select","track":"pad"}));
    let mut repeat = press("a");
    repeat["note"] = json!(72);
    repeat["channel"] = json!(1);
    let result = ok(&mut s, 1, repeat);
    assert_eq!(
        result,
        json!({"target":"keys","trigger_id":"a","note":60,"channel":16,"velocity":100,"repeated":true})
    );
    assert_eq!(ok(&mut s, 1, press("c"))["target"], "pad");
    let mut explicit = press("d");
    explicit["target"] = json!("bass");
    assert_eq!(ok(&mut s, 1, explicit)["target"], "bass");
    assert_eq!(count(&s), 4);
    for key in ["b", "a", "d", "c"] {
        assert_eq!(ok(&mut s, 1, release(key))["released"], 1);
        assert_eq!(ok(&mut s, 1, release(key))["released"], 0);
    }
    assert_eq!(count(&s), 0);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(s.read().unwrap(), source);
    assert!(!s.state.playing);
    assert_eq!(s.state.beat, beat);
}

#[test]
fn panic_is_scoped_by_socket_source_and_optional_window() {
    let (_dir, mut s) = fixture();
    for id in [11, 12] {
        for source in ["keyboard", "pads"] {
            for window in ["main", "floating"] {
                let mut on = press("a");
                on["source"] = json!(source);
                on["window"] = json!(window);
                ok(&mut s, id, on);
            }
        }
    }
    let panic = json!({"op":"midi_input","action":"panic","source":"keyboard"});
    let mut one = panic.clone();
    one["window"] = json!("main");
    assert_eq!(ok(&mut s, 11, one.clone())["released"], 1);
    assert_eq!(ok(&mut s, 11, one)["released"], 0);
    assert_eq!(ok(&mut s, 11, panic.clone())["released"], 1);
    assert_eq!(count(&s), 6);
    s.disconnect(11);
    assert_eq!(count(&s), 4);
    assert_eq!(ok(&mut s, 12, panic)["released"], 2);
    s.disconnect(12);
    assert_eq!(count(&s), 0);
}

#[test]
fn queue_pressure_reserves_every_release_including_disconnect() {
    let (_dir, mut s) = fixture();
    for i in 0..POLYPHONY {
        ok(&mut s, 1, press(&i.to_string()));
    }
    assert_eq!(send(&mut s, 2, press("limit"))["code"], "busy");
    assert_eq!(ok(&mut s, 1, release("0"))["released"], 1);
    ok(&mut s, 2, press("other"));
    s.disconnect(1);
    assert_eq!(count(&s), 1);
    for _ in 0..256 {
        let reply = send(&mut s, 1, press("a"));
        if reply["code"] == "busy" {
            assert_eq!(count(&s), 1);
            assert_eq!(ok(&mut s, 2, press("other"))["repeated"], true);
            s.disconnect(2);
            assert_eq!(count(&s), 0);
            return;
        }
        assert_eq!(ok(&mut s, 1, release("a"))["released"], 1);
    }
    panic!("An unconsumed input queue should have filled");
}

#[test]
fn invalid_input_never_acquires_a_voice_or_impersonates_a_peer() {
    let (_dir, mut s) = fixture();
    for (field, bad) in [
        ("channel", json!(0)),
        ("channel", json!(17)),
        ("velocity", json!(0)),
        ("velocity", json!(128)),
        ("note", json!(128)),
        ("note", Value::Null),
        ("window", json!(" ")),
        ("trigger_id", json!("")),
        ("target", json!("missing")),
        ("source", json!("x".repeat(129))),
    ] {
        let mut request = press("a");
        request[field] = bad;
        assert_eq!(send(&mut s, 1, request)["code"], "invalid", "{field}");
    }
    for (field, bad) in [
        ("trigger_id", json!(42)),
        ("connection", json!(2)),
        ("action", json!("control_change")),
    ] {
        let mut request = press("a");
        request[field] = bad;
        assert!(serde_json::from_value::<crate::api::Command>(request).is_err());
    }
    assert_eq!(count(&s), 0);
    s.audio = None;
    assert_eq!(ok(&mut s, 1, release("a"))["released"], 0);
    assert_eq!(
        ok(
            &mut s,
            1,
            json!({"op":"midi_input","action":"panic","source":"keyboard"})
        )["released"],
        0
    );
    assert!(s.audio.is_none());
}

#[test]
fn registry_actions_share_the_socket_and_cannot_override_their_handler() {
    let (_dir, mut s) = fixture();
    let manifest = ok(&mut s, 1, json!({"op":"describe"}));
    let tools = manifest["tools"].as_array().unwrap();
    let schema = &tools.iter().find(|t| t["name"] == "midi_input").unwrap()["inputSchema"];
    assert_eq!(
        schema["properties"]["action"]["enum"],
        json!([
            "note_on",
            "note_off",
            "panic",
            "chord",
            "cc",
            "program_change",
            "pitch_bend",
            "aftertouch",
            "sustain"
        ])
    );
    for action in [
        "midi.note",
        "midi.note_on",
        "midi.note_off",
        "midi.panic",
        "midi.chord",
        "midi.cc",
        "midi.program_change",
        "midi.pitch_bend",
        "midi.aftertouch",
        "midi.sustain",
    ] {
        let info = ok(
            &mut s,
            1,
            json!({"op":"describe_action","id":action,"origin":"mcp"}),
        );
        assert_eq!(info["handler"], "midi_input");
        assert_eq!(info["undo"], "session");
        assert_eq!(info["permissions"], json!(["transport.write"]));
        if !matches!(action, "midi.note" | "midi.note_off" | "midi.panic") {
            let schema = &info["inputSchema"];
            assert_eq!(
                schema["oneOf"],
                json!([{"required":["target"]},{"required":["targets"]}])
            );
            assert!(schema["properties"].get("action").is_none());
            assert_eq!(
                schema["properties"].get("notes").is_some(),
                action == "midi.chord"
            );
            assert_eq!(
                schema["properties"].get("release_value").is_some(),
                action == "midi.cc"
            );
        }
    }
    let mut args = press("held");
    args.as_object_mut().unwrap().remove("op");
    args.as_object_mut().unwrap().remove("action");
    let on = json!({"op":"execute_action","id":"midi.note","arguments":args,"origin":"mcp"});
    assert_eq!(ok(&mut s, 1, on)["target"], "keys");
    assert_eq!(ok(&mut s, 2, release("held"))["released"], 0);
    assert_eq!(ok(&mut s, 1, release("held"))["released"], 1);
    let override_action = json!({"op":"execute_action","id":"midi.note_on","arguments":{"source":"keyboard","action":"panic"}});
    assert_eq!(send(&mut s, 1, override_action)["code"], "invalid");
}

#[test]
fn reload_rebinds_by_track_id_and_releases_removed_targets() {
    let (_dir, mut s) = fixture();
    ok(&mut s, 1, press("a"));
    let mut b = press("b");
    b["target"] = json!("pad");
    ok(&mut s, 2, b);
    let mut project = s.project().unwrap().clone();
    project.tracks.reverse();
    s.install(project);
    assert_eq!(ok(&mut s, 1, press("a"))["repeated"], true);
    s.external(Ok(s
        .doc
        .source
        .replace("track keys ", "track replacement ")));
    assert!(s.doc.error.is_none());
    assert_eq!(count(&s), 1);
    assert_eq!(ok(&mut s, 1, release("a"))["released"], 0);
    assert_eq!(ok(&mut s, 2, release("b"))["released"], 1);
}

fn performance(action: &str, id: &str, args: Value) -> Value {
    let mut message = json!({"op":"midi_input","action":action,"source":"keyboard","window":"main",
        "trigger_id":id,"channel":16,"targets":["selected_track","pad"]});
    message
        .as_object_mut()
        .unwrap()
        .extend(args.as_object().unwrap().clone());
    message
}

#[test]
fn one_chord_owns_every_pitch_and_route_even_after_selection_and_reload() {
    let (_dir, mut s) = fixture();
    let chord = performance("chord", "a", json!({"notes":[67,60,64],"velocity":99}));
    let mut first = ok(&mut s, 1, chord.clone());
    assert_eq!(first["targets"], json!(["keys", "pad"]));
    assert_eq!(first["notes"], json!([67, 60, 64]));
    assert_eq!(count(&s), 6);
    ok(&mut s, 2, json!({"op":"select","track":"bass"}));
    first["repeated"] = json!(true);
    assert_eq!(ok(&mut s, 1, chord.clone()), first);
    ok(&mut s, 2, chord.clone());
    assert_eq!(count(&s), 12);
    let mut project = s.project().unwrap().clone();
    project.tracks.retain(|track| track.id != "pad");
    s.install(project);
    assert_eq!(ok(&mut s, 1, chord)["targets"], json!(["keys"]));
    assert_eq!(ok(&mut s, 1, release("a"))["released"], 3);
    assert_eq!(ok(&mut s, 1, release("a"))["released"], 0);
    assert_eq!(count(&s), 3);
    s.disconnect(2);
    assert_eq!(count(&s), 0);
}

#[test]
fn invalid_payloads_and_unresolved_targets_leave_the_whole_batch_untouched() {
    let (_dir, mut s) = fixture();
    s.audio = None;
    for (action, args) in [
        ("chord", json!({"notes":[],"velocity":100})),
        ("chord", json!({"notes":[60,60],"velocity":100})),
        ("chord", json!({"notes":[60,128],"velocity":100})),
        ("chord", json!({"notes":[60],"velocity":100,"note":60})),
        (
            "chord",
            json!({"notes":(0..33).collect::<Vec<_>>(),"velocity":100}),
        ),
        ("cc", json!({"controller":128,"value":0})),
        ("cc", json!({"controller":7,"value":0,"release_value":128})),
        ("cc", json!({"controller":7,"value":-1})),
        ("cc", json!({"controller":7})),
        ("pitch_bend", json!({"value":8192})),
        ("pitch_bend", json!({"value":-8193})),
        ("aftertouch", json!({"value":128})),
        ("program_change", json!({"program":128})),
        ("sustain", json!({"controller":64})),
        ("sustain", json!({"target":"keys"})),
        ("sustain", json!({"targets":[]})),
        ("sustain", json!({"targets":["keys","selected_track"]})),
        ("sustain", json!({"targets":["keys","missing"]})),
        ("sustain", json!({"targets":["keys","keys"]})),
        ("note_off", json!({})),
    ] {
        let request = performance(action, "a", args);
        assert_eq!(
            send(&mut s, 1, request.clone())["code"],
            "invalid",
            "{request}"
        );
    }
    assert!(s.audio.is_none());
    assert_eq!(s.live_input().controls().count(), 0);
}

#[test]
fn control_actions_share_socket_ownership_and_need_no_device_or_project_edits() {
    let (_dir, mut s) = fixture();
    s.audio = None;
    let revision = s.doc.revision;
    for (action, args, held) in [
        (
            "cc",
            json!({"controller":11,"value":5,"release_value":96}),
            true,
        ),
        ("cc", json!({"controller":77,"value":127}), false),
        ("program_change", json!({"program":127}), false),
        ("pitch_bend", json!({"value":-8192}), true),
        ("aftertouch", json!({"value":127}), true),
        ("sustain", json!({}), true),
    ] {
        let mut arguments = performance(action, action, args);
        for field in ["op", "action", "window"] {
            arguments.as_object_mut().unwrap().remove(field);
        }
        let command = json!({"op":"execute_action","id":format!("midi.{action}"),"window":"main","arguments":arguments,"origin":"mcp"});
        assert_eq!(ok(&mut s, 1, command.clone())["repeated"], false);
        assert_eq!(ok(&mut s, 1, command.clone())["repeated"], held);
        assert_eq!(ok(&mut s, 2, release(action))["released"], 0);
        assert_eq!(
            ok(&mut s, 1, release(action))["released"],
            if held { 2 } else { 0 }
        );
        let mut spoof = command;
        spoof["arguments"]["action"] = json!("panic");
        assert_eq!(send(&mut s, 1, spoof)["code"], "invalid");
    }
    assert_eq!(s.live_input().controls().count(), 6);
    assert_eq!(
        s.live_input()
            .controls()
            .filter(|m| m.controller == Some(11) && m.value == Some(96))
            .count(),
        2
    );
    let detached = serde_json::from_value(performance("sustain", "other", json!({}))).unwrap();
    assert_eq!(s.execute(detached).unwrap_err().0, "invalid");
    s.disconnect(1);
    assert_eq!(s.live_input().controls().count(), 0);
    assert!(s.audio.is_none());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(s.read().unwrap(), s.doc.source);
}

#[test]
fn pedal_defers_only_its_own_route_and_overlapping_pedals_release_independently() {
    let (_dir, mut s) = fixture();
    s.audio = None;
    ok(&mut s, 1, performance("sustain", "p", json!({})));
    ok(&mut s, 1, performance("sustain", "q", json!({})));
    let mut audio = Audio::input_only();
    audio.live.attach(&mut s.pending_midi);
    s.audio = Some(audio);
    for (connection, field, value) in [
        (2, "source", json!("keyboard")),
        (1, "channel", json!(15)),
        (1, "window", json!("second")),
        (1, "source", json!("pads")),
        (1, "target", json!("bass")),
    ] {
        let mut on = press("a");
        on[field] = value.clone();
        let mut off = release("a");
        if matches!(field, "source" | "window") {
            off[field] = value;
        }
        ok(&mut s, connection, on);
        ok(&mut s, connection, off);
        assert_eq!(count(&s), 0);
    }
    ok(
        &mut s,
        1,
        performance("chord", "a", json!({"notes":[60,64],"velocity":90})),
    );
    assert_eq!(ok(&mut s, 1, release("a"))["released"], 4);
    assert_eq!(ok(&mut s, 1, release("a"))["released"], 0);
    assert_eq!(count(&s), 4);
    ok(&mut s, 1, release("q"));
    assert_eq!(count(&s), 4);
    ok(&mut s, 1, release("p"));
    assert_eq!(count(&s), 0);
    let pedal = performance(
        "cc",
        "p",
        json!({"controller":64,"value":127,"release_value":0}),
    );
    ok(&mut s, 1, pedal);
    ok(&mut s, 1, press("a"));
    ok(&mut s, 1, release("a"));
    assert_eq!(count(&s), 1);
    ok(&mut s, 1, release("p"));
    assert_eq!(count(&s), 0);
}

#[test]
fn silence_scopes_chords_and_pedals_by_track_across_connections() {
    let (_dir, mut s) = fixture();
    let revision = s.doc.revision;
    let chord = performance("chord", "chord", json!({"notes":[60,64],"velocity":92}));
    ok(&mut s, 1, performance("sustain", "pedal", json!({})));
    ok(
        &mut s,
        2,
        performance("cc", "pedal", json!({"controller":64,"value":127})),
    );
    ok(
        &mut s,
        1,
        performance("cc", "volume", json!({"controller":7,"value":80})),
    );
    ok(
        &mut s,
        2,
        performance("pitch_bend", "bend", json!({"value":123})),
    );
    for owner in [1, 2] {
        ok(&mut s, owner, chord.clone());
    }
    assert_eq!(ok(&mut s, 1, release("chord"))["released"], 4);
    assert_eq!(count(&s), 8);
    s.silence_live(Some("keys"));
    assert_eq!(count(&s), 4);
    let repeat = ok(&mut s, 2, chord);
    assert_eq!(repeat["repeated"], true);
    assert_eq!(repeat["targets"], json!(["pad"]));
    assert_eq!(ok(&mut s, 2, release("chord"))["released"], 2);
    assert_eq!(count(&s), 4);

    // Only the original pad routes can still defer releases.
    for owner in [1, 2] {
        ok(&mut s, owner, press("new"));
        assert_eq!(ok(&mut s, owner, release("new"))["released"], 1);
        assert_eq!(count(&s), 4);
    }
    assert_eq!(ok(&mut s, 1, release("pedal"))["released"], 1);
    assert_eq!(count(&s), 2);
    s.silence_live(None);
    assert_eq!(count(&s), 0);
    assert_eq!(s.live_input().controls().count(), 4);
    assert_eq!(ok(&mut s, 2, release("bend"))["released"], 2);
    let panic = json!({"op":"midi_input","action":"panic","source":"keyboard"});
    assert_eq!(ok(&mut s, 1, panic)["released"], 2);
    assert_eq!(s.live_input().controls().count(), 0);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn silence_clears_pending_pedal_layers_without_opening_an_output() {
    let (_dir, mut s) = fixture();
    s.audio = None;
    ok(&mut s, 1, performance("sustain", "hold", json!({})));
    ok(
        &mut s,
        1,
        performance("cc", "latch", json!({"controller":64,"value":127})),
    );
    ok(
        &mut s,
        1,
        performance(
            "cc",
            "momentary",
            json!({"controller":64,"value":127,"release_value":0}),
        ),
    );
    ok(
        &mut s,
        1,
        performance("program_change", "program", json!({"program":3})),
    );
    s.silence_live(Some("keys"));
    assert_eq!(s.pending_midi.controls().count(), 5);
    s.silence_live(None);
    assert_eq!(ok(&mut s, 1, release("momentary"))["released"], 0);
    assert_eq!(s.pending_midi.controls().count(), 2);
    assert!(s.pending_midi.controls().all(|m| m.program == Some(3)));
    assert!(s.audio.is_none());
}

#[test]
fn full_queue_rejects_chords_and_control_fanout_without_partial_changes() {
    let (_dir, mut s) = fixture();
    let chord = performance("chord", "a", json!({"notes":[60,64,67],"velocity":100}));
    for i in 0..POLYPHONY - 5 {
        ok(&mut s, 1, press(&i.to_string()));
    }
    assert_eq!(send(&mut s, 2, chord.clone())["code"], "busy");
    assert_eq!(count(&s), POLYPHONY - 5);
    s.disconnect(1);
    ok(&mut s, 2, performance("sustain", "p", json!({})));
    ok(&mut s, 2, chord.clone());
    ok(&mut s, 2, release("a"));
    let control = performance("aftertouch", "pressure", json!({"value":42}));
    let once = performance("program_change", "set", json!({"program":1}));
    for _ in 0..256 {
        if send(&mut s, 1, once.clone())["code"] == "busy" {
            assert_eq!(send(&mut s, 1, control)["code"], "busy");
            assert_eq!(send(&mut s, 1, chord)["code"], "busy");
            assert_eq!(s.live_input().controls().count(), 4);
            assert_eq!(count(&s), 6);
            assert_eq!(ok(&mut s, 2, release("p"))["released"], 2);
            assert_eq!(count(&s), 0);
            s.disconnect(1);
            assert_eq!(s.live_input().controls().count(), 0);
            return;
        }
    }
    panic!("The unconsumed queue should have filled");
}

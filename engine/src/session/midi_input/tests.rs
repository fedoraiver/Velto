//! Input and ownership tests only. No audio device or rendering.
use super::*;
use crate::audio::live::POLYPHONY;

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    std::fs::write(&path, include_str!("../../../../examples/Sketch.velto")).unwrap();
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
        json!(["note_on", "note_off", "panic"])
    );
    for action in ["midi.note", "midi.note_on", "midi.note_off", "midi.panic"] {
        let info = ok(
            &mut s,
            1,
            json!({"op":"describe_action","id":action,"origin":"mcp"}),
        );
        assert_eq!(info["handler"], "midi_input");
        assert_eq!(info["undo"], "session");
        assert_eq!(info["permissions"], json!(["transport.write"]));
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

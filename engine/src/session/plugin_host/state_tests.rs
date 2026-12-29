//! Private fixture pipe only. The test executable has neither a native loader
//! nor a processing thread. Two clients share the real Session and filesystem.
use super::*;
use crate::{
    api::Command,
    plugin_state::{Snapshot, StateRef},
};
use serde_json::json;
use std::fs;

#[path = "auto_save_tests.rs"]
mod auto_save_tests;

const CID: &str = "0123456789ABCDEF0123456789ABCDEF";

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silent.velto");
    let hash = "a".repeat(64);
    let saved = Snapshot {
        component: vec![1, 0, 0xff, 0x80],
        controller: Some(vec![255, 0, 33]),
    };
    let reference = StateRef::capture(&format!("vst3_{CID}"), 1, &saved).unwrap();
    reference.save(&Store::beside(&path), &saved).unwrap();
    let row = reference.declaration("fx");
    fs::write(
        &path,
        format!(
            "velto 1
title \"Silent\"
tempo 120
meter 4/4
bars 1
track keys \"Keys\"
insert a 0
insert b 0
end
plugin_device fx keys a vst3 {CID} {hash} on
plugin_device second keys b vst3 {CID} {hash} on
  {row}  // opaque
finish"
        )
        .replace('\n', "\r\n"),
    )
    .unwrap();
    let mut s = Session::open(path, dir.path().join("prefs/settings.json"));
    s.hosts
        .silent_chain(s.doc.project.as_ref().unwrap(), &s.plugins.index, &s.path);
    s.hosts.editor("fx", 7, "open").unwrap();
    s.hosts.editor("second", 7, "open").unwrap();
    (dir, s)
}

fn request(s: &mut Session, client: u64, op: &str) -> Value {
    let mut value = json!({"op":op, "revision":s.doc.revision});
    if op == "set_tempo" {
        value["tempo"] = json!(123);
    }
    let command: Command = serde_json::from_value(value).unwrap();
    let source = if client == 1 { "gui" } else { "mcp" };
    serde_json::from_str(&s.dispatch_from(client, command, source)).unwrap()
}

fn state(s: &Session, id: &str) -> Snapshot {
    s.plugins.index[id].load(&Store::beside(&s.path)).unwrap()
}

fn gesture(s: &mut Session, index: usize) {
    let rev = s.doc.revision;
    for _ in 0..3 {
        s.hosts.silent_input(index, "move");
        s.poll_hosts();
        assert_eq!(s.doc.revision, rev);
    }
    s.hosts.silent_input(index, "end");
    s.poll_hosts();
}

#[test]
fn notified_gestures_follow_global_history_and_restore_initial_state() {
    let (_dir, mut s) = fixture();
    let initial = s.doc.source.clone();
    let rev = s.doc.revision;
    let before = state(&s, "fx");
    let info = s.hosts.list(rev);
    assert_eq!(
        info["hosts"][0]["instances"][0]["state_history"],
        "notified_gestures"
    );
    assert!(!info.to_string().contains("component"));
    gesture(&mut s, 0);
    let first = s.doc.source.clone();
    let mut expected = before.clone();
    expected.component[0] = 4;
    assert_eq!(state(&s, "fx"), expected);
    assert_eq!(s.doc.revision, rev + 1);
    assert!(first.contains("  // opaque\r\n"));
    assert_eq!(request(&mut s, 1, "set_tempo")["ok"], true);
    let second = s.doc.source.clone();
    gesture(&mut s, 1);
    let third = s.doc.source.clone();
    assert_eq!(s.doc.revision, rev + 3);
    assert_eq!(
        state(&s, "second"),
        Snapshot {
            component: vec![3, 255, 17],
            controller: Some(vec![]),
        }
    );
    for (client, op, text) in [
        (2, "undo", &second),
        (1, "undo", &first),
        (2, "undo", &initial),
        (1, "redo", &first),
        (2, "redo", &second),
        (1, "redo", &third),
    ] {
        let result = request(&mut s, client, op);
        assert_eq!(result["ok"], true, "{result}");
        s.poll_hosts();
        assert_eq!(&s.doc.source, text);
        assert_eq!(&fs::read_to_string(&s.path).unwrap(), text);
        assert_eq!(s.undo.len() + s.redo.len(), 3);
        assert!(s.hosts.contains("fx", 7) && s.hosts.contains("second", 7));
    }
    assert_eq!(s.doc.revision, rev + 9);
    assert_eq!(request(&mut s, 2, "undo")["ok"], true);
    s.hosts.silent_input(1, "end");
    s.poll_hosts();
    assert_eq!(s.redo.len(), 1);
    assert_eq!(s.doc.revision, rev + 10);
    gesture(&mut s, 0);
    assert!(s.redo.is_empty());
    assert_eq!(state(&s, "fx").component[0], 7);
}

#[test]
fn failed_native_readback_retires_group_without_moving_history() {
    let (_dir, mut s) = fixture();
    gesture(&mut s, 0);
    let source = s.doc.source.clone();
    let rev = s.doc.revision;
    s.hosts.silent_input(0, "bad_restore");
    assert_eq!(request(&mut s, 2, "undo")["ok"], false);
    assert_eq!(s.doc.revision, rev);
    assert_eq!(s.doc.source, source);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), source);
    assert_eq!((s.undo.len(), s.redo.len()), (1, 0));
    assert!(!s.hosts.running("fx"));
    assert_eq!(s.hosts.list(rev)["failed"][0]["fallback"], "dry");
    assert_eq!(request(&mut s, 1, "undo")["ok"], true);
    assert_eq!(state(&s, "fx").component[0], 1);
    assert_eq!(request(&mut s, 2, "redo")["ok"], true);
    assert_eq!(state(&s, "fx").component[0], 4);
    assert!(!s.hosts.running("fx"));
}

#[test]
fn unnotified_changes_are_never_polled_into_project_history() {
    let (_dir, mut s) = fixture();
    gesture(&mut s, 0);
    let source = s.doc.source.clone();
    s.hosts.silent_input(0, "silent");
    s.poll_hosts();
    assert_eq!(s.doc.source, source);
    assert_eq!(request(&mut s, 2, "undo")["ok"], false);
    assert!(!s.hosts.running("fx"));
    assert_eq!(s.doc.source, source);
    assert_eq!(s.undo.len(), 1);
    assert!(s.redo.is_empty());
}

fn save_native(s: &mut Session, client: &'static str, generation: u64) -> Value {
    let req = json!({"op":"control_plugin_host","action":"save_state",
                     "revision":s.doc.revision,"instance":"fx","generation":generation});
    serde_json::from_str(&s.dispatch_from(1, serde_json::from_value(req).unwrap(), client)).unwrap()
}

#[test]
fn explicit_capture_groups_unreported_vst3_edits_without_duplicate_history() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let before = state(&s, "fx");
    let rev = s.doc.revision;
    assert_eq!(
        s.host_status()["hosts"][0]["instances"][0]["can_save_state"],
        true
    );
    s.hosts.silent_input(0, "silent");
    s.hosts.silent_input(0, "silent_controller");
    s.poll_hosts();
    for source in ["mcp", "script", "client"] {
        assert_eq!(save_native(&mut s, source, 7)["code"], "denied");
    }
    assert_eq!(save_native(&mut s, "gui", 8)["code"], "invalid");
    assert_eq!(s.doc.revision, rev);
    assert_eq!(s.doc.source, original);
    let reply = save_native(&mut s, "gui", 7);
    assert_eq!(reply["ok"], true, "{reply}");
    let mut after = before.clone();
    after.component[0] += 1;
    after.controller.as_mut().unwrap().push(42);
    assert_eq!(state(&s, "fx"), after);
    assert_eq!(save_native(&mut s, "cli", 7)["ok"], true);
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(request(&mut s, 2, "undo")["ok"], true);
    assert_eq!(s.doc.source, original);
    assert_eq!(state(&s, "fx"), before);
    assert_eq!(save_native(&mut s, "gui", 7)["ok"], true);
    assert_eq!(s.redo.len(), 1);
    assert_eq!(request(&mut s, 1, "redo")["ok"], true);
    assert_eq!(state(&s, "fx"), after);
    assert!(s.hosts.contains("fx", 7));
}

#[test]
fn manual_save_waits_for_a_gesture_and_rejects_unstable_streams() {
    let (_dir, mut s) = fixture();
    let rev = s.doc.revision;
    s.hosts.silent_input(0, "begin");
    s.hosts.silent_input(0, "move");
    assert_eq!(save_native(&mut s, "cli", 7)["code"], "invalid");
    assert!(s.hosts.contains("fx", 7));
    assert_eq!(s.doc.revision, rev);
    s.hosts.silent_input(0, "end");
    s.poll_hosts();
    assert_eq!(s.doc.revision, rev + 1);
    let last = s.doc.source.clone();
    s.hosts.silent_input(0, "unstable");
    assert_eq!(save_native(&mut s, "gui", 7)["code"], "invalid");
    assert_eq!(fs::read_to_string(&s.path).unwrap(), last);
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!((s.undo.len(), s.redo.len()), (1, 0));
    assert!(!s.hosts.running("fx"));
}

#[test]
fn external_save_during_gesture_preserves_disk_and_revokes_host() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let other = original.replace("Silent", "External");
    fs::write(&s.path, &other).unwrap();
    gesture(&mut s, 0);
    assert!(!s.hosts.running("fx"));
    assert_eq!(fs::read_to_string(&s.path).unwrap(), other);
    assert_eq!(s.doc.source, original);
    assert_eq!(state(&s, "fx").component[0], 1);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn mismatched_instance_version_preimage_or_stream_rejects_the_whole_edit() {
    for fault in ["instance", "version", "before", "bytes"] {
        let (_dir, mut s) = fixture();
        let source = s.doc.source.clone();
        let rev = s.doc.revision;
        s.hosts.silent_input(0, "move");
        s.hosts.silent_input(0, "end");
        s.hosts.corrupt_gesture(fault);
        s.poll_hosts();
        assert!(!s.hosts.running("fx"), "{fault}");
        assert_eq!(fs::read_to_string(&s.path).unwrap(), source);
        assert_eq!(s.doc.revision, rev);
        assert_eq!(state(&s, "fx").component[0], 1);
        assert!(s.undo.is_empty() && s.redo.is_empty());
    }
}

#[test]
fn clap_capture_uses_one_shared_history_without_editor_or_script_grants() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silent.velto");
    let hash = "b".repeat(64);
    fs::write(&path,format!("velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 2\ntrack keys \"Keys\"\ninsert a 0\ninsert b 0\nend\nplugin_device fx keys a clap org.example.Fx {hash} on\nplugin_device second keys b vst3 {CID} {hash} on\nfinish")).unwrap();
    let mut s = Session::open(path, dir.path().join("prefs.json"));
    s.hosts
        .silent_chain(s.doc.project.as_ref().unwrap(), &s.plugins.index, &s.path);
    let call = |s: &mut Session, source: &'static str, req: Value| -> Value {
        serde_json::from_str(&s.dispatch_from(4, serde_json::from_value(req).unwrap(), source))
            .unwrap()
    };
    let status = call(&mut s, "mcp", json!({"op":"list_plugin_hosts"}));
    let caps = call(&mut s, "mcp", json!({"op":"list_capabilities"}));
    let formats = &caps["result"]["plugin_hosts"]["formats"];
    assert_eq!(formats["clap"]["editor"], true);
    assert_eq!(formats["clap"]["editor_api"], "win32_embedded");
    assert_eq!(formats["clap"]["auxiliary_buses"], 0);
    assert_eq!(formats["vst3"]["requires_bridge"], true);
    let rows = &status["result"]["hosts"][0]["instances"];
    assert_eq!(rows[0]["format"], "clap");
    assert_eq!(rows[0]["state_history"], "explicit_capture");
    assert_eq!(rows[0]["editor_supported"], false);
    assert_eq!(rows[1]["format"], "vst3");
    assert_eq!(rows[1]["state_history"], "notified_gestures");
    let rev = s.doc.revision;
    let editor = json!({"op":"control_plugin_editor","revision":rev,"instance":"fx","generation":7,"action":"open"});
    assert_eq!(call(&mut s, "gui", editor)["code"], "unsupported");
    let param = call(
        &mut s,
        "mcp",
        json!({"op":"get_parameter","address":"plugin:fx:clap_42"}),
    );
    assert_eq!(param["result"]["parameter"]["provider"], "clap", "{param}");
    assert_eq!(param["result"]["value"], 0.125);
    assert_ne!(
        call(
            &mut s,
            "mcp",
            json!({"op":"get_parameter","address":"plugin:fx:vst3_42"})
        )["ok"],
        true
    );
    let save = |revision: u64, instance: &str, generation: u64| json!({"op":"control_plugin_host","revision":revision,"action":"save_state","instance":instance,"generation":generation});
    for source in ["mcp", "script", "client"] {
        assert_eq!(call(&mut s, source, save(rev, "fx", 7))["code"], "denied");
    }
    assert_eq!(call(&mut s, "cli", save(rev, "fx", 8))["code"], "invalid");
    assert_eq!(rows[0]["can_save_state"], true);
    assert_eq!(rows[1]["can_save_state"], true);
    assert_eq!(
        call(&mut s, "gui", save(rev, "unknown", 7))["code"],
        "invalid"
    );
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty());
    let saved = call(&mut s, "cli", save(rev, "fx", 7));
    assert_eq!(saved["ok"], true, "{saved}");
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.plugins.index["fx"].plugin, rows[0]["plugin_id"]);
    assert_eq!(state(&s, "fx").controller, None);
    assert_eq!(call(&mut s, "gui", save(rev + 1, "fx", 7))["ok"], true);
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(request(&mut s, 1, "set_tempo")["ok"], true);
    assert_eq!(request(&mut s, 2, "undo")["ok"], true);
    assert!(s.plugins.index.contains_key("fx"));
    assert_eq!(request(&mut s, 1, "undo")["ok"], true);
    assert!(s.plugins.index.is_empty());
    assert_eq!(request(&mut s, 2, "redo")["ok"], true);
    assert_eq!(state(&s, "fx").component, [0, 255, 17]);
    assert!(s.hosts.contains("fx", 7));
    assert!(s.hosts.contains("second", 7));
    assert_eq!(call(&mut s, "gui", save(rev, "fx", 7))["code"], "conflict");
}

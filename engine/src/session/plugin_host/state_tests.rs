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

#[test]
fn slow_editor_opens_without_stalling_the_session_or_losing_the_host() {
    let (_dir, mut s) = fixture();
    s.hosts.editor("fx", 7, "close").unwrap();
    s.hosts.silent_input(0, "slow_editor");
    let start = std::time::Instant::now();
    s.simulate_desktop_open("fx", 7);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(1),
        "open blocked the control thread"
    );
    assert_eq!(s.editor_status()["fx"]["pending"], true);
    assert_eq!(s.editor_status()["second"]["editor_open"], true);
    let end = start + std::time::Duration::from_secs(10);
    while s.editor_status()["fx"]["pending"] == true {
        assert!(std::time::Instant::now() < end);
        s.poll_hosts();
        s.poll_plugin_editor();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let view = &s.editor_status()["fx"];
    assert_eq!(view["editor_open"], true);
    assert_eq!(view["generation"], 7);
    assert!(view["error"].is_null());
    assert!(s.host_status()["failed"].as_array().unwrap().is_empty());
}

#[test]
fn cancelling_an_inflight_open_closes_only_that_view_and_keeps_the_worker() {
    let (_dir, mut s) = fixture();
    s.hosts.editor("fx", 7, "close").unwrap();
    s.simulate_desktop_open("fx", 7);
    let revision = s.doc.revision;
    let open = crate::api::PluginEditorAction::Open;
    let close = crate::api::PluginEditorAction::Close;
    assert_eq!(
        s.control_plugin_editor(revision, "fx", 7, open, None, "gui")
            .unwrap_err()
            .0,
        "busy"
    );
    assert!(
        s.control_plugin_editor(revision, "fx", 6, close, None, "gui")
            .is_err()
    );
    s.control_plugin_editor(revision, "fx", 7, close, None, "gui")
        .unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while s.editor_status()["fx"]["pending"] == true {
        assert!(std::time::Instant::now() < end);
        s.poll_hosts();
        s.poll_plugin_editor();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let views = s.editor_status();
    assert_eq!(views["fx"]["editor_open"], false);
    assert_eq!(views["second"]["editor_open"], true);
    assert_eq!(views["fx"]["generation"], 7);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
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

fn deny_replace(s: &Session) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    // Let the preimage and all resources be read. Only replacing the
    // temporary project's directory entry should fail.
    fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&s.path)
        .unwrap()
}

fn assert_unpublished(s: &Session, source: &str, revision: u64) {
    assert_eq!(s.doc.source, source);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), source);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(state(s, "fx").component[0], 1);
    assert!(!s.plugins.index.contains_key("second"));
    assert!(s.hosts.contains("fx", 7) && s.hosts.contains("second", 7));
    assert_eq!(s.host_status()["failed"], json!([]));
}

#[test]
fn capture_commit_failed_replace_keeps_the_live_edit_and_both_preimages() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let blocked = deny_replace(&s);
    s.hosts.silent_input(0, "silent_controller");
    assert_eq!(save_native(&mut s, "gui", 7)["code"], "io");
    assert_unpublished(&s, &original, revision);
    gesture(&mut s, 1);
    assert_unpublished(&s, &original, revision);
    assert!(s.editor_status()["second"]["auto_save_error"].is_string());
    drop(blocked);

    // Retrying the same notified snapshot must still compare against the
    // unsaved startup state. No intermediate move is needed.
    s.hosts.silent_input(1, "end");
    s.poll_hosts();
    assert_eq!(state(&s, "second").component[0], 3);
    assert!(s.editor_status()["second"]["auto_save_error"].is_null());
    assert_eq!(save_native(&mut s, "cli", 7)["ok"], true);
    assert_eq!(state(&s, "fx").controller, Some(vec![255, 0, 33, 42]));
    assert_eq!((s.doc.revision, s.undo.len()), (revision + 2, 2));
    for _ in 0..2 {
        assert_eq!(request(&mut s, 2, "undo")["ok"], true);
    }
    assert_eq!(s.doc.source, original);
    assert!(s.hosts.contains("second", 7));
    for _ in 0..2 {
        assert_eq!(request(&mut s, 1, "redo")["ok"], true);
    }
    assert_eq!(state(&s, "second").component[0], 3);
    assert_eq!(state(&s, "fx").controller, Some(vec![255, 0, 33, 42]));
    assert!(s.hosts.contains("fx", 7));
}

#[test]
fn capture_commit_unchanged_save_rechecks_component_and_keeps_redo() {
    let (_dir, mut s) = fixture();
    gesture(&mut s, 0);
    assert_eq!(request(&mut s, 2, "undo")["ok"], true);
    let source = s.doc.source.clone();
    let revision = s.doc.revision;
    let key = &s.plugins.index["fx"].component;
    let path = Store::beside(&s.path)
        .directory(false)
        .unwrap()
        .join(format!("{}.blob", key.digest()));
    let original = fs::read(&path).unwrap();
    let mut corrupt = original.clone();
    corrupt[0] ^= 1;
    fs::write(&path, &corrupt).unwrap();

    let reply = save_native(&mut s, "cli", 7);
    assert_eq!(reply["code"], "io", "{reply}");
    assert_eq!(fs::read(&path).unwrap(), corrupt);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), source);
    assert_eq!(s.doc.source, source);
    assert_eq!(s.doc.revision, revision);
    assert_eq!((s.undo.len(), s.redo.len()), (0, 1));
    assert!(s.hosts.contains("fx", 7) && s.hosts.contains("second", 7));

    fs::write(path, &original).unwrap();
    assert_eq!(save_native(&mut s, "gui", 7)["ok"], true);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(request(&mut s, 2, "redo")["ok"], true);
    assert_eq!(state(&s, "fx").component[0], 4);
}

#[test]
fn capture_commit_package_reopens_only_the_saved_snapshot_without_a_worker() {
    let (dir, seed) = fixture();
    let name = "silent.veltopack";
    let rev = seed.doc.revision;
    let plan = seed.pack_project(rev, name, None, "copy").unwrap();
    seed.pack_project(rev, name, plan["preview_id"].as_str(), "copy")
        .unwrap();
    drop(seed);
    let path = dir.path().join(name).canonicalize().unwrap();
    let open = || {
        let lease = crate::project_lock::ProjectLock::acquire(&path).unwrap();
        let workspace = crate::package_workspace::Workspace::open(&path).unwrap();
        let mut s = Session::open(
            workspace.project().to_owned(),
            dir.path().join("package.json"),
        );
        s.attach_project(path.clone(), lease, Some(workspace), None, 0);
        assert!(s.doc.error.is_none() && !s.hosts.running("fx"));
        s
    };
    let mut s = open();
    let original = state(&s, "fx");
    let package = fs::read(&path).unwrap();
    let revision = s.doc.revision;
    s.hosts
        .silent_chain(s.doc.project.as_ref().unwrap(), &s.plugins.index, &s.path);
    s.hosts.editor("fx", 7, "open").unwrap();
    s.hosts.silent_input(0, "silent");
    s.hosts.silent_input(0, "silent_controller");
    let blocked = deny_replace(&s);
    assert_eq!(save_native(&mut s, "gui", 7)["code"], "io");
    drop(blocked);
    assert_eq!(state(&s, "fx"), original);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(save_native(&mut s, "gui", 7)["ok"], true);
    let mut expected = original.clone();
    expected.component[0] += 1;
    expected.controller.as_mut().unwrap().push(42);
    assert_eq!(state(&s, "fx"), expected);
    assert_eq!((s.doc.revision, s.undo.len()), (revision + 1, 1));
    assert_eq!(request(&mut s, 2, "undo")["ok"], true);
    assert_eq!(state(&s, "fx"), original);
    assert_eq!(request(&mut s, 1, "redo")["ok"], true);
    assert_eq!(state(&s, "fx"), expected);
    assert_eq!(fs::read(&path).unwrap(), package);
    let saved = s.plugins.index["fx"].clone();
    s.save_package(s.doc.revision).unwrap();
    drop(s);

    let reopened = open();
    assert_eq!(reopened.plugins.index["fx"], saved);
    assert_eq!(state(&reopened, "fx"), expected);
    assert!(!reopened.plugins.index.contains_key("second"));
    assert!(!reopened.hosts.auto_save_enabled("fx", 7));
    assert!(
        reopened.host_status()["failed"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn capture_commit_unreadable_manual_and_notified_snapshots_can_be_retried() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    s.hosts.silent_input(0, "silent");
    s.hosts.silent_input(0, "fail_capture");
    assert_eq!(save_native(&mut s, "gui", 7)["code"], "invalid");
    assert_unpublished(&s, &original, revision);
    s.hosts.silent_input(0, "fail_capture");
    s.hosts.silent_input(0, "end");
    s.poll_hosts();
    assert_unpublished(&s, &original, revision);
    assert!(s.editor_status()["fx"]["auto_save_error"].is_string());
    assert_eq!(save_native(&mut s, "gui", 7)["ok"], true);
    assert_eq!(state(&s, "fx").component[0], 2);
    assert_eq!(s.undo.len(), 1);
    assert!(s.editor_status()["fx"]["auto_save_error"].is_null());
}

#[test]
fn capture_commit_sticky_processor_failure_still_retires_the_group() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    s.hosts.silent_input(0, "silent");
    s.hosts.silent_input(0, "fault_during_capture");
    let reply = save_native(&mut s, "gui", 7);
    assert_eq!(reply["code"], "invalid", "{reply}");
    assert_eq!(s.doc.source, original);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert!(!s.hosts.running("fx") && !s.hosts.running("second"));
    let status = s.host_status();
    assert_eq!(status["failed"][0]["generation"], 7);
    assert_eq!(status["failed"][0]["restartable"], true);
    assert!(status["failed"][0]["error"].is_string());
    assert_eq!(status["failed"][0]["error"], reply["error"]);
    assert_eq!(state(&s, "fx").component[0], 1);
}

#[test]
fn capture_commit_disconnected_desktop_cannot_publish_or_rebind_a_gesture() {
    let (dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let path = s.path.canonicalize().unwrap();
    let lease = crate::project_lock::ProjectLock::acquire(&path).unwrap();
    s.attach_project(
        path,
        lease,
        None,
        Some(("test".into(), "private".into())),
        54001,
    );
    s.package_path = Some(dir.path().join("silent.veltopack"));
    assert_eq!(s.draft_epoch(), None);
    gesture(&mut s, 0);
    assert_unpublished(&s, &original, revision);
    assert_eq!(s.check_native_save("fx", 7).unwrap_err().0, "denied");
    assert!(s.editor_status()["fx"]["auto_save_error"].is_string());
    assert!(!s.hosts.auto_save_enabled("fx", 7));
    let capture = s
        .hosts
        .capture_state(
            s.doc.project.as_ref().unwrap(),
            &s.plugins.index,
            "fx",
            7,
            SaveMode::Manual,
        )
        .unwrap()
        .unwrap();
    assert_eq!(capture.state.component[0], 4);
    s.hosts.cancel_capture(&s.plugins.index);
    assert_unpublished(&s, &original, revision);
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
    assert!(s.hosts.contains("fx", 7));
    s.hosts.silent_input(0, "stable");
    assert_eq!(save_native(&mut s, "gui", 7)["ok"], true);
    assert!(s.hosts.contains("second", 7));
}

#[test]
fn capture_commit_conflict_preserves_disk_until_external_reload_revokes_host() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let other = original.replace("Silent", "External");
    fs::write(&s.path, &other).unwrap();
    gesture(&mut s, 0);
    assert!(s.hosts.contains("fx", 7));
    assert!(s.editor_status()["fx"]["auto_save_error"].is_string());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), other);
    assert_eq!(s.doc.source, original);
    assert_eq!(state(&s, "fx").component[0], 1);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    s.external(Ok(other));
    assert!(!s.hosts.running("fx"));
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
    check_explicit_capture("clap", "org.example.Fx");
}

#[test]
fn vst2_capture_uses_one_shared_history_without_editor_or_script_grants() {
    check_explicit_capture("vst2", "ABCD0001");
}

fn check_explicit_capture(format: &str, class_id: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silent.velto");
    let hash = "b".repeat(64);
    fs::write(&path,format!("velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 2\ntrack keys \"Keys\"\ninsert a 0\ninsert b 0\nend\nplugin_device fx keys a {format} {class_id} {hash} on\nplugin_device second keys b vst3 {CID} {hash} on\nfinish")).unwrap();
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
    assert_eq!(formats["clap"]["dynamic_buses"], true);
    assert_eq!(formats["vst3"]["requires_bridge"], true);
    let rows = &status["result"]["hosts"][0]["instances"];
    assert_eq!(rows[0]["format"], format);
    assert_eq!(rows[0]["state_history"], "explicit_capture");
    assert_eq!(rows[0]["editor_supported"], false);
    assert_eq!(rows[1]["format"], "vst3");
    assert_eq!(rows[1]["state_history"], "notified_gestures");
    let rev = s.doc.revision;
    let editor = json!({"op":"control_plugin_editor","revision":rev,"instance":"fx","generation":7,"action":"open"});
    assert_eq!(call(&mut s, "gui", editor)["code"], "unsupported");
    let address = format!("plugin:fx:{format}_42");
    let param = call(
        &mut s,
        "mcp",
        json!({"op":"get_parameter","address":address}),
    );
    assert_eq!(param["result"]["parameter"]["provider"], format, "{param}");
    assert_eq!(param["result"]["value"], 0.125);
    assert_eq!(param["result"]["parameter"]["writable"], false);
    assert!(s.check_script_parameter(&address).is_ok());
    assert!(s.check_script_parameter("plugin:fx:vst3_42").is_err());
    let query = call(
        &mut s,
        "mcp",
        json!({"op":"query","entity":"parameters","filter":{"instance_id":"fx"}}),
    );
    assert_eq!(query["result"]["items"][0]["address"], address);
    assert_eq!(query["result"]["items"][0]["automatable"], true);
    assert_eq!(
        call(
            &mut s,
            "gui",
            json!({"op":"set_parameter","revision":rev,"address":address,"value":0.5})
        )["ok"],
        false
    );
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

#[test]
fn vst2_shared_instrument_saves_one_component_only_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("multi.velto");
    let source = format!(
        "velto 1
title \"Multi\"
tempo 120
meter 4/4
bars 1
track keys \"Keys\"
insert a 0
send part_bass a:15 low 0
end
track low \"Bass\"
end
plugin_device fx keys a vst2 feed0042 {} on
instrument_part piano fx keys 7 1 \"Piano\"
instrument_part bass fx low 1 16 \"Bass\"
finish",
        "b".repeat(64)
    );
    fs::write(&path, &source).unwrap();
    let mut s = Session::open(path, dir.path().join("prefs.json"));
    assert_eq!(s.doc.error, None);
    s.hosts
        .silent_chain(s.doc.project.as_ref().unwrap(), &s.plugins.index, &s.path);
    let status = s.host_status();
    let row = &status["hosts"][0]["instances"][0];
    assert_eq!(row["plugin_id"], "vst2_FEED0042");
    assert_eq!(row["audio_inputs"], 0);
    assert_eq!(row["audio_outputs"], 16);
    assert_eq!(row["instrument"], true);
    assert_eq!(row["editor_supported"], true);
    s.hosts.editor("fx", 7, "open").unwrap();
    let rev = s.doc.revision;
    assert_eq!(
        s.control_plugin_editor(
            rev,
            "fx",
            7,
            crate::api::PluginEditorAction::EnableAutoSave,
            None,
            "gui"
        )
        .unwrap_err()
        .0,
        "unsupported"
    );
    s.hosts.silent_input(0, "silent");
    s.poll_hosts();
    assert!(s.plugins.index.is_empty() && s.undo.is_empty());
    assert_eq!(save_native(&mut s, "gui", 7)["ok"], true);
    assert_eq!(s.plugins.index.len(), 1);
    let changed = state(&s, "fx");
    assert_eq!(changed.component, [1, 255, 17]);
    assert_eq!(changed.controller, None);
    assert_eq!(request(&mut s, 1, "undo")["ok"], true);
    assert_eq!(s.doc.source, source);
    assert_eq!(request(&mut s, 2, "redo")["ok"], true);
    assert_eq!(state(&s, "fx"), changed);
    assert_eq!(s.doc.project.as_ref().unwrap().instrument_parts.len(), 2);
    assert!(s.hosts.contains("fx", 7));
}

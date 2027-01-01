//! The private fixture has no native loader, hardware, or processing thread.
use super::*;

fn editor(s: &mut Session, client: &'static str, id: &str, generation: u64, action: &str) -> Value {
    let cmd = json!({"op":"control_plugin_editor","revision":s.doc.revision,
        "instance":id,"generation":generation,"action":action});
    serde_json::from_str(&s.dispatch_from(1, serde_json::from_value(cmd).unwrap(), client)).unwrap()
}

fn enable(s: &mut Session, id: &str) {
    s.simulate_auto_save_approval();
    let reply = editor(s, "gui", id, 7, "enable_auto_save");
    assert_eq!(reply["result"]["pending"], true, "{reply}");
    assert_eq!(reply["result"]["auto_save"], false);
    assert_eq!(s.editor_status()[id]["auto_save_pending"], true);
    s.finish_editor_prompt();
    assert_eq!(s.editor_status()[id]["auto_save"], true);
    assert_eq!(s.editor_status()[id]["pending"], false);
}

fn blur(s: &mut Session, index: usize) {
    s.hosts.silent_input(index, "focus");
    s.hosts.silent_input(index, "blur");
    s.poll_hosts();
}

#[test]
fn focus_loss_groups_two_streams_once_in_shared_history() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let before = state(&s, "fx");
    let row = &s.host_status()["hosts"][0]["instances"][0];
    assert_eq!(row["can_auto_save"], true);
    assert_eq!(row["auto_save"], false);
    s.hosts.silent_input(0, "silent");
    blur(&mut s, 0);
    assert_eq!(s.doc.revision, revision);
    enable(&mut s, "fx");
    assert_eq!(s.editor_status()["second"]["auto_save"], false);
    s.hosts.silent_input(1, "silent");
    blur(&mut s, 1);
    s.hosts.silent_input(0, "focus");
    s.hosts.silent_input(0, "silent_controller");
    s.hosts.silent_input(0, "text");
    s.poll_hosts();
    assert_eq!(s.doc.source, original);
    assert_eq!(s.doc.revision, revision);
    s.hosts.silent_input(0, "blur");
    s.poll_hosts();
    let mut expected = before.clone();
    expected.component[0] += 1;
    expected.controller.as_mut().unwrap().push(42);
    assert_eq!(state(&s, "fx"), expected);
    assert!(!s.plugins.index.contains_key("second"));
    let saved = s.doc.source.clone();
    assert!(saved.contains("  // opaque\r\n"));
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(request(&mut s, 2, "set_tempo")["ok"], true);
    assert_eq!(request(&mut s, 1, "undo")["ok"], true);
    assert_eq!(s.doc.source, saved);
    assert_eq!(request(&mut s, 2, "undo")["ok"], true);
    assert_eq!(s.doc.source, original);
    assert_eq!(state(&s, "fx"), before);
    blur(&mut s, 0);
    assert_eq!((s.undo.len(), s.redo.len()), (0, 2));
    assert_eq!(request(&mut s, 1, "redo")["ok"], true);
    assert_eq!(state(&s, "fx"), expected);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), saved);
    assert_eq!(request(&mut s, 2, "redo")["ok"], true);
    assert_eq!(s.doc.revision, revision + 6);
    assert!(s.hosts.contains("fx", 7));
}

#[test]
fn no_initial_edit_no_history_and_no_periodic_captures() {
    let (_dir, mut s) = fixture();
    let rev = s.doc.revision;
    let source = s.doc.source.clone();
    enable(&mut s, "second");
    blur(&mut s, 1);
    assert_eq!(s.doc.source, source);
    assert!(s.undo.is_empty());
    s.hosts.silent_input(1, "silent_controller");
    for _ in 0..4 {
        s.poll_hosts();
    }
    assert_eq!(s.doc.revision, rev);
    let reply = editor(&mut s, "cli", "second", 7, "close");
    assert_eq!(reply["result"]["revision"], rev + 1, "{reply}");
    assert_eq!(s.editor_status()["second"]["auto_save"], false);
    assert_eq!(s.editor_status()["second"]["editor_open"], false);
    assert_eq!(state(&s, "second").controller, Some(vec![42]));
    assert_eq!(request(&mut s, 2, "undo")["ok"], true);
    assert_eq!(s.doc.source, source);
    s.hosts.editor("second", 7, "open").unwrap();
    assert!(!s.hosts.auto_save_enabled("second", 7));
    enable(&mut s, "second");
    blur(&mut s, 1);
    assert_eq!(editor(&mut s, "gui", "second", 7, "close")["ok"], true);
    assert_eq!((s.undo.len(), s.redo.len()), (0, 1));
    assert_eq!(s.doc.revision, rev + 2);
    assert_eq!(request(&mut s, 1, "redo")["ok"], true);
    assert_eq!(state(&s, "second").controller, Some(vec![42]));
}

#[test]
fn refocus_and_stale_close_cannot_spend_a_pending_check() {
    let (_dir, mut s) = fixture();
    let rev = s.doc.revision;
    enable(&mut s, "fx");
    for action in ["focus", "silent", "blur", "focus"] {
        s.hosts.silent_input(0, action);
    }
    s.poll_hosts();
    assert_eq!(s.doc.revision, rev);
    assert_eq!(editor(&mut s, "gui", "fx", 8, "close")["code"], "denied");
    assert_eq!(editor(&mut s, "mcp", "fx", 7, "close")["code"], "denied");
    let cmd = json!({"op":"control_plugin_editor","revision":rev-1,
        "instance":"fx","generation":7,"action":"close"});
    let reply: Value =
        serde_json::from_str(&s.dispatch_from(1, serde_json::from_value(cmd).unwrap(), "gui"))
            .unwrap();
    assert_eq!(reply["code"], "conflict");
    assert!(s.undo.is_empty());
    assert_eq!(s.editor_status()["fx"]["auto_save"], true);
    s.hosts.silent_input(0, "blur");
    s.poll_hosts();
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(state(&s, "fx").component[0], 2);
}

#[test]
fn auto_save_requires_a_fresh_local_decision_for_an_approved_view() {
    let (_dir, mut s) = fixture();
    let revision = s.doc.revision;
    let action = "enable_auto_save";
    for client in ["script", "mcp", "client"] {
        assert_eq!(editor(&mut s, client, "fx", 7, action)["code"], "denied");
    }
    assert_eq!(editor(&mut s, "cli", "fx", 9, action)["code"], "denied");
    assert_eq!(
        editor(&mut s, "gui", "fx", 7, action)["result"]["pending"],
        true
    );
    s.finish_editor_prompt();
    assert!(s.editor_status()["fx"]["error"].is_string());
    assert!(!s.hosts.auto_save_enabled("fx", 7));
    s.simulate_auto_save_approval();
    assert_eq!(editor(&mut s, "gui", "fx", 7, action)["ok"], true);
    assert_eq!(
        editor(&mut s, "cli", "fx", 7, "disable_auto_save")["ok"],
        true
    );
    s.finish_editor_prompt();
    assert_eq!(s.editor_status()["fx"]["editor_open"], true);
    assert!(!s.hosts.auto_save_enabled("fx", 7));
    assert_eq!(editor(&mut s, "cli", "fx", 7, action)["ok"], true);
    assert_eq!(request(&mut s, 1, "set_tempo")["ok"], true);
    s.finish_editor_prompt();
    assert!(!s.hosts.auto_save_enabled("fx", 7));
    assert!(s.editor_status()["fx"]["error"].is_string());
    s.hosts.revoke_silent_view(0);
    assert_eq!(s.editor_status()["fx"]["can_auto_save"], false);
    assert_eq!(
        editor(&mut s, "cli", "fx", 7, action)["code"],
        "unsupported"
    );
    assert_eq!(editor(&mut s, "cli", "fx", 7, "close")["ok"], true);
    assert_eq!(editor(&mut s, "gui", "fx", 7, action)["code"], "invalid");
    assert_eq!(s.doc.revision, revision + 1);
    let caps = s.execute(Command::ListCapabilities {}).unwrap();
    assert_eq!(
        caps["plugin_editor"]["formats"],
        json!(["vst3", "clap", "vst2"])
    );
    assert_eq!(
        caps["plugin_editor"]["auto_save"]["formats"],
        json!(["vst3"])
    );
    assert_eq!(caps["plugin_editor"]["auto_save"]["default"], false);
}

#[test]
fn pending_edits_reject_close_and_verified_gestures_are_not_duplicated() {
    let (_dir, mut s) = fixture();
    let rev = s.doc.revision;
    enable(&mut s, "fx");
    s.hosts.silent_input(0, "begin");
    s.hosts.silent_input(0, "move");
    blur(&mut s, 0);
    assert!(s.editor_status()["fx"]["auto_save_error"].is_string());
    assert_eq!(editor(&mut s, "gui", "fx", 7, "close")["code"], "invalid");
    assert_eq!(s.editor_status()["fx"]["editor_open"], true);
    assert_eq!(s.doc.revision, rev);
    s.hosts.silent_input(0, "end");
    s.poll_hosts();
    blur(&mut s, 0);
    assert!(s.editor_status()["fx"]["auto_save_error"].is_null());
    assert_eq!(editor(&mut s, "gui", "fx", 7, "close")["ok"], true);
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn disabling_or_losing_the_view_cancels_pending_checks_and_keeps_manual_save() {
    let (_dir, mut s) = fixture();
    let rev = s.doc.revision;
    enable(&mut s, "fx");
    s.hosts.silent_input(0, "focus");
    s.hosts.silent_input(0, "silent");
    s.hosts.silent_input(0, "blur");
    assert_eq!(
        editor(&mut s, "gui", "fx", 7, "disable_auto_save")["ok"],
        true
    );
    s.poll_hosts();
    enable(&mut s, "fx");
    s.hosts.silent_input(0, "focus");
    s.hosts.silent_input(0, "dismiss");
    s.poll_hosts();
    let view = &s.editor_status()["fx"];
    assert_eq!(view["auto_save"], false);
    assert!(view["auto_save_error"].is_string());
    assert_eq!(s.doc.revision, rev);
    assert_eq!(save_native(&mut s, "cli", 7)["ok"], true);
    assert_eq!(s.doc.revision, rev + 1);
    assert!(s.editor_status()["fx"]["auto_save_error"].is_null());
}

#[test]
fn capture_commit_unchanged_close_rechecks_controller_before_dismissing() {
    let (_dir, mut s) = fixture();
    let source = s.doc.source.clone();
    let revision = s.doc.revision;
    enable(&mut s, "fx");
    let key = s.plugins.index["fx"].controller.as_ref().unwrap();
    let path = Store::beside(&s.path)
        .directory(false)
        .unwrap()
        .join(format!("{}.blob", key.digest()));
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let reply = editor(&mut s, "gui", "fx", 7, "close");
    assert_eq!(reply["code"], "io", "{reply}");
    assert!(!path.exists());
    assert_eq!(s.editor_status()["fx"]["editor_open"], true);
    assert!(s.editor_status()["fx"]["auto_save_error"].is_string());
    assert!(s.hosts.auto_save_enabled("fx", 7));
    fs::write(path, bytes).unwrap();
    assert_eq!(editor(&mut s, "gui", "fx", 7, "close")["ok"], true);
    assert_eq!(s.editor_status()["fx"]["editor_open"], false);
    assert!(!s.hosts.auto_save_enabled("fx", 7));
    assert_unpublished(&s, &source, revision);
}

#[test]
fn capture_commit_failed_close_retains_consent_and_retries_the_same_controller_edit() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    enable(&mut s, "second");
    s.hosts.silent_input(1, "silent_controller");
    s.hosts.silent_input(1, "fail_capture");
    blur(&mut s, 1);
    assert_unpublished(&s, &original, revision);
    assert!(s.editor_status()["second"]["auto_save_error"].is_string());
    let blocked = deny_replace(&s);
    let reply = editor(&mut s, "gui", "second", 7, "close");
    assert_eq!(reply["code"], "io", "{reply}");
    assert_unpublished(&s, &original, revision);
    assert_eq!(s.editor_status()["second"]["editor_open"], true);
    assert!(s.hosts.auto_save_enabled("second", 7));
    drop(blocked);
    assert_eq!(editor(&mut s, "cli", "second", 7, "close")["ok"], true);
    assert_eq!(s.editor_status()["second"]["editor_open"], false);
    assert!(!s.hosts.auto_save_enabled("second", 7));
    assert_eq!(state(&s, "second").controller, Some(vec![42]));
    assert_eq!((s.doc.revision, s.undo.len()), (revision + 1, 1));
    assert_eq!(request(&mut s, 1, "undo")["ok"], true);
    assert_eq!(s.doc.source, original);
    s.hosts.editor("second", 7, "open").unwrap();
    assert!(!s.hosts.auto_save_enabled("second", 7));
    assert_eq!(request(&mut s, 1, "redo")["ok"], true);
    assert_eq!(state(&s, "second").controller, Some(vec![42]));
}

#[test]
fn disk_conflicts_and_invalid_streams_never_publish_a_snapshot() {
    for unstable in [false, true] {
        let (_dir, mut s) = fixture();
        let rev = s.doc.revision;
        let original = s.doc.source.clone();
        let mut disk = original.clone();
        enable(&mut s, "fx");
        s.hosts.silent_input(0, "silent");
        if unstable {
            s.hosts.silent_input(0, "unstable");
        } else {
            disk = disk.replace("Silent", "External");
            fs::write(&s.path, &disk).unwrap();
        }
        blur(&mut s, 0);
        assert_eq!(s.doc.revision, rev);
        assert_eq!(s.doc.source, original);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), disk);
        assert!(s.undo.is_empty() && s.redo.is_empty());
        assert!(s.hosts.contains("fx", 7));
        assert!(s.editor_status()["fx"]["auto_save_error"].is_string());
        if unstable {
            s.hosts.silent_input(0, "stable");
            blur(&mut s, 0);
            assert!(s.editor_status()["fx"]["auto_save_error"].is_null());
        } else {
            assert_eq!(editor(&mut s, "gui", "fx", 7, "close")["code"], "conflict");
            assert_eq!(s.editor_status()["fx"]["editor_open"], true);
        }
    }
}

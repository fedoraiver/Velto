use super::*;

fn desktop(s: &mut Session, mut body: Value) -> Value {
    if body.get("revision") == Some(&Value::Null) {
        body["revision"] = desktop(s, json!({"op":"get"}))["revision"].clone();
    }
    let reply = s.socket_reply(0, "gui", Some(42), body);
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

#[test]
fn uncommitted_project_id_can_be_kept_before_and_after_undo() {
    for undo in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .canonicalize()
            .unwrap()
            .join("Untitled.veltopack");
        files::write_package(&path, SOURCE, None, || Ok(())).unwrap();
        let mut s = open(&path, "before");
        let pipe = s.simulated_desktop();
        pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
        s.poll_editor_bindings();
        let original = desktop(&mut s, json!({"op":"get"}));
        desktop(
            &mut s,
            json!({"op":"set_track","revision":null,"track":"keys","gain":-12}),
        );
        desktop(&mut s, json!({"op":"persist_project_id","revision":null}));
        if undo {
            desktop(&mut s, json!({"op":"undo","revision":null}));
        }
        desktop(&mut s, json!({"op":"keep_draft","revision":null}));
        drop(s);

        let mut s = open(&path, "after");
        let pipe = s.simulated_desktop();
        pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
        s.poll_editor_bindings();
        let snapshot = desktop(&mut s, json!({"op":"get"}));
        assert_mix(&snapshot, -12., -9.);
        assert_ne!(
            snapshot["document"]["project"]["id"],
            original["document"]["project"]["id"]
        );
        assert_eq!(snapshot["document"]["project"]["id_persisted"], !undo);
        if undo {
            desktop(&mut s, json!({"op":"redo","revision":null}));
        }
        assert_eq!(
            desktop(&mut s, json!({"op":"get"}))["document"]["project"]["id_persisted"],
            true
        );
    }
}

#[test]
fn a_second_workspace_save_keeps_the_unpublished_sketch_edit_recoverable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Shared.veltopack");
    files::write_package(&path, SOURCE, None, || Ok(())).unwrap();
    let mut s = open(&path, "first");
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    let editor = bind(&mut s, EDITOR, "Other", None);
    desktop(
        &mut s,
        json!({"op":"set_participant","actor_id":editor["actor_id"],"role":"owner"}),
    );
    desktop(
        &mut s,
        json!({"op":"set_track","revision":null,"track":"keys","gain":-12}),
    );
    desktop(&mut s, json!({"op":"keep_draft","revision":null}));
    gain(&mut s, EDITOR, "bass", -5);
    save(&mut s, EDITOR);
    drop(s);
    let mut s = open(&path, "again");
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    let snapshot = desktop(&mut s, json!({"op":"get"}));
    assert_eq!(snapshot["draft"]["behind"], true);
    assert_mix(&snapshot, -12., -9.);
    assert_mix(&desktop(&mut s, json!({"op":"shared_snapshot"})), -8., -5.);
}

#[test]
fn external_text_has_no_authenticated_owner_for_close() {
    let (_pkg, mut s) = managed_package();
    desktop(
        &mut s,
        json!({"op":"set_track","revision":null,"track":"keys","gain":-12}),
    );
    assert_eq!(
        desktop(&mut s, json!({"op":"draft_status"}))["can_discard_own"],
        true
    );
    let changed = s.doc.source.replace("Duet", "Other writer");
    fs::write(&s.path, &changed).unwrap();
    s.external(Ok(changed));
    assert_eq!(
        desktop(&mut s, json!({"op":"draft_status"}))["can_discard_own"],
        false
    );
}

#[test]
fn closing_sketch_keeps_local_edits_without_publishing_or_reusing_an_identity() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Sketch.veltopack");
    let bytes = include_bytes!("../../../../../assets/templates/Sketch.veltopack");
    fs::write(&path, bytes).unwrap();
    let mut s = open(&path, "first");
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    let before = desktop(&mut s, json!({"op":"get"}));
    let original = &before["document"]["project"];
    assert_eq!(original["id_persisted"], false);
    let actor = bind(&mut s, GUEST, "Reader", None);
    let track = &original["tracks"][0]["id"];
    desktop(
        &mut s,
        json!({"op":"set_track","revision":null,"track":track,"gain":-13}),
    );
    let edited = desktop(&mut s, json!({"op":"get"}));
    assert_ne!(edited["document"]["source"], before["document"]["source"]);
    let kept = desktop(&mut s, json!({"op":"keep_draft","revision":null}));
    assert_eq!(kept["draft"]["dirty"], true);
    assert_eq!(fs::read(&path).unwrap(), bytes.as_slice());
    drop(s);

    // An identical replacement at the same pathname cannot acquire the draft.
    let old = path.with_file_name("original.veltopack");
    fs::rename(&path, &old).unwrap();
    fs::write(&path, bytes).unwrap();
    let mut s = open(&path, "replacement");
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    let fresh = desktop(&mut s, json!({"op":"get"}));
    assert_eq!(fresh["document"]["source"], before["document"]["source"]);
    drop(s);
    fs::remove_file(&path).unwrap();
    fs::rename(&old, &path).unwrap();

    let mut s = open(&path, "again");
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    let restored = desktop(&mut s, json!({"op":"get"}));
    assert_ne!(restored["document"]["project"]["id"], original["id"]);
    assert_eq!(restored["document"]["source"], edited["document"]["source"]);
    assert_eq!(restored["package"]["dirty"], true);
    let id = s.managed_id().unwrap().to_owned();
    assert_eq!(
        request(
            &mut s,
            GUEST,
            json!({"op":"bind_session","session_id":id,
        "actor":"Reader", "credential":actor["credential"]})
        )["ok"],
        false
    );
    assert_eq!(restored["draft"]["can_discard_own"], true);
    desktop(
        &mut s,
        json!({"op":"discard_draft","revision":null,"only_mine":true}),
    );
    drop(s);
    let mut s = open(&path, "discarded");
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    let clean = desktop(&mut s, json!({"op":"get"}));
    assert_eq!(clean["package"]["dirty"], false);
    assert_eq!(clean["document"]["source"], before["document"]["source"]);
    assert_eq!(fs::read(&path).unwrap(), bytes.as_slice());
}

#[test]
fn discarding_reports_the_blocker_then_succeeds_without_losing_a_kept_draft() {
    let (_pkg, mut s) = managed_package();
    desktop(
        &mut s,
        json!({"op":"set_track","revision":null,"track":"keys","gain":-12}),
    );
    desktop(&mut s, json!({"op":"keep_draft","revision":null}));
    let revision = s.doc.revision;
    s.pending_midi.reserve(1).unwrap();
    let reply = s.socket_reply(
        0,
        "gui",
        Some(42),
        json!({"op":"discard_draft","revision":revision}),
    );
    assert_eq!(reply["code"], "busy");
    assert_eq!(
        reply["error"],
        "Wait for scheduled MIDI notes or release live notes first."
    );
    assert!(s.package_dirty);
    assert_eq!(s.doc.revision, revision);
    s.pending_midi.unreserve();
    let discarded = desktop(&mut s, json!({"op":"discard_draft","revision":revision}));
    assert_eq!(discarded["draft"]["dirty"], false);
}

#[test]
fn closing_cannot_discard_another_writers_edits_even_after_disconnect() {
    let (pkg, mut s) = managed_package();
    s.disconnect(OWNER);
    desktop(
        &mut s,
        json!({"op":"set_track","revision":null,"track":"keys","gain":-12}),
    );
    let snapshot = desktop(&mut s, json!({"op":"get"}));
    assert_eq!(snapshot["draft"]["can_discard_own"], true);
    bind_in(&mut s, OWNER, "Producer", Some(&pkg.owner), Some("shared"));
    let discard = json!({"op":"discard_draft","revision":snapshot["revision"],"only_mine":true});
    assert_eq!(
        s.socket_reply(0, "gui", Some(42), discard)["code"],
        "conflict"
    );
    gain(&mut s, OWNER, "bass", -4);
    s.disconnect(OWNER);
    let later = desktop(&mut s, json!({"op":"get"}));
    assert_eq!(later["draft"]["can_discard_own"], false);
    let discard = json!({"op":"discard_draft","revision":later["revision"],"only_mine":true});
    assert_eq!(
        s.socket_reply(0, "gui", Some(42), discard)["code"],
        "conflict"
    );
    assert_mix(&desktop(&mut s, json!({"op":"get"})), -12., -4.);
}

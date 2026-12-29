//! No native picker, manager, filesystem or engine in these tests.
use super::*;

fn destination() -> PathBuf {
    PathBuf::from(if cfg!(windows) {
        r"C:\Music\New take.veltopack"
    } else {
        "/Music/New take.veltopack"
    })
}

fn studio() -> Studio {
    let (doc, state) = crate::arrangement::tests::document();
    Studio {
        doc: Some(Box::new(doc)),
        state,
        ..Default::default()
    }
}

fn select(s: &mut Studio, path: Option<PathBuf>) {
    let doc = s.doc.as_deref().unwrap();
    let track = &doc.project.as_ref().unwrap().tracks[0];
    s.collection.freeze.select(doc, track, path, false);
}

fn begin(s: &mut Studio) -> u64 {
    select(s, Some(destination()));
    assert!(s.check_freeze());
    let (ticket, cmd) = s.collection.freeze.request().unwrap();
    assert_eq!(
        cmd,
        json!({"op":"pack_project","revision":3,"path":destination(),"media_mode":"copy"})
    );
    assert!(s.collection.freeze.request().is_none());
    ticket
}

fn reply(created: bool) -> Value {
    let mut result = json!({"path":destination(),"project":destination(),"revision":3,
        "media_mode":"copy","preview_id":"a".repeat(64),"created":created,"files":[],"media_bytes":0});
    if created {
        result["project_id"] = json!("copy-id");
    }
    json!({"ok":true,"result":result})
}

fn confirm(s: &mut Studio) -> u64 {
    let ticket = begin(s);
    s.collection.freeze.receive(ticket, reply(false));
    assert!(s.collection.freeze.request().is_none());
    s.freeze_snapshot();
    let (publish, cmd) = s.collection.freeze.request().unwrap();
    assert_ne!(ticket, publish);
    assert_eq!(
        cmd,
        json!({"op":"pack_project","revision":3,"path":destination(),
        "media_mode":"copy","preview_id":"a".repeat(64)})
    );
    assert!(s.collection.freeze.request().is_none());
    publish
}

fn stopped(s: &mut Studio) {
    assert!(s.collection.freeze.pending.is_none());
    assert!(s.collection.freeze.request().is_none());
    assert!(s.collection.freeze.handoff().is_none());
}

#[test]
fn cancelled_or_invalid_package_selection_never_sends_a_request() {
    let mut s = studio();
    select(&mut s, None);
    stopped(&mut s);
    assert!(s.collection.freeze.error.is_none());
    assert!(!s.draft.dirty);
    assert_eq!(s.doc.as_ref().unwrap().revision, 3);
    for path in [
        destination().with_extension("wav"),
        PathBuf::from("relative.veltopack"),
    ] {
        select(&mut s, Some(path));
        stopped(&mut s);
        assert!(s.collection.freeze.error.take().is_some());
    }
}

fn challenge() -> Value {
    let mut response = reply(false);
    response["result"]["preview_id"] = json!("b".repeat(64));
    response["result"]["package_access"] = json!([
        destination().with_file_name("first.wav"),
        destination().with_file_name("second.wav")
    ]);
    response
}

#[test]
fn external_file_consent_allows_only_a_preview_and_can_be_cancelled() {
    let mut s = studio();
    for cancel in [true, false] {
        let ticket = begin(&mut s);
        s.collection.freeze.receive(ticket, challenge());
        s.freeze_snapshot();
        let freeze = &mut s.collection.freeze;
        assert!(freeze.request().is_none());
        assert!(freeze.handoff().is_none());
        if cancel {
            freeze.cancel();
            stopped(&mut s);
            continue;
        }
        freeze.pending.as_mut().unwrap().authorize();
        let (preview, cmd) = freeze.request().unwrap();
        assert_eq!(
            cmd,
            json!({"op":"pack_project","path":destination(),"revision":3,
            "media_mode":"copy","preview_id":"b".repeat(64)})
        );
        freeze.receive(preview, reply(false));
        s.freeze_snapshot();
        let (publish, cmd) = s.collection.freeze.request().unwrap();
        assert_eq!(cmd["preview_id"], "a".repeat(64));
        s.collection.freeze.receive(publish, reply(true));
        s.freeze_snapshot();
        assert!(s.collection.freeze.handoff().is_some());
    }
}

#[test]
fn malformed_or_replayed_file_consent_never_publishes_a_package() {
    for paths in [Value::Null, json!([]), json!(["relative.wav"])] {
        let mut s = studio();
        let ticket = begin(&mut s);
        let mut invalid = challenge();
        invalid["result"]["package_access"] = paths;
        s.collection.freeze.receive(ticket, invalid);
        s.freeze_snapshot();
        stopped(&mut s);
    }
    let mut reused = reply(false);
    reused["result"]["preview_id"] = json!("b".repeat(64));
    for invalid in [reused, challenge(), reply(true)] {
        let mut s = studio();
        let ticket = begin(&mut s);
        s.collection.freeze.receive(ticket, challenge());
        s.freeze_snapshot();
        let freeze = &mut s.collection.freeze;
        freeze.pending.as_mut().unwrap().authorize();
        let (preview, _) = freeze.request().unwrap();
        freeze.receive(preview, invalid);
        s.freeze_snapshot();
        stopped(&mut s);
    }
}

#[test]
fn selecting_a_package_confirms_one_copy_and_hands_off_only_the_new_project() {
    let mut s = studio();
    let publish = confirm(&mut s);
    s.collection.freeze.receive(publish, reply(true));
    assert!(s.collection.freeze.handoff().is_none());
    s.freeze_snapshot();
    assert_eq!(
        s.collection.freeze.handoff(),
        Some((
            destination().to_str().unwrap().to_owned(),
            "copy-id".into(),
            "keys".into()
        ))
    );
    s.collection.freeze.receive(publish, reply(true));
    s.freeze_snapshot();
    stopped(&mut s);
    assert!(!s.error);
    assert_eq!(s.doc.as_ref().unwrap().file, "test.velto");
}

#[test]
fn old_or_unrelated_pack_replies_cannot_confirm_or_open_a_freeze() {
    let mut s = studio();
    let old = confirm(&mut s);
    s.collection.disconnect();
    let new = begin(&mut s);
    assert_ne!(old, new);
    s.collection.freeze.receive(old, reply(true));
    s.collection_reply("pack_project", &reply(false));
    s.freeze_snapshot();
    assert!(s.collection.freeze.request().is_none());
    assert!(s.collection.freeze.handoff().is_none());
    s.collection.freeze.receive(new, reply(false));
    s.freeze_snapshot();
    let (publish, _) = s.collection.freeze.request().unwrap();
    s.collection.freeze.receive(new, reply(true));
    s.collection_reply("pack_project", &reply(true));
    s.freeze_snapshot();
    assert!(s.collection.freeze.handoff().is_none());
    s.collection.freeze.receive(publish, reply(true));
    s.freeze_snapshot();
    assert!(s.collection.freeze.handoff().is_some());
}

#[test]
fn both_pack_phases_recheck_the_live_project_and_selection_after_the_reply() {
    for created in [false, true] {
        for change in 0..10 {
            let mut s = studio();
            let ticket = if created {
                confirm(&mut s)
            } else {
                begin(&mut s)
            };
            s.collection.freeze.receive(ticket, reply(created));
            let doc = s.doc.as_deref_mut().unwrap();
            match change {
                0 => doc.file = "different.velto".into(),
                1 => doc.revision += 1,
                2 => doc.project.as_mut().unwrap().id = "different".into(),
                3 => doc.project.as_mut().unwrap().tracks.clear(),
                4 => doc.error = Some("Invalid project".into()),
                5 => s.draft.dirty = true,
                6 => s.state.track = Some("other".into()),
                7 => s.offline = Some("Disconnected".into()),
                8 => s.collection.set_package(json!({"path":"other.veltopack"})),
                _ => doc.project.as_mut().unwrap().tracks[0].clips.clear(),
            }
            s.freeze_snapshot();
            s.state.track = Some("keys".into());
            s.freeze_snapshot();
            stopped(&mut s);
        }
    }
}

#[test]
fn failed_existing_or_mismatched_packages_never_continue_freezing() {
    for created in [false, true] {
        let mut failures = vec![
            json!({"ok":false,"error":"The destination already exists. Choose a new folder."}),
            json!({"ok":false,"code":"conflict"}),
            json!({"ok":true}),
        ];
        let mut changes = vec![
            ("created", json!(!created)),
            ("revision", json!(4)),
            ("path", json!("elsewhere.veltopack")),
            ("project", json!("elsewhere.veltopack")),
            ("media_mode", json!("symlink")),
            ("preview_id", json!("")),
            ("preview_id", json!("g".repeat(64))),
            ("files", Value::Null),
            ("media_bytes", Value::Null),
        ];
        if created {
            changes.extend([
                ("preview_id", json!("c".repeat(64))),
                ("project_id", Value::Null),
                ("project_id", json!(" ")),
                ("project_id", json!("example")),
                ("files", json!([{}])),
                ("media_bytes", json!(7)),
            ]);
        }
        for (key, value) in changes {
            let mut bad = reply(created);
            bad["result"][key] = value;
            failures.push(bad);
        }
        for response in failures {
            let mut s = studio();
            let ticket = if created {
                confirm(&mut s)
            } else {
                begin(&mut s)
            };
            s.collection.freeze.receive(ticket, response);
            s.freeze_snapshot();
            assert!(s.error);
            stopped(&mut s);
        }
    }
}

//! Synthetic shared workspace without authentication, account storage or devices.
use super::*;
use crate::{reload::Watcher, session::managed::Managed, settings::SettingsStore};

fn register(s: &mut Session, connection: u64) {
    s.participants
        .register(
            connection,
            "groups",
            identity("same", "editor", &[]),
            &s.doc,
        )
        .unwrap();
}

fn send(s: &mut Session, connection: u64, mut request: Value) -> Value {
    if request["op"] != "select" {
        request["revision"] = json!(s.doc.revision);
    }
    let reply: Value =
        serde_json::from_str(&s.dispatch_from(connection, command(request), "client")).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

#[test]
fn track_versions_focus_is_private_across_peer_history_and_socket_reuse() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    let source = document().source;
    std::fs::write(&path, &source).unwrap();
    let settings = SettingsStore::passive(dir.path().join("unused.json"));
    let mut s = Session::empty(path.clone(), settings, Watcher::passive());
    s.external(Ok(source));
    s.managed = Some(Managed::for_track_group_tests(path));
    register(&mut s, 1);
    register(&mut s, 2);
    let other = json!({"op":"select","track":"b","clip":"two"});
    send(&mut s, 1, json!({"op":"select","track":"a","clip":"one"}));
    let duplicate =
        json!({"op":"edit_track_version","track":"a","action":"duplicate","name":"Alt"});
    let copy = send(&mut s, 1, duplicate)["status"]["clip"].clone();
    assert!(copy.is_string() && copy != "one");
    assert!(!s.doc.source.contains("selected one"));
    send(&mut s, 2, other.clone());
    for op in ["undo", "redo"] {
        let result = send(&mut s, 2, json!({"op":op}));
        assert_eq!(result["status"]["track"], "b");
        assert_eq!(result["status"]["clip"], "two");
        assert_eq!(result["history"]["edit"]["operation"], "edit_track_version");
    }
    assert_eq!(
        send(&mut s, 1, json!({"op":"undo"}))["status"]["clip"],
        "one"
    );
    assert_eq!(
        send(&mut s, 1, json!({"op":"redo"}))["status"]["clip"],
        copy
    );
    let activate =
        json!({"op":"edit_track_version","track":"a","action":"activate","version":"main"});
    assert_eq!(send(&mut s, 1, activate.clone())["status"]["clip"], "one");
    // Exercise the selection and registration parts of disconnect only.
    let first = s.participant_client_id(1).unwrap().to_owned();
    s.drop_participant(1);
    s.forget_client_context(1);
    register(&mut s, 1);
    assert_ne!(s.participant_client_id(1).unwrap(), first);
    send(&mut s, 1, other);
    for op in ["undo", "redo", "undo"] {
        let result = send(&mut s, 1, json!({"op":op}));
        assert_eq!(result["status"]["clip"], "two");
    }
    assert_eq!(send(&mut s, 1, activate)["status"]["clip"], Value::Null);
}

#[test]
fn track_versions_scope_covers_hidden_patterns_declarations_and_undo() {
    let mut doc = document();
    doc.source = doc.source.replace("clip one 1:1 shared",
        "track_version main inactive \"A\"\ntrack_version next active \"B\"\nclip one 1:1 shared version main");
    doc.project = Some(crate::format::parse(&doc.source).unwrap());
    let b = participant(&doc, "contributor", &["b"]);
    let edit = json!({"op":"edit_track_version","track":"a","action":"activate","version":"main"});
    let mut direct = edit.clone();
    direct["revision"] = json!(1);
    assert_eq!(
        b.check(&doc, &command(direct.clone())).unwrap_err().0,
        "denied"
    );
    assert_eq!(
        participant(&doc, "viewer", &[])
            .check(&doc, &command(direct.clone()))
            .unwrap_err()
            .0,
        "denied"
    );
    participant(&doc, "contributor", &["a"])
        .check(&doc, &command(direct))
        .unwrap();
    for op in ["transaction", "preview_transaction", "merge_transaction"] {
        let mut batch = json!({"op":op,"edits":[edit],"revision":1});
        if op == "merge_transaction" {
            batch["preview"] = json!(true);
        }
        assert_eq!(b.check(&doc, &command(batch)).unwrap_err().0, "denied");
    }
    let update = command(
        json!({"op":"edit_note","revision":1,"track":"b","clip":"two",
        "scope":"pattern","action":"update","index":0,"midi":61}),
    );
    assert_eq!(b.check(&doc, &update).unwrap_err().0, "denied");
    for text in [
        doc.source.replace("inactive \"A\"", "inactive \"X\""),
        doc.source.replace("one 1:1", "one 2:1"),
    ] {
        let next = crate::format::parse_with_id(&text, &doc.project.as_ref().unwrap().id).unwrap();
        assert_eq!(
            b.grant
                .check_delta(doc.project.as_ref().unwrap(), &next)
                .unwrap_err()
                .0,
            "denied"
        );
    }
}

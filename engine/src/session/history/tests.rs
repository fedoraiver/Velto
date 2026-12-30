//! Synthetic document and isolated settings. No playback or native host.
use super::*;
use std::fs;

const SOURCE: &str = "velto 1\ntitle \"Private project\"\ntempo 110\nmeter 4/4\nbars 2\ntrack keys \"Keys\"\n  gain -6\nend\ntrack drum \"Drum\"\nend\nfinish";

fn session() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.velto");
    fs::write(&file, SOURCE).unwrap();
    let s = Session::open(file, dir.path().join("settings.json"));
    assert_eq!(s.doc.error, None);
    (dir, s)
}

fn request(s: &mut Session, mut value: Value) -> Value {
    value["revision"] = json!(s.doc.revision);
    s.execute(serde_json::from_value(value).unwrap()).unwrap()
}

#[test]
fn only_verified_desktop_sync_drains_native_history_once() {
    use crate::model::keyboard::editor::DesktopReply;
    let (_dir, mut s) = session();
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(41))).unwrap();
    s.poll_editor_bindings();
    let feedback = json!({"ok":false,"code":"conflict","error":"Project changed.","revision":7});
    s.editors.history.push_back(feedback.clone());
    let sync = json!({"op":"sync"});
    for (source, nonce) in [("gui", None), ("client", Some(41)), ("gui", Some(42))] {
        let reply = s.socket_reply(2, source, nonce, sync.clone());
        assert!(reply["result"].get("editor_history").is_none());
        assert_eq!(s.editors.history.len(), 1);
    }
    let reply = s.socket_reply(1, "gui", Some(41), sync.clone());
    assert_eq!(reply["result"]["editor_history"], json!([feedback]));
    let next = s.socket_reply(1, "gui", Some(41), sync);
    assert!(next["result"].get("editor_history").is_none());
}

#[test]
fn receipts_follow_committed_steps_across_clients_and_branches() {
    let (_dir, mut s) = session();
    let original = s.doc.revision;
    let tempo = request(&mut s, json!({"op":"set_tempo","tempo":132.0}));
    assert_eq!(tempo["status"]["undo_id"], original + 1);
    assert!(tempo["status"]["redo_id"].is_null());
    let batch = request(
        &mut s,
        json!({"op":"transaction","edits":[
            {"op":"set_track","track":"keys","gain":-4.0},
            {"op":"set_track","track":"drum","pan":0.5}
        ]}),
    );
    let revision = s.doc.revision;
    assert_eq!(batch["status"]["undo_id"], revision);
    assert_eq!(revision, original + 2);
    let noop = request(&mut s, json!({"op":"set_tempo","tempo":132.0}));
    assert_eq!(noop["revision"], revision);
    assert!(
        s.execute(Command::Undo {
            transaction_id: None,
            revision: original
        })
        .is_err()
    );
    assert_eq!(s.state.undo_id, Some(revision));
    let cmd = Command::Undo {
        transaction_id: None,
        revision,
    };
    let reply: Value = serde_json::from_str(&s.dispatch_from(23, cmd, "cli")).unwrap();
    assert_eq!(reply["ok"], true);
    let undone = &reply["result"];
    assert_eq!(
        undone["history"],
        json!({"id":revision,"redo":false,"edit":{
            "operation":"set_track","targets":["track:keys:gain","track:drum:pan"],"count":2
        }})
    );
    assert_eq!(undone["status"]["undo_id"], original + 1);
    assert_eq!(undone["status"]["redo_id"], revision);
    let redone = request(&mut s, json!({"op":"redo"}));
    assert_eq!(redone["history"]["redo"], true);
    assert_eq!(redone["history"]["edit"], undone["history"]["edit"]);
    assert_eq!(redone["history"]["id"], revision);
    assert_eq!(redone["status"]["undo_id"], revision);
    request(&mut s, json!({"op":"undo"}));
    let old = request(&mut s, json!({"op":"undo"}));
    assert_eq!(old["history"]["edit"]["operation"], "set_tempo");
    assert_eq!(old["history"]["edit"]["tempo"], 132.0);
    assert_eq!(old["history"]["id"], original + 1);
    let branch = request(&mut s, json!({"op":"set_tempo","tempo":119.0}));
    assert!(branch["status"]["redo_id"].is_null());
    assert_eq!(branch["status"]["undo_id"], s.doc.revision);
    assert!(s.history_edit.is_none());
}

#[test]
fn selective_receipt_and_global_inverse_exclude_identity_and_source() {
    let (_dir, mut s) = session();
    s.actor_id = "private_actor".into();
    request(&mut s, json!({"op":"set_track","track":"keys","gain":-3.0}));
    let id = s.doc.revision;
    let selected = request(&mut s, json!({"op":"undo_change"}));
    assert_eq!(
        selected["history"],
        json!({"id":id,"redo":false,"edit":{
            "operation":"set_track","targets":["track:keys:gain"]
        }})
    );
    assert!(selected["undone"].is_string());
    let inverse = request(&mut s, json!({"op":"undo"}));
    assert_eq!(inverse["history"]["edit"]["operation"], "undo_change");
    assert_eq!(inverse["history"]["id"], id + 1);
    let source = format!("// credential={}\n{}", "f".repeat(64), s.doc.source);
    request(&mut s, json!({"op":"apply","source":source}));
    let result = request(&mut s, json!({"op":"undo"}));
    assert_eq!(
        result["history"]["edit"],
        json!({"operation":"apply","targets":[]})
    );
    assert!(!result["history"].to_string().contains("private_actor"));
    assert!(s.audio.is_none() && s.capture.is_none());
}

#[test]
fn failed_history_write_keeps_receipt_and_external_reload_clears_ids() {
    let (_dir, mut s) = session();
    request(&mut s, json!({"op":"set_tempo","tempo":120.0}));
    let id = s.doc.revision;
    let external = SOURCE.replace("110", "140");
    fs::write(&s.path, &external).unwrap();
    let error = s
        .execute(Command::Undo {
            transaction_id: None,
            revision: id,
        })
        .unwrap_err();
    assert_eq!(error, super::super::conflict());
    assert_eq!(s.state.undo_id, Some(id));
    assert!(s.redo.is_empty());
    assert_eq!(s.undo.last().unwrap().edit.operation, Operation::SetTempo);
    s.external(Ok(external));
    assert_eq!((s.state.undo_id, s.state.redo_id), (None, None));
    assert!(!s.state.can_undo && !s.state.can_redo);
    assert_eq!(
        s.execute(Command::Undo {
            transaction_id: None,
            revision: s.doc.revision
        })
        .unwrap_err()
        .1,
        "No history available."
    );
}

#[test]
fn mixed_batch_reports_real_operations_and_omits_conflicting_positions() {
    let commands = [
        json!({"op":"edit_clip","action":"split","track":"keys","clip":"lead","at":1.5,"revision":7}),
        json!({"op":"edit_note","action":"split","track":"keys","clip":"lead","range":{"start":2.25,"end":4.5},"revision":7}),
        json!({"op":"edit_clip","action":"split","track":"drum","clip":"other","at":3.0,"revision":7}),
    ].into_iter().map(|item| serde_json::from_value(item).unwrap()).collect();
    let edit = batch(&commands, None, None);
    assert_eq!(edit.operation, Operation::Transaction);
    assert_eq!(
        edit.operations,
        [Operation::SplitClip, Operation::SplitNote]
    );
    assert_eq!(edit.count, Some(3));
    assert_eq!((edit.start, edit.end), (None, None));
    assert_eq!(
        edit.targets,
        ["track:keys", "clip:lead", "track:drum", "clip:other"]
    );
}

#[test]
fn typed_descriptions_bound_targets_and_keep_only_project_beats() {
    let note: Command = serde_json::from_value(json!({
        "op":"edit_note","revision":7,"action":"split","track":"keys","clip":"lead",
        "note_ids":["keys:lead:n1","keys:lead:n2","keys:lead:n3"],"range":{"start":2.25,"end":4.5}
    }))
    .unwrap();
    let edit = describe(&note).unwrap();
    assert_eq!(edit.operation, Operation::SplitNote);
    assert_eq!(edit.targets.len(), 4);
    assert_eq!((edit.start, edit.end), (Some(2.25), Some(4.5)));
    let secret = "a".repeat(64);
    let import: Command = serde_json::from_value(json!({
        "op":"import_midi","revision":7,"path":secret
    }))
    .unwrap();
    let mut edit = describe(&import).unwrap();
    target(&mut edit, &format!("track:{secret}"));
    target(&mut edit, &format!("track:actor_{}", "c".repeat(32)));
    assert_eq!(
        serde_json::to_value(edit).unwrap(),
        json!({"operation":"import_midi","targets":[]})
    );
}

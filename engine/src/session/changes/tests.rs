//! Synthetic project text only. No plug-in, device or transport commands.
use super::*;
use std::fs;

const SOURCE: &str = concat!(
    "velto 1\r\ntitle \"Mix\"\r\ntempo 110\r\nmeter 4/4\r\nbars 1\r\n",
    "track a \"A\"\r\n  gain\t-6.00// lead\r\nend\r\n",
    "track b \"B\"\r\nend\r\nfinish",
);

fn session() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.velto");
    fs::write(&path, SOURCE).unwrap();
    let session = Session::open(path, dir.path().join("settings.json"));
    (dir, session)
}

fn edit(session: &mut Session, actor: &str, from: &str, to: &str) {
    session.actor_id = actor.into();
    let source = session.doc.source.replace(from, to);
    session.save(source, Change::Edit).unwrap();
}

#[test]
fn selective_undo_preserves_other_actors_and_is_one_global_edit() {
    let (_dir, mut s) = session();
    edit(&mut s, "agent-1", "-6.00", "-3");
    let first = s.list_changes().unwrap()["changes"][0].clone();
    let id = first["transaction_id"].as_str().unwrap();
    assert_eq!(first["actor"], "agent-1");
    assert_eq!(first["revision"], s.doc.revision);
    assert_eq!(first["parameters"], json!(["track:a:gain"]));
    edit(&mut s, "local", "  gain", "  pan 0.4\r\n  gain");
    let both = s.doc.source.clone();
    let revision = s.doc.revision;
    let list = s.list_changes().unwrap();
    assert_eq!(list["changes"][0], first);
    assert_eq!(list["changes"][1]["dependencies"], json!([]));
    assert!(s.undo_change(revision, Some(id), None).is_err());
    assert_eq!(
        s.undo_change(revision - 1, None, None).unwrap_err().0,
        "conflict"
    );
    let response = s.undo_change(revision, Some(id), Some("agent-1")).unwrap();
    assert_eq!(response["undone"], id);
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(
        s.doc.source,
        SOURCE.replace("  gain", "  pan 0.4\r\n  gain")
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), s.doc.source);
    let history = s.list_changes().unwrap();
    assert_eq!(history["changes"][2]["actor"], "local");
    assert_eq!(history["changes"][2]["dependencies"], json!([id]));
    assert_eq!(history["changes"][0]["can_undo"], false);
    let selective = s.doc.source.clone();
    s.execute(crate::api::Command::Undo {
        revision: s.doc.revision,
    })
    .unwrap();
    assert_eq!(s.doc.source, both);
    s.execute(crate::api::Command::Redo {
        revision: s.doc.revision,
    })
    .unwrap();
    assert_eq!(s.doc.source, selective);
    assert_eq!(
        s.list_changes().unwrap()["changes"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
}

#[test]
fn participant_undo_requires_authorship_and_current_write_scope() {
    let (_dir, mut s) = session();
    let bound = s.bind_session(1, "test", "Agent").unwrap();
    let actor = bound["actor_id"].as_str().unwrap();
    s.set_participant(actor, "write", &["a".into()]).unwrap();
    edit(&mut s, "local", "  gain", "  pan 0.4\r\n  gain");
    edit(&mut s, actor, "-6.00", "-3");
    let rev = s.doc.revision;
    let desktop = s.enter_client_context(1);
    let list = s.list_changes().unwrap();
    assert_eq!(list["changes"][0]["can_undo"], false);
    assert_eq!(list["changes"][1]["can_undo"], true);
    for (role, track) in [("write", "b"), ("propose", "a"), ("read", "a")] {
        s.set_participant(actor, role, &[track.into()]).unwrap();
        let list = s.list_changes().unwrap();
        assert_eq!(list["changes"][1]["can_undo"], false);
        assert_eq!(list["changes"][1]["blocked_by"], json!([]));
        assert_eq!(s.undo_change(rev, None, None).unwrap_err().0, "denied");
    }
    s.leave_client_context(1, desktop);
    s.actor_id = "local".into();
    let list = s.list_changes().unwrap();
    assert_eq!(list["changes"][0]["can_undo"], true);
    assert_eq!(list["changes"][1]["can_undo"], true);
    assert_eq!(s.doc.revision, rev);
}

#[test]
fn removing_an_inserted_row_leaves_the_other_tracks_edit_undoable() {
    let (_dir, mut s) = session();
    edit(&mut s, "local", "  gain", "  pan 0.2\r\n  gain");
    edit(&mut s, "agent-2", "\"B\"\r\n", "\"B\"\r\n  pan -0.5\r\n");
    s.actor_id = "local".into();
    s.undo_change(s.doc.revision, None, None).unwrap();
    assert!(s.doc.source.contains("pan -0.5"));
    s.undo_change(s.doc.revision, None, Some("agent-2"))
        .unwrap();
    assert_eq!(s.doc.source, SOURCE);
}

#[test]
fn later_writes_block_the_entire_batch_even_if_the_value_returns() {
    let (_dir, mut s) = session();
    edit(&mut s, "agent", "gain\t-6.00", "pan 0.3\r\n  gain\t-3");
    edit(&mut s, "local", "-3", "-2");
    edit(&mut s, "local", "-2", "-3");
    let list = s.list_changes().unwrap();
    let changes = &list["changes"];
    assert_eq!(changes[0]["can_undo"], false);
    assert_eq!(changes[0]["blocked_by"][0], changes[1]["transaction_id"]);
    assert_eq!(changes[1]["dependencies"][0], changes[0]["transaction_id"]);
    let revision = s.doc.revision;
    assert_eq!(
        s.undo_change(revision, None, Some("agent")).unwrap_err().0,
        "conflict"
    );
    assert_eq!(s.doc.revision, revision);
    assert_eq!(
        s.doc.source,
        SOURCE.replace("gain\t-6.00", "pan 0.3\r\n  gain\t-3")
    );
}

#[test]
fn disk_conflicts_and_reloads_do_not_replay_old_transactions() {
    let (_dir, mut s) = session();
    edit(&mut s, "local", "-6.00", "-3");
    let revision = s.doc.revision;
    let changes = s.list_changes().unwrap();
    fs::write(&s.path, SOURCE).unwrap();
    assert_eq!(
        s.undo_change(revision, None, None).unwrap_err().0,
        "conflict"
    );
    assert_eq!(s.list_changes().unwrap(), changes);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), SOURCE);
    s.external(Ok(SOURCE.into()));
    assert_eq!(s.list_changes().unwrap()["changes"], json!([]));
    edit(&mut s, "local", "-6.00", "-3");
    let stale = changes["changes"][0]["transaction_id"].as_str();
    assert!(s.undo_change(s.doc.revision, stale, None).is_err());
}

#[test]
fn a_mixed_plugin_checkpoint_is_an_opaque_dependency() {
    let document = |source: String, revision| Document {
        file: "memory.velto".into(),
        project: Some(crate::format::parse_with_id(&source, "temporary").unwrap()),
        source,
        revision,
        error: None,
    };
    let original = document(SOURCE.into(), 1);
    let mix = document(SOURCE.replace("-6.00", "-3"), 2);
    let checkpoint = format!(
        "plugin_state fx vst2_deadbeef 1 sha256:1:{}\r\nfinish",
        "a".repeat(64)
    );
    let mixed = document(
        mix.source
            .replace("  gain", "  pan 0.5\r\n  gain")
            .replace("finish", &checkpoint),
        3,
    );
    let mut history = Changes::default();
    history.record("local", &original, &mix);
    history.record("agent", &mix, &mixed);
    let entries = history.current(&mixed);
    assert!(!entries[1].supported());
    assert!(entries[1].overlaps(&entries[0]));
}

#[test]
fn retired_transactions_cannot_be_addressed_after_eviction() {
    let (_dir, mut s) = session();
    edit(&mut s, "local", "-6.00", "-3");
    let list = s.list_changes().unwrap();
    let id = list["changes"][0]["transaction_id"].as_str();
    for i in 0..LIMIT {
        let (from, to) = if i % 2 == 0 {
            ("-3", "-2")
        } else {
            ("-2", "-3")
        };
        edit(&mut s, "local", from, to);
    }
    assert_eq!(s.changes.entries.len(), LIMIT);
    assert!(s.undo_change(s.doc.revision, id, None).is_err());
}

//! Synthetic project text and inert byte snapshots only. No hosts or devices.
use super::*;
use std::fs;

const SOURCE: &str = concat!(
    "velto 1\r\ntitle \"Mix\"\r\ntempo 110\r\nmeter 4/4\r\nbars 1\r\n",
    "track a \"A\"\r\n  gain\t-6.00// lead\r\nend\r\n",
    "track b \"B\"\r\nend\r\nfinish",
);

fn session() -> (tempfile::TempDir, Session) {
    open(SOURCE, false)
}

fn open(source: &str, managed: bool) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.velto");
    fs::write(&path, source).unwrap();
    let path = path.canonicalize().unwrap();
    let mut session = Session::open(path.clone(), dir.path().join("settings.json"));
    assert_eq!(session.doc.error, None);
    if managed {
        let lease = crate::project_lock::ProjectLock::acquire(&path).unwrap();
        session.attach_project(
            path,
            lease,
            None,
            Some(("test".into(), "private".into())),
            54001,
        );
        session.actor_desktop().unwrap();
    }
    (dir, session)
}

fn edit(session: &mut Session, actor: &str, from: &str, to: &str) {
    session.actor_id = actor.into();
    let source = session.doc.source.replace(from, to);
    session.save(source, Change::Edit).unwrap();
}

fn document(source: String, revision: u64) -> Document {
    Document {
        file: "memory.velto".into(),
        project: Some(crate::format::parse_with_id(&source, "temporary").unwrap()),
        source,
        revision,
        error: None,
    }
}

#[test]
fn hosted_freeze_media_rows_require_global_history_in_both_directions() {
    let original = document(
        SOURCE
            .replace(
                "track a ",
                "media src \"in.mock\" 1\r\nmedia out \"out.mock\" 1\r\ntrack a ",
            )
            .replace(
                "  gain",
                "  media_clip take 1:1 src 0 1 uid origin:take\r\n  gain",
            ),
        1,
    );
    let frozen = document(
        original.source.replace(
            "  media_clip take",
            "  media_clip result 1:1 out 0 1\r\n  frozen_media_clip take",
        ),
        2,
    );
    for (a, b) in [(&original, &frozen), (&frozen, &original)] {
        let patch = Patch::identify(a, b, true).unwrap();
        assert!(patch.effects.objects.contains("clip:origin:take"));
        assert!(patch.effects.blocked.unwrap().contains("global undo"));
    }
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
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    assert_eq!(s.doc.source, both);
    s.execute(crate::api::Command::Redo {
        transaction_id: None,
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
    let (_dir, mut s) = open(SOURCE, true);
    let bound = s.bind_session(1, "test", "Agent", None).unwrap();
    let actor = bound["actor_id"].as_str().unwrap();
    s.set_participant(actor, "contributor", &["a".into()], None)
        .unwrap();
    edit(&mut s, "local", "  gain", "  pan 0.4\r\n  gain");
    edit(&mut s, actor, "-6.00", "-3");
    let rev = s.doc.revision;
    let desktop = s.enter_client_context(1);
    let list = s.list_changes().unwrap();
    assert_eq!(list["changes"][0]["can_undo"], false);
    assert_eq!(list["changes"][1]["can_undo"], true);
    for (role, track) in [("contributor", "b"), ("reviewer", "a"), ("viewer", "a")] {
        s.set_participant(actor, role, &[track.into()], None)
            .unwrap();
        let list = s.list_changes().unwrap();
        assert_eq!(list["changes"][1]["can_undo"], false);
        assert!(list["changes"][1]["blocked_reason"].is_string());
        assert_eq!(list["changes"][1]["blocked_by"], json!([]));
        assert_eq!(s.undo_change(rev, None, None).unwrap_err().0, "denied");
    }
    s.leave_client_context(1, desktop);
    s.actor_id = "local".into();
    let list = s.list_changes().unwrap();
    assert_eq!(list["changes"][0]["can_undo"], false);
    assert_eq!(list["changes"][1]["can_undo"], false);
    assert_eq!(s.doc.revision, rev);
}

#[test]
fn a_new_client_needs_the_original_identity_and_current_undo_grant() {
    let (_dir, mut s) = open(SOURCE, true);
    let first = s.bind_session(1, "test", "Writer", None).unwrap();
    let actor = first["actor_id"].as_str().unwrap();
    let tracks = ["a".to_owned()];
    s.set_participant(actor, "contributor", &tracks, None)
        .unwrap();
    edit(&mut s, actor, "-6.00", "-3");
    let revision = s.doc.revision;
    let tx = s.changes.entries[0].id.clone();
    s.drop_participant(1);
    let fresh = s.bind_session(1, "test", "Writer", None).unwrap();
    let fresh_id = fresh["actor_id"].as_str().unwrap();
    assert_ne!(fresh_id, actor);
    assert_eq!(fresh["role"], "viewer");
    // Even an identical grant does not transfer the old actor's history.
    s.set_participant(fresh_id, "contributor", &tracks, None)
        .unwrap();
    s.connection = Some(1);
    s.actor_id = fresh_id.into();
    assert_eq!(s.list_changes().unwrap()["changes"][0]["can_undo"], false);
    assert!(s.undo_change(revision, Some(&tx), None).is_err());
    assert_eq!(
        s.undo_change(revision, Some(&tx), Some(actor))
            .unwrap_err()
            .0,
        "denied"
    );

    s.connection = None;
    let rebound = s
        .bind_session(2, "test", "Renamed", first["credential"].as_str())
        .unwrap();
    assert_eq!(rebound["actor_id"], actor);
    s.actor_id = actor.into();
    s.connection = Some(2);
    assert_eq!(s.list_changes().unwrap()["changes"][0]["can_undo"], true);
    for capabilities in [vec!["edit".into()], vec!["undo".into()], vec![]] {
        s.connection = None;
        s.set_participant(actor, "contributor", &tracks, Some(&capabilities))
            .unwrap();
        s.connection = Some(2);
        assert_eq!(s.list_changes().unwrap()["changes"][0]["can_undo"], false);
        assert_eq!(
            s.undo_change(revision, Some(&tx), None).unwrap_err().0,
            "denied"
        );
        assert_eq!(s.doc.revision, revision);
        assert_eq!(s.undo.len(), 1);
    }
    s.connection = None;
    s.set_participant(actor, "contributor", &tracks, None)
        .unwrap();
    s.connection = Some(2);
    s.undo_change(revision, Some(&tx), None).unwrap();
    assert_eq!(s.doc.source, SOURCE);
}

#[test]
fn text_only_edits_and_unplaced_sources_cannot_escape_a_narrowed_grant() {
    let shared = ARRANGEMENT.replace("bass 2:1 low", "bass 2:1 riff");
    let on_a = ARRANGEMENT.replace("track:b:pan", "track:a:pan");
    for (source, from, to) in [
        (SOURCE, "-6.00", "-6"),
        (shared.as_str(), "C4 1 id first", "D4 1 id first"),
        (shared.as_str(), "C4 1 id first", "C4 1.0 id first"),
        (shared.as_str(), "G2 1", "B2 1"),
        (shared.as_str(), "tempo 110", "tempo 110.0"),
        (on_a.as_str(), "shape p 0 0 linear", "shape p 0 0.0 linear"),
    ] {
        let (_dir, mut s) = open(source, true);
        let first = s.bind_session(1, "test", "Writer", None).unwrap();
        let actor = first["actor_id"].as_str().unwrap();
        s.set_participant(actor, "editor", &[], None).unwrap();
        edit(&mut s, actor, from, to);
        let revision = s.doc.revision;
        let text = s.doc.source.clone();
        s.connection = Some(1);
        assert_eq!(
            s.list_changes().unwrap()["changes"][0]["can_undo"],
            true,
            "{from}"
        );
        s.connection = None;
        s.set_participant(actor, "contributor", &["b".into()], None)
            .unwrap();
        s.connection = Some(1);
        let row = &s.list_changes().unwrap()["changes"][0];
        assert_eq!(row["can_undo"], false, "{from}");
        assert!(row["blocked_reason"].is_string());
        assert_eq!(
            s.undo_change(revision, None, None).unwrap_err().0,
            "denied",
            "{from}"
        );
        assert_eq!(s.doc.revision, revision);
        assert_eq!(s.doc.source, text);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), text);
    }
}

#[test]
fn equivalent_project_text_still_requires_structure() {
    let (_dir, mut s) = open(SOURCE, true);
    let bound = s.bind_session(1, "test", "Editor", None).unwrap();
    let actor = bound["actor_id"].as_str().unwrap();
    s.set_participant(actor, "editor", &[], None).unwrap();
    edit(&mut s, actor, "tempo 110", "tempo 110.0");
    s.set_participant(actor, "editor", &[], Some(&["edit".into(), "undo".into()]))
        .unwrap();
    s.connection = Some(1);
    let row = &s.list_changes().unwrap()["changes"][0];
    assert_eq!(row["can_undo"], false);
    let (code, reason) = s.undo_change(s.doc.revision, None, None).unwrap_err();
    assert_eq!(code, "denied");
    assert_eq!(row["blocked_reason"], reason);
    assert_eq!(s.doc.source, SOURCE.replace("tempo 110", "tempo 110.0"));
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
    history.record("local", &original, &mix, false, Edit::default());
    history.record("agent", &mix, &mixed, false, Edit::default());
    let entries = history.current(&mixed, false);
    assert!(entries[1].patch.is_err());
    assert!(entries[1].overlap(&entries[0]).is_some());
}

const ARRANGEMENT: &str = concat!(
    "velto 1\r\ntitle \"Demo // room\"\r\ntempo 110\r\nmeter 4/4\r\nbars 4\r\n",
    "track a \"A\"\r\n  clip lead 1:1 riff uid home:lead\r\nend\r\n",
    "track b \"B\"\r\n  clip bass 2:1 low\r\nend\r\n",
    "pattern riff 1\r\n  note 1:1 C4 1 id first // keep\r\n  note 1:3 E4 1 id last\r\nend\r\n",
    "pattern low 1\r\n  note 1:1 G2 1\r\nend\r\n",
    "curve_source shape 1\r\ncurve_point shape p 0 0 linear\r\n",
    "curve_instance lane shape 0 1 track:b:pan pan_map -1 1\r\nfinish"
);

fn replay(before: &str, after: String, unrelated: impl Fn(&str) -> String) {
    let original = document(before.into(), 1);
    let edited = document(after, 2);
    let current = document(unrelated(&edited.source), 3);
    let mut history = Changes::default();
    history.record("writer", &original, &edited, true, Edit::default());
    history.record("other", &edited, &current, true, Edit::default());
    let entries = history.current(&current, true);
    assert_eq!(entries[0].overlap(&entries[1]), None);
    let patch = entries[0].patch.as_ref().unwrap();
    let rows = Rows::read(&current, true).unwrap();
    let restored = patch.apply(&current.source, &rows).unwrap();
    assert_eq!(restored, unrelated(before));
    let project = format::parse_with_id(&restored, "temporary").unwrap();
    assert!(patch.same_objects(&restored, &project, &rows));
}

#[test]
fn one_batch_restores_notes_clips_track_curve_and_project_rows_byte_for_byte() {
    let edited = ARRANGEMENT
        .replace("Demo // room", "New title")
        .replace("track a \"A\"", "track a \"Renamed\"\r\n  mute true")
        .replace("C4 1 id first", "G4 1 id first")
        .replace("bass 2:1", "bass 3:1")
        .replace("shape p 0 0", "shape p 0 0.75")
        .replace("finish", "section 3 \"Middle\"\r\nfinish");
    replay(ARRANGEMENT, edited, |s| {
        s.replace("E4 1 id last", "F4 1 id last")
            .replace("  clip lead", "  gain -4\r\n  clip lead")
    });
}

#[test]
fn moving_clips_deleting_tracks_and_expanding_chords_keep_later_edits() {
    let source = ARRANGEMENT.replace("C4 1 id first", "C4+G4 1 id first");
    let expanded = source.replace(
        "C4+G4 1 id first",
        "D4 1 id first\r\n  note 1:1 G4 1 id first_c1",
    );
    replay(&source, expanded, |s| {
        s.replace("E4 1 id last", "F4 1 id last")
    });
    let line = "  clip lead 1:1 riff uid home:lead\r\n";
    let moved = ARRANGEMENT
        .replace(line, "")
        .replace("  clip bass", &format!("{line}  clip bass"));
    replay(ARRANGEMENT, moved, |s| s.replace("tempo 110", "tempo 100"));
    let removed = ARRANGEMENT.replace(
        "track a \"A\"\r\n  clip lead 1:1 riff uid home:lead\r\nend\r\n",
        "",
    );
    replay(ARRANGEMENT, removed, |s| {
        s.replace("  clip bass", "  gain -10\r\n  clip bass")
    });
    let reordered = SOURCE.replace(
        "track a \"A\"\r\n  gain\t-6.00// lead\r\nend\r\ntrack b \"B\"\r\nend",
        "track b \"B\"\r\nend\r\ntrack a \"A\"\r\n  gain\t-6.00// lead\r\nend",
    );
    replay(SOURCE, reordered, |s| s.replace("tempo 110", "tempo 120"));
}

#[test]
fn later_source_consumers_and_routing_block_undo_with_a_specific_reason() {
    let (_dir, mut s) = open(ARRANGEMENT, true);
    edit(&mut s, "notes", "C4 1 id first", "D4 1 id first");
    edit(
        &mut s,
        "other",
        "  clip bass",
        "  clip copy 3:1 riff\r\n  clip bass",
    );
    edit(&mut s, "curve", "shape p 0 0", "shape p 0 0.8");
    edit(&mut s, "other", "lane shape 0 1", "lane shape 1 1");
    edit(
        &mut s,
        "tracks",
        "finish",
        "track bus \"Bus\"\r\nend\r\nfinish",
    );
    edit(
        &mut s,
        "other",
        "  clip lead",
        "  output bus\r\n  clip lead",
    );
    let changes = s.list_changes().unwrap()["changes"].clone();
    let rev = s.doc.revision;
    let text = s.doc.source.clone();
    for (index, actor, address) in [
        (0usize, "notes", "pattern:riff"),
        (2, "curve", "curve_source:shape"),
        (4, "tracks", "track:bus"),
    ] {
        let blocker = &changes[index + 1]["transaction_id"];
        assert_eq!(changes[index]["can_undo"], false);
        assert_eq!(changes[index]["blocked_by"], json!([blocker]));
        let (code, message) = s.undo_change(rev, None, Some(actor)).unwrap_err();
        assert_eq!(code, "conflict");
        assert!(message.contains(address), "{message}");
        assert!(message.contains(blocker.as_str().unwrap()));
        assert_eq!(changes[index]["blocked_reason"], message);
    }
    assert_eq!(s.doc.revision, rev);
    assert_eq!(s.doc.source, text);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), text);
}

#[test]
fn scoped_note_undo_rechecks_the_writer_and_preserves_the_global_stack() {
    let (_dir, mut s) = open(ARRANGEMENT, true);
    let bound = s.bind_session(1, "test", "Writer", None).unwrap();
    let actor = bound["actor_id"].as_str().unwrap();
    s.set_participant(actor, "contributor", &["a".into()], None)
        .unwrap();
    edit(&mut s, actor, "C4 1 id first", "D4 1 id first");
    edit(&mut s, "other", "E4 1 id last", "F4 1 id last");
    let both = s.doc.source.clone();
    s.actor_id = actor.into();
    s.connection = Some(1);
    let changes = s.list_changes().unwrap()["changes"].clone();
    let id = changes[0]["transaction_id"].as_str().unwrap();
    assert_eq!(changes[0]["objects"], json!(["note:riff:first"]));
    assert_eq!(changes[0]["can_undo"], true, "{changes}");
    assert_eq!(
        s.undo_change(s.doc.revision, None, Some("other"))
            .unwrap_err()
            .0,
        "denied"
    );
    assert_eq!(
        s.undo_change(s.doc.revision, Some(id), None).unwrap()["undone"],
        id
    );
    assert_eq!(
        s.doc.source,
        ARRANGEMENT.replace("E4 1 id last", "F4 1 id last")
    );
    assert_eq!(s.undo.last().map(|s| &s.source), Some(&both));
    assert!(s.redo.is_empty());
    assert_eq!(s.undo.len(), 3);
    assert_eq!(s.list_changes().unwrap()["changes"][2]["actor"], actor);
}

#[test]
fn device_bypass_and_checkpoint_use_the_same_instance_dependency() {
    let text = SOURCE
        .replace("  gain", "  insert slot 0\r\n  gain")
        .replace(
            "finish",
            "plugin_device fx a slot vst2 deadbeef - on\r\nfinish",
        );
    let bypass = text.replace(" - on", " - bypass");
    replay(&text, bypass.clone(), |s| s.replace("-6.00", "-3"));
    let checkpoint = format!(
        "plugin_state fx vst2_deadbeef 1 sha256:1:{}\r\nfinish",
        "a".repeat(64)
    );
    let first = document(text, 1);
    let second = document(bypass.clone(), 2);
    let third = document(bypass.replace("finish", &checkpoint), 3);
    let mut history = Changes::default();
    history.record("device", &first, &second, true, Edit::default());
    history.record("state", &second, &third, true, Edit::default());
    let entries = history.current(&third, true);
    assert_eq!(entries[0].overlap(&entries[1]), Some("plugin:fx"));
}

#[test]
fn matching_revision_does_not_authorize_another_file_project_or_mode() {
    let first = document(ARRANGEMENT.into(), 1);
    let mut second = document(ARRANGEMENT.replace("tempo 110", "tempo 120"), 2);
    let mut history = Changes::default();
    history.record("writer", &first, &second, true, Edit::default());
    assert_eq!(history.current(&second, true).len(), 1);
    assert!(history.current(&second, false).is_empty());
    second.file = "other.velto".into();
    assert!(history.current(&second, true).is_empty());
    second.file = first.file;
    second.project.as_mut().unwrap().id = "another".into();
    assert!(history.current(&second, true).is_empty());
}

#[test]
fn note_bound_curve_depends_on_the_source_note_and_the_placement_uid() {
    let original = document(ARRANGEMENT.into(), 1);
    let edited = document(ARRANGEMENT.replace("C4 1 id first", "G4 1 id first"), 2);
    let bound = document(edited.source.replace(
        "finish",
        "curve_instance expression shape note home:lead:first track:a:velocity expression_map 1 127\r\nfinish",
    ), 3);
    let moved = document(bound.source.replace("clip lead 1:1", "clip lead 2:1"), 4);
    let note = Patch::identify(&original, &edited, true).unwrap();
    let curve = Patch::identify(&edited, &bound, true).unwrap();
    let clip = Patch::identify(&bound, &moved, true).unwrap();
    assert_eq!(
        note.effects.overlap(&curve.effects),
        Some("note:riff:first")
    );
    assert_eq!(curve.effects.overlap(&clip.effects), Some("clip:home:lead"));
}

#[test]
fn stale_disk_blocks_the_managed_list_without_consuming_history() {
    let (_dir, mut s) = open(ARRANGEMENT, true);
    edit(&mut s, "writer", "tempo 110", "tempo 120");
    fs::write(&s.path, ARRANGEMENT).unwrap();
    let list = s.list_changes().unwrap();
    let row = &list["changes"][0];
    assert_eq!(row["can_undo"], false);
    assert!(row["blocked_reason"].as_str().unwrap().contains("disk"));
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.changes.entries.len(), 1);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), ARRANGEMENT);
}

#[test]
fn verified_desktop_rechecks_checkpoint_bytes_before_cross_actor_undo() {
    use crate::{
        model::keyboard::editor::DesktopReply, plugin_state::Snapshot,
        session::plugin_history::Target,
    };
    let (dir, mut s) = open(SOURCE, true);
    let owner = s.bind_session(2, "test", "Manager", None).unwrap();
    s.set_participant(owner["actor_id"].as_str().unwrap(), "owner", &[], None)
        .unwrap();
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(1))).unwrap();
    s.poll_editor_bindings();
    let snapshot = Snapshot {
        component: vec![1, 2, 3],
        controller: None,
    };
    let target = Target {
        instance: "rack",
        plugin: "mock_rack",
        version: 1,
    };
    s.actor_id = "writer".into();
    s.insert_plugin_state(s.doc.revision, target, snapshot.clone())
        .unwrap();
    edit(&mut s, "other", "-6.00", "-4");
    let listing = s.socket_reply(1, "gui", Some(1), json!({"op":"list_changes"}));
    let row = &listing["result"]["changes"][0];
    assert_eq!(row["can_undo"], true, "{row}");
    let request = json!({"op":"undo_change", "revision":s.doc.revision, "actor":"writer", "transaction_id":row["transaction_id"]});
    let text = s.doc.source.clone();
    // A global manager cannot borrow the verified pipe. A verified desktop
    // limited to a track cannot remove an unplaced checkpoint either.
    assert_eq!(
        s.socket_reply(2, "client", None, request.clone())["code"],
        "denied"
    );
    let desktop = crate::session::actors::DESKTOP_ID;
    s.set_participant(desktop, "owner", &["b".into()], None)
        .unwrap();
    assert_eq!(
        s.socket_reply(1, "gui", Some(1), request.clone())["code"],
        "denied"
    );
    assert_eq!(s.doc.source, text);
    s.set_participant(desktop, "owner", &[], None).unwrap();
    let key = s.plugins.index["rack"].component.to_string();
    let digest = key.rsplit_once(':').unwrap().1;
    let path = dir
        .path()
        .join(".velto-resources")
        .join(format!("{digest}.blob"));
    fs::write(&path, [1, 2, 4]).unwrap();
    let failed = s.socket_reply(1, "gui", Some(1), request.clone());
    assert_eq!(failed["ok"], false, "{failed}");
    assert_eq!(s.doc.source, text);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), text);
    assert_eq!(s.undo.len(), 2);
    fs::write(&path, &snapshot.component).unwrap();
    let ok = s.socket_reply(1, "gui", Some(1), request);
    assert_eq!(ok["ok"], true, "{ok}");
    assert_eq!(s.doc.source, SOURCE.replace("-6.00", "-4"));
    assert_eq!(s.undo.last().map(|s| &s.source), Some(&text));
    assert!(s.plugins.index.is_empty());
    assert_eq!(fs::read(path).unwrap(), snapshot.component);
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

#[test]
fn modulation_and_vca_rows_restore_only_the_owned_bytes_and_reject_stale_edits() {
    let patch = r#"modulation {"nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"sine","rate_hz":1,"amplitude":1,"phase":0}}],"connections":[{"id":"wire","source":"osc","target":"track:b:pan","depth":0.5,"inverted":false,"bypass":false}]} // preserve"#;
    let group =
        "vca g \"A // B\" 0 active live\r\n  member a\r\n  point gain p 1 -3 hold\r\nend\r\n";
    let text = SOURCE.replace("finish", &format!("{patch}\r\n{group}finish"));
    let base = document(text.clone(), 1);
    let rows = Rows::read(&base, true).unwrap();
    for key in [
        "modulation:patch",
        "vca:g:header",
        "vca:g:member:a",
        "vca:g:point:gain:p",
        "vca:g:end",
    ] {
        assert!(rows.get(key).is_some(), "{key}");
    }
    for edit in [
        text.replace(group, ""),
        text.replace("-3 hold", "-8 hold"),
        text.replace("\"depth\":0.5", "\"depth\":0.8"),
    ] {
        replay(&text, edit.clone(), |s| s.replace("-6.00", "-5"));
        let mine = document(edit, 2);
        let other = document(text.replace("-6.00", "-4"), 3);
        assert_eq!(
            rebase_draft(&base, &mine, &other).unwrap_err().0,
            "conflict"
        );
    }
    let changed = document(text.replace("-3 hold", "-8 hold"), 2);
    let dissolved = document(text.replace(group, ""), 3);
    let a = Patch::identify(&base, &changed, true).unwrap();
    let b = Patch::identify(&changed, &dissolved, true).unwrap();
    assert_eq!(a.effects.overlap(&b.effects), Some("vca:g:point:gain:p"));
    let shifted = document(text.replace("\"depth\":0.5", "\"depth\":0.1"), 2);
    let wire = Patch::identify(&base, &shifted, true).unwrap();
    assert!(wire.effects.reads.contains("track:b"));
    assert!(b.effects.reads.contains("track:a"));
    assert!(a.apply(&text, &rows).is_err());
}

#[test]
fn midi_chain_row_ids_and_order_are_track_local_dependencies() {
    let rows = "  midi_processor x transpose 4\r\n  midi_processor y velocity 80 0\r\n";
    let source = SOURCE.replace("end\r\n", &format!("{rows}end\r\n"));
    let base = document(source.clone(), 1);
    let swapped = document(
        source.replacen(
            rows,
            "  midi_processor y velocity 80 0\r\n  midi_processor x transpose 4\r\n",
            1,
        ),
        2,
    );
    let reordered = Patch::identify(&base, &swapped, true).unwrap();
    assert!(reordered.effects.objects.contains("track:a:midi_chain"));
    let index = Rows::read(&swapped, true).unwrap();
    assert!(index.get("track:a:midi_processor:x").is_some());
    assert!(index.get("track:b:midi_processor:x").is_some());
    assert_eq!(reordered.apply(&swapped.source, &index).unwrap(), source);
    let first = document(source.replacen("velocity 80", "velocity 90", 1), 2);
    let second = document(
        source
            .replace("velocity 80", "velocity 70")
            .replacen("velocity 70", "velocity 80", 1),
        2,
    );
    let same = Patch::identify(&base, &first, true).unwrap();
    let other = Patch::identify(&base, &second, true).unwrap();
    assert!(reordered.effects.overlap(&same.effects).is_some());
    assert!(reordered.effects.overlap(&other.effects).is_none());
}

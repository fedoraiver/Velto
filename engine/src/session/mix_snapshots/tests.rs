//! Synthetic text and temporary workspaces only. No playback, device or plug-in calls.
use crate::{
    api::Command,
    edit, format,
    model::mix_snapshots::{Comparison, Edit},
    package_workspace::Workspace,
    project_lock::ProjectLock,
    session::{Outcome, Session, files},
};
use serde_json::{Value, json};
use std::fs;

const SOURCE: &str = r#"velto 1 id demo
title "Mix"
tempo 120
meter 4/4
bars 4
track a "Same"
  gain -4.00// lead
  pan 0.125
  point gain fade 1 -2 linear
  clip c 1:1 riff
end
track track1 "Same"
  mute true
end
track extra "Other"
  gain -7.00
end
pattern riff 1
  note 1:1 C4 1 80
end
finish"#;

fn session() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mix.velto");
    fs::write(&path, SOURCE.replace('\n', "\r\n")).unwrap();
    let s = Session::open(path.canonicalize().unwrap(), dir.path().join("test.json"));
    assert_eq!(s.doc.error, None);
    (dir, s)
}

fn run(s: &mut Session, mut value: Value) -> Outcome<Value> {
    if value.get("revision").is_none() {
        value["revision"] = s.doc.revision.into();
    }
    s.execute(serde_json::from_value(value).unwrap())
}

fn save(id: &str) -> Value {
    json!({"op":"edit_mix_snapshot","action":"save","id":id,"name":id,"tracks":["track1","a"]})
}

fn recall(id: &str) -> Value {
    json!({"op":"edit_mix_snapshot","action":"recall","id":id})
}

#[test]
fn catalog_and_document_expose_the_same_snapshot_contract() {
    let catalog = crate::api::describe();
    let tool = catalog["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "edit_mix_snapshot")
        .unwrap();
    let fields = &tool["inputSchema"]["properties"];
    assert_eq!(
        fields["action"]["enum"],
        json!(["save", "rename", "recall", "delete"])
    );
    for key in ["revision", "action", "id", "name", "tracks"] {
        assert!(fields[key].is_object(), "{key}");
    }
    for key in ["gain_db", "mix_uid", "plugin_device", "path", "source"] {
        let mut request = save("A");
        request["revision"] = 1.into();
        request[key] = "unexpected".into();
        assert!(serde_json::from_value::<Command>(request).is_err(), "{key}");
    }
    let (_dir, mut s) = session();
    run(&mut s, save("A")).unwrap();
    let action = s
        .automation
        .describe("velto.edit_mix_snapshot", false)
        .unwrap();
    assert_eq!(action["permissions"], json!(["project.write"]));
    assert_eq!(action["undo"], "single");
    assert_eq!(action["inputSchema"], tool["inputSchema"]);
    let events = s
        .automation
        .changes(Some(0), Some(vec!["project".into()]), None, None, false)
        .unwrap();
    assert_eq!(
        events["events"].as_array().unwrap().last().unwrap()["operation"],
        "edit_mix_snapshot"
    );
    let document = serde_json::to_value(&s.doc).unwrap();
    let p = &document["project"];
    let first = &p["mix_snapshots"][0]["tracks"][0];
    assert_eq!(first["track"], "a");
    assert_eq!(first["mix_uid"], p["tracks"][0]["mix_uid"]);
    assert_eq!(first["gain_db"], -4.);
    assert_eq!(first["pan"], 0.125);
    assert_eq!(first["mute"], false);
    assert_eq!(first["solo"], false);
}

#[test]
fn preview_switch_and_undo_preserve_unselected_tracks_and_automation() {
    let (_dir, mut s) = session();
    let original = s.doc.source.clone();
    let preview = run(
        &mut s,
        json!({"op":"preview_transaction","edits":[save("A")]}),
    )
    .unwrap();
    assert_eq!(s.doc.source, original);
    run(&mut s, save("A")).unwrap();
    assert_eq!(s.doc.source, preview["source"]);
    assert_eq!(s.project().unwrap().tracks[2].mix_uid, None);
    run(
        &mut s,
        json!({"op":"set_track","track":"a","gain":-90,"pan":-1,"mute":true}),
    )
    .unwrap();
    run(
        &mut s,
        json!({"op":"set_track","track":"track1","gain":12,"pan":1,"solo":true}),
    )
    .unwrap();
    run(&mut s, save("B")).unwrap();
    run(
        &mut s,
        json!({"op":"edit_track","action":"update","track":"a","name":"Lead","position":2}),
    )
    .unwrap();
    run(
        &mut s,
        json!({"op":"set_track","track":"extra","gain":-3,"solo":true}),
    )
    .unwrap();
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    let undo = s.undo.len();
    s.state.master_gain = -5.;
    s.state.beat = 2.;
    let selected = s.state.track.clone();
    run(&mut s, recall("A")).unwrap();
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), undo + 1);
    assert_eq!((s.state.master_gain, s.state.beat), (-5., 2.));
    assert_eq!(s.state.track, selected);
    let tracks = &s.project().unwrap().tracks;
    assert_eq!(tracks[0].id, "track1");
    assert!(tracks[0].mute && !tracks[0].solo);
    assert_eq!((tracks[0].gain_db, tracks[0].pan), (-6., 0.));
    assert_eq!(tracks[1].id, "extra");
    assert!(tracks[1].solo && tracks[1].gain_db == -3.);
    assert_eq!(tracks[2].name, "Lead");
    assert!(!tracks[2].mute && !tracks[2].solo);
    assert_eq!((tracks[2].gain_db, tracks[2].pan), (-4., 0.125));
    assert!(s.doc.source.contains("gain -4// lead\r\n"));
    assert!(s.doc.source.contains("point gain fade 1 -2 linear\r\n"));
    assert!(s.doc.source.contains("clip c 1:1 riff\r\n"));
    assert!(!s.doc.source.replace("\r\n", "").contains('\n'));
    let after = s.doc.source.clone();
    let undo = run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(undo["history"]["edit"]["operation"], "recall_mix_snapshot");
    assert_eq!(
        undo["history"]["edit"]["targets"],
        json!(["mix_snapshot:A"])
    );
    assert_eq!(s.doc.source, before);
    let revision = s.doc.revision;
    run(&mut s, recall("B")).unwrap();
    assert_eq!(s.doc.revision, revision);
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(s.doc.source, after);
    run(&mut s, recall("B")).unwrap();
    assert!(s.project().unwrap().tracks[0].solo);
    assert!(s.project().unwrap().tracks[2].mute);
}

#[test]
fn package_reopens_with_named_snapshots_and_deletion_is_undoable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("test.veltopack");
    files::write_package(&path, SOURCE, None, || Ok(())).unwrap();
    let open = || {
        let lease = ProjectLock::acquire(&path).unwrap();
        let workspace = Workspace::open(&path).unwrap();
        let mut s = Session::open(workspace.project().to_owned(), dir.path().join("test.json"));
        s.attach_project(path.clone(), lease, Some(workspace), None, 0);
        s
    };
    let name = r#"Room // "One" \ Two"#;
    {
        let mut s = open();
        run(&mut s, save("A")).unwrap();
        run(&mut s, json!({"op":"set_track","track":"a","pan":1})).unwrap();
        run(&mut s, save("B")).unwrap();
        run(
            &mut s,
            json!({"op":"edit_mix_snapshot","action":"rename","id":"A","name":name}),
        )
        .unwrap();
        s.save_package(s.doc.revision).unwrap();
    }
    let mut s = open();
    let saved = &s.project().unwrap().mix_snapshots;
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].name, name);
    run(&mut s, recall("A")).unwrap();
    assert_eq!(s.project().unwrap().tracks[0].pan, 0.125);
    let before = s.doc.source.clone();
    run(
        &mut s,
        json!({"op":"edit_mix_snapshot","action":"delete","id":"A"}),
    )
    .unwrap();
    assert_eq!(s.project().unwrap().mix_snapshots[0].id, "B");
    assert_eq!(s.project().unwrap().tracks[0].pan, 0.125);
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, before);
}

#[test]
fn partial_recall_leaves_unsaved_linked_tracks_unchanged() {
    let source = r#"velto 1 id demo
title "Linked mix"
tempo 120
meter 4/4
bars 2
track_group pair active gain,pan,mute,solo b a
track a "Twin"
  mix_uid strip_a
  gain -10
  pan -0.25
  mute true
end
track b "Twin"
  gain -6.00 // keep
  pan 0.5
  mute true
end
mix_snapshot snap 1 "Only A"
mix_track snap a strip_a -8 0 false true
finish"#;
    let project = format::parse(source).unwrap();

    // The same controls in an ordinary edit propagate to the other strip.
    let linked = edit::parameters::mix(
        &project,
        source,
        "a",
        Some(false),
        Some(true),
        Some(-8.),
        Some(0.),
    )
    .unwrap();
    let linked = format::parse(&linked.source).unwrap();
    let peer = &linked.tracks[1];
    assert_eq!(
        (peer.gain_db, peer.pan, peer.mute, peer.solo),
        (-4., 0.75, false, true)
    );

    let request: Edit = serde_json::from_value(json!({
        "revision":1, "action":"recall", "id":"snap"
    }))
    .unwrap();
    let recalled = edit::mix_snapshots::apply(&project, source, &request).unwrap();
    let after = format::parse(&recalled.source).unwrap();
    let saved = &after.tracks[0];
    assert_eq!(
        (saved.gain_db, saved.pan, saved.mute, saved.solo),
        (-8., 0., false, true)
    );
    assert!(after.track_groups[0].same_definition(&project.track_groups[0]));
    assert_eq!(saved.mix_uid, project.tracks[0].mix_uid);
    let untouched = &source[source.find("track b ").unwrap()..];
    assert!(recalled.source.ends_with(untouched));
}

#[test]
fn removed_or_recreated_track_blocks_the_entire_recall() {
    let (_dir, mut s) = session();
    run(&mut s, save("old")).unwrap();
    run(&mut s, json!({"op":"set_track","track":"a","pan":1})).unwrap();
    run(
        &mut s,
        json!({"op":"edit_track","action":"delete","track":"track1"}),
    )
    .unwrap();
    for stage in 0..3 {
        if stage == 1 {
            run(
                &mut s,
                json!({"op":"edit_track","action":"duplicate","track":"a","name":"Same"}),
            )
            .unwrap();
            let duplicate = &s.project().unwrap().tracks[1];
            assert_eq!(duplicate.id, "track1");
            assert!(duplicate.mix_uid.is_none());
        } else if stage == 2 {
            run(&mut s, save("new")).unwrap();
        }
        let p = s.project().unwrap();
        let rows = p.mix_snapshots[0].compare(p);
        assert!(rows.iter().any(|row| match row {
            Comparison::Missing(_) => stage == 0,
            Comparison::Replaced(_, _) => stage != 0,
            _ => false,
        }));
        let before = (s.doc.revision, s.doc.source.clone(), s.undo.len());
        assert_eq!(run(&mut s, recall("old")).unwrap_err().0, "invalid");
        assert_eq!((s.doc.revision, s.doc.source.clone(), s.undo.len()), before);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before.1);
    }
}

#[test]
fn scoped_edits_cannot_recall_a_global_mix_directly_or_in_a_batch() {
    let (_dir, mut s) = session();
    run(&mut s, save("A")).unwrap();
    let path = s.path.clone();
    let lease = ProjectLock::acquire(&path).unwrap();
    s.attach_project(
        path,
        lease,
        None,
        Some(("test".into(), "private".into())),
        0,
    );
    s.actor_desktop().unwrap();
    let bound = s.bind_session(1, "test", "Writer", None).unwrap();
    let actor = bound["actor_id"].as_str().unwrap();
    let revision = s.doc.revision;
    let mut direct = recall("A");
    direct["revision"] = revision.into();
    for request in [
        direct,
        json!({"op":"preview_transaction","revision":revision,"edits":[recall("A")]}),
        json!({"op":"transaction","revision":revision,"edits":[
            {"op":"set_track","track":"a","pan":1},recall("A")
        ]}),
    ] {
        let command: Command = serde_json::from_value(request).unwrap();
        s.set_participant(actor, "editor", &["a".into()], None)
            .unwrap();
        assert_eq!(s.check_participant(1, &command).unwrap_err().0, "denied");
        s.set_participant(actor, "editor", &[], Some(&["edit".into()]))
            .unwrap();
        assert_eq!(s.check_participant(1, &command).unwrap_err().0, "denied");
        s.set_participant(
            actor,
            "editor",
            &[],
            Some(&["structure".into(), "propose".into()]),
        )
        .unwrap();
        assert_eq!(s.check_participant(1, &command).unwrap_err().0, "denied");
        s.set_participant(actor, "editor", &[], None).unwrap();
        s.check_participant(1, &command).unwrap();
    }
    assert_eq!(s.doc.revision, revision);
}

#[test]
fn managed_history_preserves_snapshot_rows_and_protects_identity_after_scope_changes() {
    let (_dir, mut s) = session();
    let path = s.path.clone();
    let lease = ProjectLock::acquire(&path).unwrap();
    s.attach_project(
        path,
        lease,
        None,
        Some(("test".into(), "private".into())),
        0,
    );
    s.actor_desktop().unwrap();
    let bound = s.bind_session(1, "test", "Writer", None).unwrap();
    let actor = bound["actor_id"].as_str().unwrap();
    s.set_participant(actor, "editor", &[], None).unwrap();
    s.actor_id = actor.into();
    let original = s.doc.clone();
    run(&mut s, save("A")).unwrap();
    let saved = s.doc.clone();
    let desktop = s.enter_client_context(1);
    let changes = s.list_changes().unwrap();
    let entry = &changes["changes"][0];
    assert_eq!(entry["can_undo"], true, "{changes}");
    assert_eq!(
        entry["objects"],
        json!([
            "mix_snapshot:A",
            "mix_track:A:a",
            "mix_track:A:track1",
            "track:a:mix_uid",
            "track:track1:mix_uid"
        ])
    );
    s.leave_client_context(1, desktop);
    run(&mut s, save("B")).unwrap();
    let desktop = s.enter_client_context(1);
    let changes = s.list_changes().unwrap();
    assert_eq!(
        changes["changes"][0]["blocked_by"],
        json!([changes["changes"][1]["transaction_id"]])
    );
    assert_eq!(changes["changes"][1]["can_undo"], true);
    s.leave_client_context(1, desktop);
    s.set_participant(
        actor,
        "editor",
        &[],
        Some(&["edit".into(), "propose".into(), "undo".into()]),
    )
    .unwrap();
    for source in [
        saved.source.replace("mix_uid mix_1", "mix_uid other"),
        saved.source.replace("mix_uid mix_1", "mix_uid   mix_1"),
        saved
            .source
            .replace("mix_snapshot A 2", "mix_snapshot A  2"),
        saved.source.replace("mix_track A a", "mix_track A   a"),
    ] {
        assert_ne!(source, saved.source);
        let mut changed = saved.clone();
        changed.project = Some(format::parse(&source).unwrap());
        changed.source = source;
        assert_eq!(
            s.check_draft_text(actor, &saved, &changed, true)
                .unwrap_err()
                .0,
            "denied"
        );
    }
    assert_eq!(
        s.check_draft_text(actor, &original, &saved, true)
            .unwrap_err()
            .0,
        "denied"
    );
    let desktop = s.enter_client_context(1);
    assert_eq!(
        s.undo_change(s.doc.revision, None, None).unwrap_err().0,
        "denied"
    );
    s.leave_client_context(1, desktop);
    assert_eq!(s.project().unwrap().mix_snapshots.len(), 2);
}

#[test]
fn malformed_requests_and_stale_writes_leave_the_original_intact() {
    let (_dir, mut s) = session();
    run(&mut s, save("A")).unwrap();
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    for request in [
        save("A"),
        recall("unknown"),
        json!({"op":"edit_mix_snapshot","action":"save","id":"B","name":" "}),
        json!({"op":"edit_mix_snapshot","action":"save","id":"B","name":"x","tracks":[]}),
        json!({"op":"edit_mix_snapshot","action":"save","id":"B","name":"x","tracks":["a","a"]}),
        json!({"op":"edit_mix_snapshot","action":"save","id":"B","name":"x","tracks":["a","gone"]}),
        json!({"op":"edit_mix_snapshot","action":"recall","id":"A","tracks":["a"]}),
        json!({"op":"edit_mix_snapshot","action":"delete","id":"A","name":"a"}),
        json!({"op":"transaction","edits":[{"op":"set_track","track":"a","gain":1},recall("bad")]}),
    ] {
        assert_eq!(run(&mut s, request).unwrap_err().0, "invalid");
    }
    let mut stale = save("B");
    stale["revision"] = (revision - 1).into();
    assert_eq!(run(&mut s, stale).unwrap_err().0, "conflict");
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.doc.source, before);
    fs::write(&s.path, "external").unwrap();
    assert_eq!(run(&mut s, save("B")).unwrap_err().0, "conflict");
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external");
}

#[test]
fn syntax_rejects_ambiguous_or_corrupt_rows_but_allows_a_missing_track() {
    let valid = "mix_snapshot A 1 \"Room\"\nmix_track A a u -6 0 false false\n";
    let parse = |rows: &str| format::parse(&SOURCE.replace("finish", &format!("{rows}finish")));
    assert!(parse(valid).is_ok());
    assert!(parse(&valid.replace("A a", "A absent")).is_ok());
    for rows in [
        valid.repeat(2),
        valid.replace("A 1", "A 0"),
        valid.replace("A 1", "A 2"),
        valid.replace("A a", "B a"),
        valid.replace("-6", "NaN"),
        valid.replace("-6", "13"),
        valid.replace(" 0 ", " 1.1 "),
        valid.replace("false false", "true true"),
        valid.replace("false false", "true false extra"),
        valid.replace("Room", " "),
        valid.replace("A 1", "A 2") + "mix_track A a other 0 0 true false\n",
        valid.replace("A 1", "A 2") + "mix_track A b u 0 0 true false\n",
    ] {
        assert!(parse(&rows).is_err(), "{rows}");
    }
    let duplicate = SOURCE.replacen("end\n", "mix_uid dupe\nend\n", 2);
    assert!(
        format::parse(&duplicate)
            .unwrap_err()
            .contains("Duplicate track mix UID")
    );
}

#[test]
fn default_scope_captures_base_values_once_and_never_inherits_hidden_solo() {
    let (_dir, mut s) = session();
    let save = json!({"op":"edit_mix_snapshot","action":"save","id":"all","name":"All"});
    run(&mut s, save).unwrap();
    let p = s.project().unwrap();
    let snapshot = &p.mix_snapshots[0];
    assert_eq!(snapshot.tracks.len(), 3);
    assert_eq!(snapshot.tracks[0].gain_db, -4.);
    assert!(p.tracks.iter().all(|track| track.mix_uid.is_some()));
    let original = s.doc.source.clone();
    run(&mut s, recall("all")).unwrap();
    assert_eq!(s.doc.source, original);
    let changed = original.replace("gain -4.00", "solo true\r\n  mute true\r\n  gain -4.00");
    run(&mut s, json!({"op":"apply","source":changed})).unwrap();
    run(&mut s, recall("all")).unwrap();
    let track = &s.project().unwrap().tracks[0];
    assert!(!track.solo && !track.mute);
    assert!(
        s.doc
            .source
            .contains("solo false\r\n  mute false\r\n  gain -4.00// lead")
    );
}

#[test]
fn edits_preserve_comments_routes_media_and_inert_plugin_declarations() {
    let source = SOURCE
        .replace(
            "gain -4.00",
            "insert slot 0\n  send room pre extra -7\n  gain -4.00",
        )
        .replace(
            "finish",
            concat!(
                "media mic \"pool//file.wav\" 12 // reference\n",
                "plugin_device rack a slot clap org.example.Rack - bypass\n",
                "mix_snapshot A  1  \"Old // Name\"// title\n",
                "  // detail\n",
                "  mix_track A a uid -4 0.125 false false // row\nfinish"
            ),
        )
        .replace("pan 0.125", "mix_uid uid\n  pan 0.125");
    let apply = |source: &str, action, name| {
        let project = format::parse(source).unwrap();
        let request: Edit = serde_json::from_value(json!({
            "revision":1, "action":action, "id":"A", "name":name
        }))
        .unwrap();
        edit::mix_snapshots::apply(&project, source, &request)
            .unwrap()
            .source
    };
    let changed = source.replace("gain -4.00", "gain 2");
    let recalled = apply(&changed, "recall", None);
    assert_eq!(recalled, source.replace("gain -4.00", "gain -4"));
    let renamed = apply(&recalled, "rename", Some("New"));
    assert!(renamed.contains("mix_snapshot A  1  \"New\"// title"));
    let deleted = apply(&renamed, "delete", None);
    assert!(deleted.contains("// title\n  // detail\n   // row\nfinish"));
    assert!(format::parse(&deleted).unwrap().mix_snapshots.is_empty());
}

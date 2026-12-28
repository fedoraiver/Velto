//! Exercise the actual JSON commands, project file, selection and shared history together.
use super::*;
use std::fs;

#[path = "key_map_tests.rs"]
mod key_map;
#[path = "media_tests.rs"]
mod media;
#[path = "media_placement_tests.rs"]
mod media_placements;
#[path = "parameter_tests.rs"]
mod parameters;
#[path = "range_tests.rs"]
mod ranges;
#[path = "routing_tests.rs"]
mod routing;
#[path = "split_tests.rs"]
mod split_actions;
#[path = "warp_tests.rs"]
mod warp;

const SOURCE: &str = r#"velto 1
title "Working copy"
meter 4/4
tempo 112
bars 12

track    keys "Name // \"One\" \\ room"// header
  sound sine// wave
  clip verse 1:1 riff repeat 2 transpose 12 // arrangement
end// keys
track master "Group"
  clip verse 4:1 riff
end
pattern riff 1
  note 1:2.125 C4+E4 1 70 // chord
  step C3 "x.x." 90// steps
  note 1:4   F3 0.75   // keep this
end
finish"#;

fn session() -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("edit.velto");
    fs::write(&path, SOURCE.replace('\n', "\r\n")).unwrap();
    let s = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(s.doc.error, None);
    (s, dir)
}

#[test]
fn occurrence_ids_survive_detachment_sorting_insertions_deletions_and_cross_track_moves() {
    let (mut s, _dir) = session();
    let initial = s.project().unwrap().tracks[0].clips[0].clone();
    assert_ne!(initial.notes[1].id, initial.notes[6].id);
    assert_eq!(initial.notes[1].source_id, initial.notes[6].source_id);
    let id = &initial.notes[6].id;
    save(
        &mut s,
        json!({"op":"edit_note","action":"update","track":"keys","clip":initial.uid,
        "note_id":id,"start":0.25,"midi":64}),
    );
    let changed = &s.project().unwrap().tracks[0].clips[0];
    assert_eq!(&changed.notes[1].id, id);
    assert_ne!(changed.notes[1].source_id, initial.notes[6].source_id);
    save(
        &mut s,
        json!({"op":"edit_note","action":"delete","track":"keys","clip":"verse",
        "note_id":initial.notes[0].id}),
    );
    save(
        &mut s,
        json!({"op":"edit_note","action":"add","track":"keys","clip":"verse",
        "start":0.,"midi":49}),
    );
    save(
        &mut s,
        json!({"op":"edit_clip","action":"update","track":"keys","clip":"verse",
        "target_track":"master","start":1.}),
    );
    save(
        &mut s,
        json!({"op":"edit_note","action":"update","track":"master","clip":initial.uid,
        "note_id":id,"velocity":77}),
    );
    let reloaded = format::parse(&fs::read_to_string(&s.path).unwrap()).unwrap();
    let moved = &reloaded.tracks[1].clips[1];
    assert_eq!(moved.uid, initial.uid);
    assert_ne!(moved.id, initial.id);
    s.execute(Command::Select {
        track: "master".into(),
        clip: Some(initial.uid.clone()),
    })
    .unwrap();
    assert_eq!(s.state.clip.as_ref(), Some(&moved.id));
    assert!(
        s.execute(Command::Select {
            track: "keys".into(),
            clip: Some(initial.uid.clone())
        })
        .is_err()
    );
    assert_eq!(s.state.clip.as_ref(), Some(&moved.id));
    let updated = moved.notes.iter().find(|n| &n.id == id).unwrap();
    assert_eq!(
        (updated.velocity, updated.start, updated.midi),
        (77, 0.25, 64)
    );
    save(
        &mut s,
        json!({"op":"edit_track","action":"duplicate","track":"master"}),
    );
    let tracks = &s.project().unwrap().tracks;
    assert_ne!(tracks[1].clips[1].uid, tracks[2].clips[1].uid);
}

#[test]
fn pattern_scope_addresses_original_in_all_placements() {
    let (mut s, _dir) = session();
    let initial = s.project().unwrap().tracks[0].clips[0].clone();
    let note = &initial.notes[6];
    save(
        &mut s,
        json!({"op":"edit_note","action":"update","track":"keys","clip":"verse",
        "note_id":note.id,"scope":"pattern","midi":62,"start":0.75,"velocity":88}),
    );
    let tracks = &s.project().unwrap().tracks;
    for (clip, pitch, count) in [(&tracks[0].clips[0], 74, 2), (&tracks[1].clips[0], 62, 1)] {
        let events = clip
            .notes
            .iter()
            .filter(|n| n.source_id == note.source_id)
            .collect::<Vec<_>>();
        assert_eq!(events.len(), count);
        assert!(
            events
                .iter()
                .all(|n| (n.velocity, n.midi, n.start % 4.) == (88, pitch, 0.75))
        );
    }
    let source = s.doc.source.clone();
    let reply = send(
        &mut s,
        json!({"op":"edit_note","action":"update","track":"keys","clip":"verse",
        "note_id":note.source_id,"scope":"pattern","midi":125}),
    );
    assert_eq!(reply["code"], "invalid");
    assert_eq!(s.doc.source, source);
    save(
        &mut s,
        json!({"op":"edit_note","action":"delete","track":"keys","clip":"verse",
        "note_id":note.source_id,"scope":"pattern"}),
    );
    assert_eq!(s.project().unwrap().tracks[0].clips[0].notes.len(), 8);
}

#[test]
fn transaction_preview_commit_conflicts_and_single_undo() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let ids = s.project().unwrap().tracks[0].clips[0]
        .notes
        .iter()
        .map(|n| n.id.clone())
        .collect::<Vec<_>>();
    let mut edits = vec![
        json!({"op":"set_tempo","tempo":138.}),
        json!({"op":"set_track","track":"master","pan":0.25}),
    ];
    for (i, id) in ids.iter().enumerate() {
        edits.push(json!({"op":"edit_note","action":"update","track":"keys","clip":"verse","note_id":id,"velocity":i+5}));
    }
    let preview = s.transaction(revision, edits.clone(), true).unwrap();
    assert_eq!(preview["revision"], revision);
    assert_eq!(preview["count"], 12);
    assert_eq!(preview["project"]["tempo"], 138.);
    assert!(s.undo.is_empty());
    assert_eq!(s.doc.source, original);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    let mut bad = edits.clone();
    bad.push(
        json!({"op":"edit_note","action":"delete","track":"keys","clip":"verse","note_id":"wrong"}),
    );
    assert!(s.transaction(revision, bad, false).is_err());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    let result = s.transaction(revision, edits.clone(), false).unwrap();
    assert_eq!(result["revision"], revision + 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(preview["source"], s.doc.source);
    assert_eq!(
        s.transaction(revision, edits, false).unwrap_err().0,
        "conflict"
    );
    let updated = &s.project().unwrap().tracks[0].clips[0].notes;
    for (i, n) in updated.iter().enumerate() {
        assert_eq!((&n.id, n.velocity), (&ids[i], (i + 5) as u8));
    }
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    for invalid in [
        vec![],
        vec![json!({"op":"play"})],
        vec![json!({"op":"set_tempo","revision":revision,"tempo":120})],
    ] {
        assert!(s.transaction(s.doc.revision, invalid, false).is_err());
    }
    fs::write(&s.path, "external").unwrap();
    for preview in [true, false] {
        assert_eq!(
            s.transaction(
                s.doc.revision,
                vec![json!({"op":"set_tempo","tempo":140})],
                preview
            )
            .unwrap_err()
            .0,
            "conflict"
        );
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external");
}

#[test]
fn additions_after_a_delete_do_not_reuse_an_id_from_an_earlier_stage() {
    let (mut s, _dir) = session();
    let old = &s.project().unwrap().tracks[0].clips[0].notes[0].id;
    let add = json!({"op":"edit_note","track":"keys","clip":"verse",
        "action":"add","midi":72,"start":0.25});
    let edits = vec![
        add.clone(),
        json!({"op":"set_tempo","tempo":125}),
        json!({"op":"edit_note","track":"keys","clip":"verse",
            "action":"delete","note_id":old}),
        json!({"op":"set_track","track":"keys","pan":0.5}),
        add,
    ];
    let preview = s.transaction(s.doc.revision, edits.clone(), true).unwrap();
    s.transaction(s.doc.revision, edits, false).unwrap();
    assert_eq!(preview["source"], s.doc.source);
    let notes = &s.project().unwrap().tracks[0].clips[0].notes;
    assert_eq!(notes.len(), 11);
    assert_eq!(notes[0].start, notes[1].start);
    assert_ne!(notes[0].id, notes[1].id);
}

#[test]
fn coincident_legacy_notes_keep_their_ids_and_unrelated_source_bytes() {
    let (mut s, _dir) = session();
    let rows = "  note 1:4   F3 0.75   // first\r\n  note 1:4 F3 0.25 81 // second";
    let text = s
        .doc
        .source
        .replace("  note 1:4   F3 0.75   // keep this", rows);
    save(&mut s, json!({"op":"apply","source":text}));
    let notes = &s.project().unwrap().tracks[1].clips[0].notes;
    let (first, second) = (notes[4].id.clone(), notes[5].id.clone());
    assert_ne!(first, second);
    save(
        &mut s,
        json!({"op":"edit_note","track":"master","clip":"verse",
        "scope":"pattern","action":"update","index":1,"velocity":45}),
    );
    assert!(s.doc.source.contains(rows));
    save(
        &mut s,
        json!({"op":"edit_note","track":"master","clip":"verse",
        "scope":"pattern","action":"delete","note_id":first}),
    );
    let survivor = &s.project().unwrap().tracks[1].clips[0].notes[4];
    assert_eq!(survivor.id, second);
    assert_eq!(survivor.velocity, 81);
    assert!(s.doc.source.contains("// first\r\n"));
    assert!(s.doc.source.contains("// second\r\n"));
}

#[test]
fn many_note_changes_take_one_stage_and_keep_source_identities() {
    let (mut s, _dir) = session();
    let text = s.doc.source.replace("x.x.", &"x".repeat(2048));
    save(&mut s, json!({"op":"apply","source":text}));
    let notes = &s.project().unwrap().tracks[0].clips[0].notes;
    let edits = notes
        .iter()
        .take(4096)
        .map(|n| {
            json!({"op":"edit_note","track":"keys","clip":"verse",
        "action":"update","note_id":n.id,"velocity":99})
        })
        .collect();
    s.transaction(s.doc.revision, edits, false).unwrap();
    let updated = &s.project().unwrap().tracks[0].clips[0].notes;
    assert!(updated[..4096].iter().all(|n| n.velocity == 99));
    assert!(updated[4096..].iter().all(|n| n.velocity != 99));
}

fn send(s: &mut Session, mut request: Value) -> Value {
    if request.get("revision").is_none() {
        request["revision"] = s.doc.revision.into();
    }
    serde_json::from_str(&s.dispatch(serde_json::from_value(request).unwrap())).unwrap()
}

fn save(s: &mut Session, request: Value) {
    let revision = s.doc.revision;
    let reply = send(s, request);
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), s.doc.source);
    assert!(!s.doc.source.replace("\r\n", "").contains('\n'));
    assert!(s.doc.error.is_none());
}

#[test]
fn rename_reorder_duplicate_and_delete_keep_comments_and_selection() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    let name = r#"Room // "two" \ hall"#;
    save(
        &mut s,
        json!({"op":"edit_track","action":"update","track":"keys","position":1,
        "name":name,"color":"#0123ff","sound":"saw"}),
    );
    let track = &s.project().unwrap().tracks[1];
    assert_eq!(track.name, name);
    assert_eq!(track.color, [1, 35, 255]);
    assert!(s.doc.source.contains("sound saw// wave"));
    assert!(s.doc.source.contains(r#""// header"#));
    assert_eq!(s.state.clip.as_deref(), Some("verse"));
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    save(&mut s, json!({"op":"redo"}));
    save(
        &mut s,
        json!({"op":"edit_track","action":"duplicate","track":"keys","position":0}),
    );
    let copy = &s.project().unwrap().tracks[0];
    assert_eq!(copy.name, format!("{name} copy"));
    assert_eq!(s.state.track.as_ref(), Some(&copy.id));
    assert_eq!(copy.clips[0].notes.len(), 10);
    let id = copy.id.clone();
    save(
        &mut s,
        json!({"op":"edit_track","action":"delete","track":id}),
    );
    assert_eq!(s.project().unwrap().tracks.len(), 2);
    assert_eq!(s.doc.source.matches("// header").count(), 2);
    save(
        &mut s,
        json!({"op":"edit_track","action":"add","name":"Drums","sound":"noise"}),
    );
    assert_eq!(s.project().unwrap().tracks[2].name, "Drums");
    assert_eq!(s.state.clip, None);
}

#[test]
fn move_duplicate_resize_and_split_placements() {
    let (mut s, _dir) = session();
    save(
        &mut s,
        json!({"op":"edit_clip","action":"update","track":"keys","clip":"verse",
        "start":6.5,"target_track":"master"}),
    );
    let project = s.project().unwrap();
    assert!(project.tracks[0].clips.is_empty());
    let moved = &project.tracks[1].clips[1];
    assert_eq!(moved.start, 6.5);
    assert_ne!(moved.id, "verse");
    assert_eq!(s.state.clip.as_ref(), Some(&moved.id));
    assert!(
        s.doc
            .source
            .contains("2:3.5 riff repeat 2 transpose 12 uid keys:verse // arrangement\r\n")
    );
    assert_eq!(s.doc.source.matches("// arrangement").count(), 1);
    save(
        &mut s,
        json!({"op":"edit_clip","action":"duplicate","track":"master","clip":"verse",
        "target_track":"keys","bars":2,"transpose":12}),
    );
    let dup = &s.project().unwrap().tracks[0].clips[0];
    assert_eq!((dup.start, dup.length, dup.notes[0].midi), (16., 8., 60));
    let id = dup.id.clone();
    save(
        &mut s,
        json!({"op":"edit_note","action":"add","track":"keys","clip":id,
        "start":3.5,"midi":66,"length":2.}),
    );
    save(
        &mut s,
        json!({"op":"edit_clip","action":"split","track":"keys","clip":id,"bars":1}),
    );
    let clips = &s.project().unwrap().tracks[0].clips;
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0].length, 4.);
    assert_eq!(clips[0].notes.last().unwrap().length, 0.5);
    assert_eq!(clips[1].start, 20.);
    let n = &clips[1].notes[0];
    assert_eq!((n.start, n.midi, n.length), (0., 66, 1.5));
    save(
        &mut s,
        json!({"op":"edit_clip","action":"delete","track":"keys","clip":id}),
    );
    save(
        &mut s,
        json!({"op":"edit_clip","action":"add","track":"keys","start":2.5,"bars":3}),
    );
    let clip = &s.project().unwrap().tracks[0].clips[1];
    assert!(clip.notes.is_empty());
    assert_eq!((clip.start, clip.length), (2.5, 12.));
    assert_eq!(s.state.clip.as_ref(), Some(&clip.id));
}

#[test]
fn expanded_multi_note_edit_detaches_once_and_keeps_other_placements() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    save(
        &mut s,
        json!({"op":"edit_note","action":"update","track":"keys","clip":"verse",
        "indices":[6,7],"start":5.25,"midi":74,"velocity":95,"length":0.25}),
    );
    let project = s.project().unwrap();
    let edited = &project.tracks[0].clips[0];
    assert_ne!(edited.pattern, "riff");
    assert_eq!(edited.notes[1].midi, 72);
    assert_eq!(edited.notes[6].midi, 74);
    let n = &edited.notes[7];
    assert_eq!(
        (n.start, n.length, n.velocity, n.midi),
        (5.25, 0.25, 95, 78)
    );
    let previous = &project.tracks[1].clips[0];
    assert_eq!(previous.pattern, "riff");
    assert_eq!(previous.notes[1].midi, 60);
    assert!(s.doc.source.contains("// arrangement"));
    assert!(s.doc.source.contains("C4+E4 1 70 // chord"));
    save(
        &mut s,
        json!({"op":"edit_note","action":"duplicate","track":"keys","clip":"verse","indices":[6,7]}),
    );
    save(
        &mut s,
        json!({"op":"edit_note","action":"delete","track":"keys","clip":"verse","indices":[6,7]}),
    );
    assert_eq!(s.project().unwrap().tracks[0].clips[0].notes[6].start, 5.5);
    save(
        &mut s,
        json!({"op":"edit_note","action":"quantize","track":"keys","clip":"verse","grid":0.5}),
    );
    assert_eq!(s.project().unwrap().tracks[0].clips[0].notes[1].start, 1.);
    assert_eq!(s.doc.source.matches("pattern ").count(), 2);
    for _ in 0..4 {
        save(&mut s, json!({"op":"undo"}));
    }
    assert_eq!(s.doc.source, original);
}

#[test]
fn only_affected_step_and_chord_lines_are_expanded() {
    let (mut s, _dir) = session();
    save(
        &mut s,
        json!({"op":"edit_clip","action":"delete","track":"keys","clip":"verse"}),
    );
    save(
        &mut s,
        json!({"op":"edit_note","action":"delete","track":"master","clip":"verse","index":2}),
    );
    assert!(
        s.doc
            .source
            .lines()
            .any(|row| row.contains("60 1 70 id ") && row.ends_with(" // chord"))
    );
    assert!(s.doc.source.contains(r#"step C3 "x.x." 90// steps"#));
    save(
        &mut s,
        json!({"op":"edit_note","action":"update","track":"master","clip":"verse","index":2,"velocity":110}),
    );
    assert!(
        s.doc
            .source
            .lines()
            .any(|row| row.contains("48 0.5 110 id ") && row.ends_with("// steps"))
    );
    assert!(s.doc.source.contains("note 1:4   F3 0.75   // keep this"));
    let notes = &s.project().unwrap().tracks[1].clips[0].notes;
    assert_eq!(notes.len(), 4);
    assert_eq!(notes[0].velocity, 90);
    assert_eq!(notes[2].velocity, 110);
}

#[test]
fn edits_reject_invalid_requests_stale_revisions_and_external_races() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    for request in [
        json!({"op":"edit_track","action":"update","track":"keys","name":"bad\nend"}),
        json!({"op":"edit_track","action":"update","track":"keys","sound":"sine\nmute true"}),
        json!({"op":"edit_clip","action":"add","track":"keys","start":47.}),
        json!({"op":"edit_clip","action":"split","track":"keys","clip":"verse","bars":2}),
        json!({"op":"edit_note","action":"delete","track":"keys","clip":"verse","indices":[1,1]}),
        json!({"op":"edit_note","action":"update","track":"keys","clip":"verse","index":100,"midi":30}),
        json!({"op":"edit_note","action":"add","track":"keys","clip":"verse","midi":60,"start":-0.5}),
        json!({"op":"edit_note","action":"quantize","track":"keys","clip":"verse","grid":0}),
    ] {
        assert_eq!(send(&mut s, request)["code"], "invalid");
    }
    assert_eq!(
        send(
            &mut s,
            json!({"op":"edit_track","action":"add","revision":revision-1})
        )["code"],
        "conflict"
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    fs::write(&s.path, "external").unwrap();
    assert_eq!(
        send(&mut s, json!({"op":"edit_track","action":"add"}))["code"],
        "conflict"
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external");
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
}

#[test]
fn connections_resolve_forward_ids_and_reject_cycles() {
    let (mut s, _dir) = session();
    save(
        &mut s,
        json!({"op":"edit_track","action":"update","track":"keys","output":"master"}),
    );
    assert_eq!(
        s.project().unwrap().tracks[0].output.as_deref(),
        Some("master")
    );
    let routed = s.doc.source.clone();
    for request in [
        json!({"op":"edit_track","action":"update","track":"master","output":"keys"}),
        json!({"op":"edit_track","action":"update","track":"keys","output":"keys"}),
        json!({"op":"edit_track","action":"delete","track":"master"}),
        json!({"op":"edit_track","action":"update","track":"keys","output":"missing"}),
    ] {
        assert_eq!(send(&mut s, request)["code"], "invalid");
    }
    assert_eq!(s.doc.source, routed);
    assert!(
        format::parse(&routed.replace("output master", "output invalid"))
            .unwrap_err()
            .starts_with("Line 8:")
    );
    save(
        &mut s,
        json!({"op":"edit_track","action":"update","track":"keys","output":"@master"}),
    );
    assert_eq!(s.project().unwrap().tracks[0].output, None);
    save(
        &mut s,
        json!({"op":"edit_track","action":"delete","track":"master"}),
    );
    assert_eq!(s.project().unwrap().tracks.len(), 1);
}

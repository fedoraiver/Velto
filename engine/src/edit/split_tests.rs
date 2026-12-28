//! Project text only. The referenced media file never exists.
use super::*;

fn fixture() -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cuts.velto");
    let source = r#"velto 1
title "Split selections"
tempo 120
meter 4/4
bars 8
media mic "absent.mock" frames 480000 48000
track a "Left"
  clip one 1:2.125 riff repeat 2 transpose 12 uid old:moved // keep placement
  media_clip take 1:1 mic 1 3
  clip shared 3:1 riff
end
track b "Right"
  clip one 1:1.125 riff
end
pattern riff 1
  note 1:1.125 60 2 70 id held // keep source
  note 1:1.25 64 0.75 94 id other
end
finish"#;
    fs::write(&path, source.replace('\n', "\r\n")).unwrap();
    let s = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(s.doc.error, None);
    (s, dir)
}

#[test]
fn advertised_edit_note_splits_the_guide_example() {
    let catalog = api::describe();
    let tool = catalog["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "edit_note")
        .unwrap();
    assert!(tool["inputSchema"]["properties"]["range"].is_object());
    assert!(tool["inputSchema"].to_string().contains("\"split\""));
    // Keep the guide's occurrence ID and grid independent of local sketch edits.
    let source = r#"velto 1
title "Grid cut"
tempo 120
meter 4/4
bars 1
track keys "Keys"
  clip Ripple 1:1 riff
end
pattern riff 1
  note 1:1 62 0.75 90 id n3e_0
end
finish"#;
    let project = format::parse(source).unwrap();
    let Command::EditNote(edit) = serde_json::from_value(json!({"op":"edit_note",
        "revision":1,"action":"split","track":"keys","clip":"keys:Ripple",
        "note_ids":["keys:Ripple:n3e_0"],"grid":0.25}))
    .unwrap() else {
        unreachable!()
    };
    let updated = edit::note_batch(&project, source, &[edit], &Default::default()).unwrap();
    let project = format::parse(&updated.source).unwrap();
    let notes = &project.tracks[0].clips[0].notes;
    assert_eq!(notes[0].id, "keys:Ripple:n3e_0");
    assert_eq!(
        (notes[0].length, notes[1].start, notes[2].start),
        (0.25, 0.25, 0.5)
    );
}

#[test]
fn note_boundaries_and_grid_preserve_occurrences_and_shared_music() {
    let (mut s, _dir) = fixture();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let edits = vec![
        json!({"op":"edit_note","action":"split","track":"a","clip":"old:moved",
            "note_ids":["old:moved:held"],"range":{"start":1.5,"end":2}}),
        json!({"op":"edit_note","action":"split","track":"b","clip":"b:one",
            "note_ids":["b:one:held","b:one:other"],"grid":0.5}),
    ];
    let preview = s.transaction(revision, edits.clone(), true).unwrap();
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert!(s.undo.is_empty());
    s.transaction(revision, edits, false).unwrap();
    assert_eq!(preview["source"], s.doc.source);
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), 1);
    let p = format::parse(&fs::read_to_string(&s.path).unwrap()).unwrap();
    let a = &p.tracks[0].clips[0];
    assert_eq!(a.uid, "old:moved");
    assert_ne!(a.pattern, "riff");
    assert_eq!(a.notes.len(), 6);
    let pieces: Vec<_> = a.notes.iter().filter(|n| n.midi == 72).collect();
    assert_eq!(pieces[0].id, "old:moved:held");
    assert_eq!(pieces[3].id, "old:moved:held_r1");
    assert!(pieces.iter().all(|n| n.velocity == 70));
    assert_eq!(
        pieces
            .iter()
            .map(|n| (n.start, n.length))
            .collect::<Vec<_>>(),
        [(0.125, 0.25), (0.375, 0.5), (0.875, 1.25), (4.125, 2.)]
    );
    let b = &p.tracks[1].clips[0];
    assert_eq!(b.notes.len(), 7);
    assert_eq!(b.notes[0].id, "b:one:held");
    assert_eq!(b.notes[0].length, 0.375);
    assert_eq!(b.notes[1].id, "b:one:other");
    assert_eq!(b.notes[1].length, 0.25);
    assert_eq!(b.notes.last().unwrap().start, 2.);
    assert_eq!(b.notes.last().unwrap().length, 0.125);
    assert_eq!(p.tracks[0].clips[2].pattern, "riff");
    let pattern =
        &original[original.find("pattern riff").unwrap()..original.find("finish").unwrap()];
    assert!(s.doc.source.contains(pattern));
    assert!(s.doc.source.contains("// keep placement\r\n"));
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
}

#[test]
fn clips_on_one_and_multiple_tracks_split_once_by_uid() {
    let (mut s, _dir) = fixture();
    let original = s.doc.source.clone();
    let edits: Vec<_> = [("a", "old:moved"), ("a", "a:take"), ("b", "b:one")]
        .map(|(track, uid)| json!({"op":"edit_clip","action":"split","track":track,"clip":uid,"at":2}))
        .into();
    s.transaction(s.doc.revision, edits, false).unwrap();
    let p = s.project().unwrap();
    let a = &p.tracks[0].clips;
    assert_eq!(a.len(), 5);
    assert_eq!(a[0].uid, "old:moved");
    assert_eq!(a[0].notes[0].id, "old:moved:held");
    assert_eq!(a[1].start, 2.);
    assert_ne!(a[1].notes[0].id, a[0].notes[0].id);
    assert_eq!(a[2].uid, "a:take");
    assert_eq!(a[2].media.as_ref().unwrap().duration_seconds, 1.);
    assert_eq!(a[3].media.as_ref().unwrap().offset_seconds, 2.);
    assert_eq!(a[4].pattern, "riff");
    assert_eq!(p.tracks[1].clips.len(), 2);
    assert_eq!(p.tracks[1].clips[1].start, 2.);
    assert_eq!(s.undo.len(), 1);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
}

#[test]
fn invalid_or_stale_batch_never_publishes_a_partial_split() {
    let (mut s, _dir) = fixture();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let first = json!({"op":"edit_clip","action":"split","track":"a","clip":"a:take","at":2});
    let note = json!({"op":"edit_note","action":"split","track":"b","clip":"b:one","note_id":"b:one:held"});
    for fields in [
        json!({}),
        json!({"grid":0}),
        json!({"grid":1e-30}),
        json!({"grid":0.5,"scope":"pattern"}),
        json!({"grid":1,"velocity":1}),
        json!({"grid":1,"note_id":"missing"}),
        json!({"range":{"start":1,"end":42}}),
        json!({"grid":1,"range":{"start":1,"end":2}}),
    ] {
        let mut bad = note.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        assert!(
            s.transaction(revision, vec![first.clone(), bad], false)
                .is_err()
        );
    }
    assert_eq!(
        s.transaction(revision - 1, vec![first], false)
            .unwrap_err()
            .0,
        "conflict"
    );
    let mut edge = note;
    edge["range"] = json!({"start":0.25,"end":2.25});
    assert_eq!(
        s.transaction(revision, vec![edge], false).unwrap()["changed"],
        false
    );
    assert!(s.undo.is_empty());
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.doc.source, original);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
}

use super::*;
use crate::model::keyboard::actions::NOTE_CLIPBOARD;

fn request(s: &Session, id: &str) -> Value {
    let clip = &s.project().unwrap().tracks[0].clips[0];
    json!({"op":"execute_action","id":id,"revision":s.doc.revision,
        "selection":{"track":"keys","clip":clip.uid,"note_ids":[clip.notes[1].id,clip.notes[0].id]}})
}

#[test]
fn copy_cut_and_paste_use_expanded_notes_and_separate_undo_steps() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.velto");
    let text = r#"velto 1
title "Clipboard"
tempo 120
meter 4/4
bars 4
track keys "Keys"
  clip A 1:1 motif repeat 2 transpose 12
  clip B 3:1 motif transpose -2
  clip C 4:1 motif
end
pattern motif 1
  note 1:1.5 60 0.25 97 id first
  note 1:2 67 0.75 73 id later
end
finish"#
        .replace('\n', "\r\n");
    std::fs::write(&path, &text).unwrap();
    let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
    let rev = s.doc.revision;
    let original = s.project().unwrap().tracks[0].clips.clone();
    let mut call = request(&s, "note.copy");
    let copied = run(&mut s, call.clone()).unwrap();
    assert_eq!(
        copied["clipboard"],
        json!({"version":1,"notes":[
        {"offset":0.0,"length":0.25,"midi":72,"velocity":97},
        {"offset":0.5,"length":0.75,"midi":79,"velocity":73}]})
    );
    assert!(s.undo.is_empty());
    assert_eq!(s.doc.revision, rev);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    call["id"] = json!("note.cut");
    let cut = run(&mut s, call.clone()).unwrap();
    assert_eq!(cut["clipboard"], copied["clipboard"]);
    assert_eq!(s.undo.len(), 1);
    let after_cut = s.doc.source.clone();
    let clips = &s.project().unwrap().tracks[0].clips;
    assert_eq!(clips[0].notes.len(), 2);
    assert_eq!(clips[0].notes[0].start, 4.5);
    assert_eq!(clips[1].notes, original[1].notes);
    assert_eq!(clips[2].notes, original[2].notes);
    assert_eq!(run(&mut s, call).unwrap_err().0, "conflict");

    s.state.beat = 10.75;
    let paste = json!({"op":"execute_action","id":"note.paste","revision":s.doc.revision,
        "selection":{"track":"keys","clip":original[1].uid},
        "arguments":{"clipboard":cut["clipboard"]}});
    let result = run(&mut s, paste).unwrap();
    assert_eq!(result["count"], 2);
    assert_eq!(s.undo.len(), 2);
    let clips = &s.project().unwrap().tracks[0].clips;
    assert_eq!(clips[2].notes, original[2].notes);
    assert_eq!(clips[1].notes.len(), 4);
    let notes = &clips[1].notes[2..];
    assert_eq!(
        (
            notes[0].start,
            notes[0].length,
            notes[0].midi,
            notes[0].velocity
        ),
        (2.75, 0.25, 72, 97)
    );
    assert_eq!(
        (
            notes[1].start,
            notes[1].length,
            notes[1].midi,
            notes[1].velocity
        ),
        (3.25, 0.75, 79, 73)
    );
    assert_ne!(notes[0].id, notes[1].id);
    assert!(!original[1].notes.iter().any(|n| n.id == notes[0].id));
    for expected in [&after_cut, &text] {
        let undo = json!({"op":"undo","revision":s.doc.revision});
        run(&mut s, undo).unwrap();
        assert_eq!(&std::fs::read_to_string(&path).unwrap(), expected);
    }
}

#[test]
fn reject_invalid_groups_and_stale_writes_without_deleting_any_notes() {
    let (_dir, mut s) = project();
    let original = s.doc.source.clone();
    let rev = s.doc.revision;
    let cut = request(&s, "note.cut");
    for ids in [
        Value::Null,
        json!([]),
        json!(["missing"]),
        json!(["bad", "bad"]),
    ] {
        let mut bad = cut.clone();
        bad["selection"]["range"] = json!({"start":0,"end":2});
        bad["selection"]["note_ids"] = ids;
        assert!(run(&mut s, bad).is_err());
    }
    let copy = request(&s, "note.copy");
    let data = run(&mut s, copy).unwrap();
    let paste = json!({"op":"execute_action","id":"note.paste","revision":rev,
        "selection":{"track":"keys","clip":"Ripple"},
        "arguments":{"clipboard":data["clipboard"],"beat":2.5}});
    for (pointer, value) in [
        ("/arguments/clipboard/version", json!(2)),
        ("/arguments/clipboard/notes", json!([])),
        ("/arguments/clipboard/notes/0/offset", json!(1)),
        ("/arguments/clipboard/notes/1/offset", json!(-1)),
        ("/arguments/clipboard/notes/1/length", json!(0)),
        ("/arguments/clipboard/notes/1/velocity", json!(0)),
        ("/arguments/clipboard/notes/1/midi", json!(128)),
        ("/selection/clip", json!("absent")),
        ("/arguments/beat", json!(2.51)),
        ("/arguments/beat", json!(-0.01)),
    ] {
        let mut bad = paste.clone();
        *bad.pointer_mut(pointer).unwrap() = value;
        assert!(run(&mut s, bad).is_err(), "{pointer}");
    }
    let mut bad = paste.clone();
    bad["arguments"]["clipboard"]["notes"][0]["id"] = json!("forged");
    assert!(run(&mut s, bad).is_err());
    let mut huge = paste.clone();
    huge["arguments"]["clipboard"]["notes"] =
        json!(vec![data["clipboard"]["notes"][0].clone(); 8193]);
    assert!(run(&mut s, huge).is_err());
    assert_eq!(std::fs::read_to_string(&s.path).unwrap(), original);
    let external = format!("{original}\n");
    std::fs::write(&s.path, &external).unwrap();
    for call in [paste, cut] {
        assert_eq!(run(&mut s, call).unwrap_err().0, "conflict");
    }
    assert_eq!(std::fs::read_to_string(&s.path).unwrap(), external);
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty());
}

#[test]
fn desktop_requires_one_focused_piano_and_uses_its_range() {
    let (_dir, mut s) = project();
    let catalog = run(&mut s, json!({"op":"describe"})).unwrap();
    for &action in NOTE_CLIPBOARD {
        assert!(
            catalog["extensions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == action.id())
        );
    }
    let mut view = request(&s, "note.copy")["selection"].clone();
    view["window"] = json!("detached:piano");
    view["panel"] = json!("piano");
    view["windowFocus"] = json!(true);
    view["revision"] = json!(s.doc.revision);
    let mut call =
        json!({"op":"execute_action","id":"note.copy","window":"detached:piano","ui":view});
    for (key, value) in [
        ("windowFocus", json!(false)),
        ("window", json!("main")),
        ("textInputFocus", json!(true)),
        ("terminalFocus", json!(true)),
        ("panel", json!("arrangement")),
        ("tracks", json!(["keys"])),
        ("revision", json!(0)),
    ] {
        let mut bad = call.clone();
        bad["ui"][key] = value;
        assert!(run(&mut s, bad).is_err(), "{key}");
    }
    let result = run(&mut s, call.clone()).unwrap();
    call["id"] = json!("note.paste");
    call["arguments"] = json!({"clipboard":result["clipboard"]});
    call["ui"]["note_ids"] = json!([]);
    call["ui"]["range"] = json!({"start":2.0,"end":2.25});
    run(&mut s, call).unwrap();
    assert_eq!(s.project().unwrap().tracks[0].clips[0].notes[2].start, 2.);
}

#[test]
fn scripts_use_the_original_targets_and_must_hold_every_grant() {
    let (_dir, mut s) = project();
    let rev = s.doc.revision;
    let selected = request(&s, "note.copy")["selection"].clone();
    let mut invoke = |id: &str, grants: &[&str], arguments: Value, preview: bool| {
        let info = json!({"id":"user.notes","kind":"script","permissions":grants});
        let mut task = Task {
            targets: needs_targets(&info).then(|| {
                s.edit_targets(None, None, Some(selected.clone()), Some(rev))
                    .unwrap()
            }),
            worker: None,
            armed_connection: None,
            catalog: 1,
            stop_epoch: 0,
            cause: s.automation.action_cause("cli", &info).unwrap(),
            status: json!({"base_revision":rev,"preview":preview}),
            trigger: Trigger {
                window: None,
                sample: None,
            },
            info,
        };
        s.complete(
            &mut task,
            &mut json!({"edits":[],"actions":[{"id":id,"arguments":arguments}]}),
        )
        .map(|_| task.status)
    };
    let grants = [
        "actions.invoke",
        "selection.read",
        "project.read",
        "project.write",
    ];
    let status = invoke("note.copy", &grants[..3], json!({}), false).unwrap();
    let paste = json!({"clipboard":status["clipboard"],"beat":2.0});
    for i in 0..grants.len() {
        let mut missing = grants.to_vec();
        missing.remove(i);
        for (id, args) in [("note.cut", json!({})), ("note.paste", paste.clone())] {
            assert_eq!(invoke(id, &missing, args, false).unwrap_err().0, "denied");
        }
        if i < 3 {
            assert_eq!(
                invoke("note.copy", &missing, json!({}), false)
                    .unwrap_err()
                    .0,
                "denied"
            );
        }
    }
    assert!(invoke("note.cut", &grants, json!({}), true).is_err());
    assert_eq!(
        invoke(
            "note.paste",
            &grants,
            json!({"clipboard":status["clipboard"]}),
            false
        )
        .unwrap_err()
        .0,
        "denied"
    );
    invoke("note.paste", &grants, paste, false).unwrap();
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.project().unwrap().tracks[0].clips[0].notes.len(), 4);
}

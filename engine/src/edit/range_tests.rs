use super::*;
use std::time::{Duration, Instant};

fn run(s: &mut Session, request: Value) -> Value {
    s.execute(serde_json::from_value(request).unwrap()).unwrap()
}

fn selection() -> Value {
    json!({"tracks":["keys","master"],"range":{"start":1.5,"end":2.0}})
}

fn overlapping() -> (Session, tempfile::TempDir) {
    let (mut s, dir) = session();
    let source = s.doc.source.replace("verse 4:1", "verse 1:1");
    fs::write(&s.path, &source).unwrap();
    s.external(Ok(source));
    assert!(s.doc.error.is_none());
    (s, dir)
}

#[test]
fn query_window_and_explicit_selection_use_overlapping_occurrences() {
    let (mut s, _dir) = overlapping();
    let page = run(
        &mut s,
        json!({"op":"query","entity":"notes","filter":selection()}),
    );
    assert_eq!(page["total"], 4);
    let selection = selection();
    let ctx = run(&mut s, json!({"op":"get_context","selection":selection}));
    let sel = &ctx["selection"];
    assert_eq!(sel["notes"], page["items"]);
    assert_eq!(sel["clip_uids"], json!(["keys:verse", "master:verse"]));
    let clips = run(
        &mut s,
        json!({"op":"query","entity":"clips","filter":{
        "clip_uids":sel["clip_uids"],"range":selection["range"]},"fields":["uid"],"offset":1,"limit":1}),
    );
    assert_eq!(clips["total"], 2);
    assert_eq!(clips["items"], json!([{"uid":"master:verse"}]));
    assert_eq!(sel["notes"][0]["source_id"], sel["notes"][2]["source_id"]);
    assert_ne!(sel["notes"][0]["id"], sel["notes"][2]["id"]);
    let mut view = selection.clone();
    view["window"] = json!("main");
    view["revision"] = page["revision"].clone();
    view["track"] = json!("keys");
    view["clip"] = json!("verse");
    view["clip_uids"] = sel["clip_uids"].clone();
    // A pitch marquee may omit simultaneous notes. Never expand it on publication.
    let a = &sel["note_ids"][0];
    let b = &sel["note_ids"][3];
    view["note_ids"] = json!([a, b]);
    run(&mut s, json!({"op":"sync","view":view}));
    let window = run(&mut s, json!({"op":"get_context","window":"main"}));
    let explicit = run(
        &mut s,
        json!({"op":"get_context","selection":{"note_ids":[a,b]}}),
    );
    assert_eq!(window["selection"]["notes"], explicit["selection"]["notes"]);
    assert_eq!(window["selection"]["note_ids"], json!([a, b]));
    assert_eq!(window["selection"]["range"], selection["range"]);
    assert!(explicit["selection"]["track"].is_null());
    for bad in [
        json!({"note_ids":[a,a]}),
        json!({"note_ids":[a,"missing"]}),
        json!({"track":"keys","clip":"keys:verse","note_ids":[b]}),
        json!({"tracks":["keys","missing"]}),
        json!({"clip_uids":["missing"]}),
        json!({"range":{"start":2,"end":2}}),
        json!({"range":{"start":0,"end":49}}),
        json!({"range":{"start":2.125,"end":3},"note_ids":[a]}),
        json!({"note_ids":[sel["notes"][0]["source_id"]]}),
    ] {
        assert!(
            s.snapshot(None, None, Some(bad.clone()), "api", None)
                .is_err(),
            "{bad}"
        );
    }
    let slice = run(
        &mut s,
        json!({"op":"query","entity":"notes","filter":{
        "tracks":["keys"],"range":{"start":2.125,"end":3.0}},"fields":["project_start"]}),
    );
    assert_eq!(slice["items"], json!([{"project_start":2.0}]));
}

#[test]
fn cross_track_commit_is_atomic_even_when_the_last_target_disappears() {
    let (mut s, _dir) = overlapping();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let ctx = run(&mut s, json!({"op":"get_context","selection":selection()}));
    let edits: Vec<_> = ctx["selection"]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| {
            json!({
                "op":"edit_note","action":"update","track":n["track"],"clip":n["clip_uid"],
                "note_id":n["id"],"velocity":84
            })
        })
        .collect();
    for preview in [true, false] {
        for (field, code) in [
            ("note_id", "invalid"),
            ("clip", "invalid"),
            ("track", "invalid"),
        ] {
            let mut bad = edits.clone();
            bad.last_mut().unwrap()[field] = json!("missing");
            assert_eq!(s.transaction(revision, bad, preview).unwrap_err().0, code);
        }
        assert_eq!(
            s.transaction(revision - 1, edits.clone(), preview)
                .unwrap_err()
                .0,
            "conflict"
        );
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty());
        assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    }
    let preview = run(
        &mut s,
        json!({"op":"preview_transaction","revision":revision,"edits":edits}),
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    save(&mut s, json!({"op":"transaction","edits":edits}));
    assert_eq!(s.doc.source, preview["source"]);
    assert_eq!(s.undo.len(), 1);
    for t in &s.project().unwrap().tracks {
        let clip = &t.clips[0];
        assert_eq!(clip.notes[1].velocity, 84);
        assert_eq!(clip.notes[2].velocity, 84);
        assert_eq!(clip.notes[3].velocity, 90);
    }
    assert!(
        s.doc
            .source
            .contains("note 1:4   F3 0.75   // keep this\r\n")
    );
    assert!(s.doc.source.contains("step C3 \"x.x.\" 90// steps\r\n"));
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    let external = format!("{original}\r\n// external edit");
    fs::write(&s.path, &external).unwrap();
    for preview in [true, false] {
        assert_eq!(
            s.transaction(s.doc.revision, edits.clone(), preview)
                .unwrap_err()
                .0,
            "conflict"
        );
        assert_eq!(fs::read_to_string(&s.path).unwrap(), external);
        assert_eq!(s.doc.source, original);
        assert!(s.undo.is_empty());
        assert_eq!(s.redo.len(), 1);
    }
}

#[test]
fn arrangement_clip_group_move_is_atomic_and_undoes_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("move.velto");
    let original = r#"velto 1
title "Arrangement selection"
meter 4/4
tempo 120
bars 8
media mic "absent.mock" 10
track a "First"
  clip Echo 2:1 riff
end
track b "Second"
  media_clip Mist 2:3 mic 1 2
end
track c "Third"
  clip Skip 3:1 riff
end
track d "Fourth"
  clip Skip 5:1 riff
end
pattern riff 1
  note 1:1 C4 1 90
end
finish"#
        .replace('\n', "\r\n");
    fs::write(&path, &original).unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(s.doc.error, None);
    let revision = s.doc.revision;
    let media = s.project().unwrap().tracks[1].clips[0].media.clone();
    // Move three placements two beats left and one track down. The fourth
    // shares a local name with a moving clip, but is outside the selection.
    let edits = vec![
        json!({"op":"edit_clip","action":"update","track":"c","clip":"c:Skip","target_track":"d","start":6}),
        json!({"op":"edit_clip","action":"update","track":"b","clip":"b:Mist","target_track":"c","start":4}),
        json!({"op":"edit_clip","action":"update","track":"a","clip":"a:Echo","target_track":"b","start":2}),
    ];
    let mut bad = edits.clone();
    bad[2]["clip"] = json!("missing");
    assert_eq!(
        s.transaction(revision, bad, false).unwrap_err().0,
        "invalid"
    );
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.doc.source, original);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert!(s.undo.is_empty());

    save(&mut s, json!({"op":"transaction","edits":edits}));
    assert_eq!(s.undo.len(), 1);
    let tracks = &s.project().unwrap().tracks;
    let placements: Vec<_> = tracks
        .iter()
        .flat_map(|t| {
            t.clips
                .iter()
                .map(move |c| (t.id.as_str(), c.uid.as_str(), c.start))
        })
        .collect();
    assert_eq!(
        placements,
        [
            ("b", "a:Echo", 2.),
            ("c", "b:Mist", 4.),
            ("d", "d:Skip", 16.),
            ("d", "c:Skip", 6.),
        ]
    );
    assert_eq!(tracks[2].clips[0].media, media);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    assert!(s.undo.is_empty());
}

#[test]
fn decimal_cut_keeps_touching_notes_on_opposite_sides() {
    let (mut s, _dir) = session();
    let source = s.doc.source.replace(
        "note 1:2.125 C4+E4 1 70",
        "note 1:1.1 C4 0.2 70 id left\r\n  note 1:1.3 E4 0.1 70 id right",
    );
    save(&mut s, json!({"op":"apply","source":source}));
    let page = run(
        &mut s,
        json!({"op":"query","entity":"notes","filter":{
        "range":{"start":0.3,"end":0.4},"velocity":70}}),
    );
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["id"], "keys:verse:right");
    save(
        &mut s,
        json!({"op":"edit_clip","action":"split","track":"keys","clip":"verse","at":0.3}),
    );
    let clips = &s.project().unwrap().tracks[0].clips;
    assert_eq!(clips[0].notes.len(), 2);
    assert_eq!(clips[1].notes[1].start, 0.);
    assert!(clips[1].notes[1].id.ends_with(":right"));
    assert!(clips[1].notes.iter().all(|n| n.length > 0.01));
}

#[test]
fn fractional_split_and_trim_clip_sustains_and_preserve_placement_ids() {
    let (mut s, _dir) = session();
    let base = s.doc.source.clone();
    let original = s.project().unwrap().tracks[0].clips[0].clone();
    for edit in [
        json!({"action":"split","at":0.}),
        json!({"action":"split","at":8.}),
        json!({"action":"split","at":3.5,"bars":1}),
        json!({"action":"trim","start":2.,"end":9.}),
        json!({"action":"trim","start":2.,"end":2.}),
        json!({"action":"update","length":0.}),
    ] {
        let mut edit = edit;
        edit["op"] = json!("edit_clip");
        edit["track"] = json!("keys");
        edit["clip"] = json!("verse");
        assert_eq!(send(&mut s, edit)["ok"], false);
    }
    assert!(s.undo.is_empty());
    save(
        &mut s,
        json!({"op":"edit_clip","action":"split","track":"keys","clip":"verse","at":6.0}),
    );
    let clips = &s.project().unwrap().tracks[0].clips;
    assert_eq!(clips[0].uid, original.uid);
    assert_eq!(
        (clips[0].length, clips[1].start, clips[1].length),
        (6., 6., 2.)
    );
    assert_eq!(clips[0].notes.last().unwrap().length, 0.875);
    assert_eq!(clips[1].notes[0].length, 0.125);
    assert_eq!(clips[1].notes[2].start, 0.);
    assert_eq!(clips[1].notes.len(), 4);
    assert_ne!(clips[1].notes[0].id, original.notes[6].id);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, base);
    save(
        &mut s,
        json!({"op":"edit_clip","action":"trim","track":"keys","clip":"verse","start":1.375,"end":2.0}),
    );
    let trimmed = &s.project().unwrap().tracks[0].clips[0];
    assert_eq!((trimmed.start, trimmed.length), (1.375, 0.625));
    assert_eq!(trimmed.notes.len(), 2);
    assert_eq!(trimmed.notes[0].id, original.notes[1].id);
    assert_eq!(trimmed.notes[0].start, 0.);
    assert_eq!(trimmed.notes[0].length, 0.625);
    assert!(s.doc.source.contains(" beats 0.625\r\n"));
    assert!(s.doc.source.contains("C4+E4 1 70 // chord"));
    let id = trimmed.notes[0].id.clone();
    save(
        &mut s,
        json!({"op":"edit_note","action":"update","track":"keys","clip":"verse","note_id":id,"velocity":99}),
    );
    save(
        &mut s,
        json!({"op":"edit_clip","action":"split","track":"keys","clip":"verse","at":1.625}),
    );
    let p = format::parse(&s.doc.source).unwrap();
    let clips = &p.tracks[0].clips;
    assert_eq!((clips[0].length, clips[1].length), (0.25, 0.375));
    assert_eq!(clips[1].notes[0].velocity, 99);
    assert_eq!(p.tracks[1].clips[0].length, 4.);
    for _ in 0..3 {
        save(&mut s, json!({"op":"undo"}));
    }
    assert_eq!(s.doc.source, base);
}

fn finish(s: &mut Session, job: &Value) -> Value {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        s.poll_automation();
        let result = run(s, json!({"op":"get_actions_status","job":job}));
        let task = &result["tasks"][0];
        if task["state"] != "running" {
            return task.clone();
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn script_overlay_requires_permission_and_does_not_write_the_project() {
    use sha2::{Digest, Sha256};
    let (mut s, dir) = overlapping();
    let source = r#"def run(ctx):
    assert not hasattr(ctx, "selection")
    assert not any(k in ctx.ui for k in ("note_ids", "clip_uids", "tracks", "range"))
    ctx.actions.invoke("ui.piano_overlay", marks=[
        dict(start=1.5, length=0.25, midi=60, rgba=[30,40,50,80])
    ])
"#;
    let digest = format!("{:x}", Sha256::digest(source.as_bytes()));
    let entry = |id: &str, permissions: Value| {
        json!({"id":id,"name":id,"description":"Overlay test",
        "path":"overlay.py","permissions":permissions,"sha256":digest})
    };
    let manifest = dir.path().join("actions.json");
    fs::write(dir.path().join("overlay.py"), source).unwrap();
    fs::write(
        &manifest,
        json!({"actions":[
            entry("user.overlay",json!(["ui.read","ui.write"])),
            entry("user.denied",json!(["ui.read"]))
        ]})
        .to_string(),
    )
    .unwrap();
    s.trust_actions(manifest).unwrap();
    let revision = s.doc.revision;
    let original = s.doc.source.clone();
    for (id, preview, expected) in [
        ("user.denied", false, json!("denied")),
        ("user.overlay", true, json!("invalid")),
        ("user.overlay", false, Value::Null),
    ] {
        let mut view = selection();
        view["revision"] = json!(revision);
        view["window"] = json!("main");
        run(&mut s, json!({"op":"sync","view":view}));
        let start = run(
            &mut s,
            json!({"op":"execute_action","id":id,"preview":preview,"ui":view}),
        );
        let task = finish(&mut s, &start["job"]);
        assert_eq!(task["code"], expected, "{task}");
    }
    let events = run(&mut s, json!({"op":"get_changes","topics":["ui"]}));
    let events = events["events"].as_array().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["data"]["revision"], revision);
    assert!(events[0]["data"].get("arguments").is_none());
    let sync = run(
        &mut s,
        json!({"op":"sync","view":{"window":"main"},"cursor":0}),
    );
    let overlay = sync["automation"]["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["topic"] == "ui")
        .unwrap();
    assert_eq!(overlay["data"]["arguments"]["marks"][0]["midi"], 60);
    assert!(s.undo.is_empty());
    assert_eq!(s.doc.revision, revision);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
}

#[test]
fn trusted_script_freezes_the_window_selection_and_previews_an_exact_batch() {
    let (mut s, _dir) = overlapping();
    s.trust_actions(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples/actions/trusted.json"),
    )
    .unwrap();
    let revision = s.doc.revision;
    let original = s.doc.source.clone();
    let mut view = selection();
    view["revision"] = json!(revision);
    view["window"] = json!("main");
    let action = json!({"op":"execute_action","revision":revision,"id":"user.humanize_notes","ui":view,"preview":true});
    let start = run(&mut s, action.clone());
    view["note_ids"] = json!([]);
    run(&mut s, json!({"op":"sync","view":view}));
    let task = finish(&mut s, &start["job"]);
    assert_eq!(task["state"], "completed", "{task}");
    assert_eq!(task["edits"].as_array().unwrap().len(), 4);
    assert_eq!(s.doc.source, original);
    assert!(s.undo.is_empty());
    let cancelled = run(&mut s, action);
    run(&mut s, json!({"op":"cancel_action","job":cancelled["job"]}));
    assert_eq!(finish(&mut s, &cancelled["job"])["state"], "cancelled");
    let stale = run(
        &mut s,
        json!({"op":"execute_action","revision":revision,"id":"user.humanize_notes","selection":selection()}),
    );
    save(&mut s, json!({"op":"transaction","edits":task["edits"]}));
    let failed = finish(&mut s, &stale["job"]);
    assert_eq!(failed["code"], "conflict");
    assert_eq!(failed["base_revision"], revision);
    assert_eq!(failed["revision"], revision + 1);
    assert_eq!(s.undo.len(), 1);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
}

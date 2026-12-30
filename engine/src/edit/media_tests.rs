//! Metadata-only tests. All paths belong to disposable projects. No decoder is used.
use super::*;

const TEXT: &str = r#"velto 1 id demo
title "Session"
meter 4/4
tempo 120
bars 12
track keys "Keys"
  clip piano 1:1 phrase // MIDI
  media_clip take 1:3 mic 1 2 // keep
end
track other "Other"
  clip take 1:1 phrase
end
pattern phrase 1
  note 1:1 D4 1 90
end
media   mic   "pool//old file.wav"   12 // reference
meter_point meter 2 6/8
tempo_point ramp 3:1 90 linear
finish"#;

fn fixture() -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.velto");
    fs::write(&path, TEXT.replace('\n', "\r\n")).unwrap();
    let session = Session::open(
        path.canonicalize().unwrap(),
        dir.path().join("prefs/settings.json"),
    );
    assert_eq!(session.doc.error, None);
    (session, dir)
}

fn get(s: &mut Session, request: Value) -> Value {
    s.execute(serde_json::from_value(request).unwrap()).unwrap()
}

fn check(s: &mut Session) -> Value {
    let reply = send(s, json!({"op":"check_media"}));
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"]["items"].clone()
}

impl Session {
    // Exercise package publication and open the verified internal source in isolation.
    // No Manager process, desktop, or device driver is needed by these session tests.
    pub(in crate::session) fn packed_test_copy(&mut self, name: &str) -> (tempfile::TempDir, Self) {
        let revision = self.doc.revision;
        let package = self.output_base().with_file_name(name);
        let mut request =
            json!({"op":"pack_project","revision":revision,"path":name,"media_mode":"copy"});
        let plan = get(self, request.clone());
        assert_eq!(plan["created"], false);
        assert!(!package.exists());
        request["preview_id"] = plan["preview_id"].clone();
        let result = get(self, request);
        assert_eq!(result["created"], true);
        assert_eq!(self.doc.revision, revision);
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            crate::package::unpack(&package, root.path()).unwrap(),
            "copy"
        );
        let copy = Self::open(
            root.path().join(collect::PROJECT),
            root.path().join("settings.json"),
        );
        assert_eq!(copy.doc.error, None);
        assert_eq!(copy.project().unwrap().id, result["project_id"]);
        assert_ne!(copy.project().unwrap().id, self.project().unwrap().id);
        (root, copy)
    }
}

#[test]
fn cuts_use_the_time_map_and_keep_source_intervals_contiguous() {
    let (mut s, _dir) = fixture();
    let before = s.doc.source.clone();
    let p = s.project().unwrap();
    let clip = &p.tracks[0].clips[1];
    let end = clip.start + clip.length;
    assert_eq!(clip.uid, "keys:take");
    assert!(end > 4.);
    let cut = p.seconds_at(4.) - p.seconds_at(2.);
    let trim = p.seconds_at(5.) - p.seconds_at(2.);
    let excerpt = clip
        .media
        .as_ref()
        .unwrap()
        .excerpt(
            p,
            clip.start,
            crate::model::BeatRange {
                start: 5.,
                end: 40.,
            },
        )
        .unwrap();
    assert!((excerpt.offset_seconds - 1. - trim).abs() < 1e-12);
    assert!((excerpt.duration_seconds - (2. - trim)).abs() < 1e-12);
    save(
        &mut s,
        json!({"op":"edit_clip","action":"split","track":"keys","clip":"keys:take","at":4}),
    );
    let clips = &s.project().unwrap().tracks[0].clips;
    assert_eq!(clips.len(), 3);
    assert_eq!(clips[1].uid, "keys:take");
    assert_ne!(clips[1].uid, clips[2].uid);
    let left = clips[1].media.as_ref().unwrap();
    let right = clips[2].media.as_ref().unwrap();
    assert_eq!(left.duration_seconds, cut);
    assert_eq!(right.offset_seconds, 1. + cut);
    assert_eq!(right.duration_seconds, 2. - cut);
    assert_eq!(left.source, right.source);
    assert_eq!(clips[0].notes.len(), 1);
    assert_eq!(s.state.clip.as_ref(), Some(&clips[2].id));
    assert!(s.doc.source.contains("// keep\r\n"));
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    save(
        &mut s,
        json!({"op":"edit_clip","action":"trim","track":"keys","clip":"take","start":5.,"end":end}),
    );
    assert_eq!(
        s.project().unwrap().tracks[0].clips[1].media.as_ref(),
        Some(&excerpt)
    );
    let rows = get(
        &mut s,
        json!({"op":"query","entity":"clips","filter":{"media_id":"mic","range":{"start":4,"end":5}}}),
    );
    assert_eq!(rows["total"], 0);
    let rows = get(
        &mut s,
        json!({"op":"query","entity":"clips","filter":{"range":{"start":5,"end":6}}}),
    );
    assert_eq!(rows["items"][0]["media"]["source"], "mic");
    let patterns = get(&mut s, json!({"op":"query","entity":"patterns"}));
    assert_eq!(patterns["total"], 1);
    let context = get(
        &mut s,
        json!({"op":"get_context","selection":{"tracks":["keys"],"range":{"start":5,"end":6}}}),
    );
    assert_eq!(context["selection"]["clip_uids"], json!(["keys:take"]));
    assert_eq!(context["selection"]["note_ids"], json!([]));
}

#[test]
fn moving_and_copying_across_tracks_preserves_native_duration_and_uids() {
    let (mut s, _dir) = fixture();
    let old = s.project().unwrap().tracks[0].clips[1].clone();
    save(
        &mut s,
        json!({"op":"edit_clip","action":"update","track":"keys","clip":"take","start":10,"target_track":"other"}),
    );
    let moved = &s.project().unwrap().tracks[1].clips[1];
    assert_ne!(moved.id, "take");
    assert_eq!(moved.uid, old.uid);
    assert_eq!(moved.media, old.media);
    assert_eq!(moved.length, 6.);
    assert_eq!(s.state.track.as_deref(), Some("other"));
    assert_eq!(s.state.clip.as_ref(), Some(&moved.id));
    save(
        &mut s,
        json!({"op":"edit_clip","action":"duplicate","track":"other","clip":"keys:take","offset_seconds":4,"duration_seconds":1}),
    );
    let copy = &s.project().unwrap().tracks[1].clips[2];
    assert_ne!(copy.uid, old.uid);
    assert_eq!(copy.media.as_ref().unwrap().offset_seconds, 4.);
    assert_eq!(copy.start, 16.);
    save(
        &mut s,
        json!({"op":"edit_track","action":"duplicate","track":"other"}),
    );
    let tracks = &s.project().unwrap().tracks;
    assert_ne!(tracks[1].clips[1].uid, tracks[2].clips[1].uid);
    assert_eq!(tracks[1].clips[1].media, tracks[2].clips[1].media);
    save(
        &mut s,
        json!({"op":"edit_clip","action":"update","track":"other","clip":"keys:take","length":3}),
    );
    assert_eq!(
        s.project().unwrap().tracks[1].clips[1]
            .media
            .as_ref()
            .unwrap()
            .duration_seconds,
        1.
    );
    save(
        &mut s,
        json!({"op":"edit_time_map","changes":[{"action":"update","id":"ramp","tempo":120}]}),
    );
    assert_eq!(s.project().unwrap().tracks[1].clips[1].length, 4.);
    assert_eq!(s.project().unwrap().id, "demo");
}

#[test]
fn relinked_media_survives_reopen_and_packing_but_blocks_text_templates() {
    let (mut s, dir) = fixture();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    assert_eq!(check(&mut s), json!([{"id":"mic","state":"missing"}]));
    fs::create_dir(dir.path().join("pool")).unwrap();
    let mock = dir.path().join("pool/new file.wav");
    fs::write(&mock, b"placeholder").unwrap();
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    save(
        &mut s,
        json!({"op":"edit_media","action":"relink","id":"mic","path":"pool/new file.wav"}),
    );
    assert_eq!(s.doc.source, original.replace("pool//old", "pool/new"));
    assert_eq!(check(&mut s)[0]["state"], "available");
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    assert_eq!(check(&mut s)[0]["state"], "missing");
    save(&mut s, json!({"op":"redo"}));
    let rows = get(
        &mut s,
        json!({"op":"query","entity":"media","fields":["id","path"]}),
    );
    assert_eq!(
        rows["items"],
        json!([{"id":"mic","path":"pool/new file.wav"}])
    );
    let mut reopened = Session::open(s.path.clone(), dir.path().join("other.json"));
    assert_eq!(check(&mut reopened)[0]["state"], "available");
    assert_eq!(reopened.project().unwrap().id, "demo");
    let rejected = send(&mut s, json!({"op":"save_template","id":"Media"}));
    assert_eq!(rejected["code"], "invalid", "{rejected}");
    assert!(rejected["error"].as_str().unwrap().contains("pack_project"));
    // The original path is still retained by the resource pool after relinking.
    fs::write(dir.path().join("pool/old file.wav"), b"previous").unwrap();
    s.allow_media_dirs(vec![dir.path().join("pool")]).unwrap();
    let copies = dir.path().join("copies");
    fs::create_dir(&copies).unwrap();
    let (root, mut copy) = s.packed_test_copy("copies/fork.veltopack");
    assert_eq!(fs::read_dir(&copies).unwrap().count(), 1);
    assert_eq!(s.project().unwrap().id, "demo");
    assert_eq!(copy.project().unwrap().tracks[0].clips[1].uid, "keys:take");
    let member = &copy.project().unwrap().media[0].path;
    assert!(member.starts_with("Media/"));
    assert_eq!(fs::read(root.path().join(member)).unwrap(), b"placeholder");
    assert_eq!(fs::read_dir(root.path().join("Media")).unwrap().count(), 2);
    assert_eq!(fs::read(&mock).unwrap(), b"placeholder");
    fs::remove_file(&mock).unwrap();
    assert_eq!(check(&mut s)[0]["state"], "missing");
    fs::create_dir(&mock).unwrap();
    assert_eq!(check(&mut s)[0]["state"], "not_file");
    assert_eq!(check(&mut copy)[0]["state"], "available");
}

#[test]
fn deleting_references_and_discarding_history_keeps_original_files() {
    let (mut s, dir) = fixture();
    let pool = dir.path().join("pool");
    fs::create_dir(&pool).unwrap();
    let file = pool.join("old file.wav");
    fs::write(&file, b"original bytes").unwrap();
    assert_eq!(check(&mut s)[0]["state"], "available");
    let remove = json!({"op":"transaction","edits":[
        {"op":"edit_clip","action":"delete","track":"keys","clip":"keys:take"},
        {"op":"edit_media","action":"delete","id":"mic"}
    ]});
    save(&mut s, remove.clone());
    assert!(check(&mut s).as_array().unwrap().is_empty());
    assert_eq!(fs::read(&file).unwrap(), b"original bytes");
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(check(&mut s)[0]["state"], "available");
    save(&mut s, remove);
    assert!(s.redo.is_empty());
    for i in 0..21 {
        save(&mut s, json!({"op":"set_tempo","tempo":121+i}));
    }
    assert_eq!(s.undo.len(), 20);
    assert!(
        s.undo
            .iter()
            .all(|step| !step.source.contains("old file.wav"))
    );
    s.allow_media_dirs(vec![pool.clone()]).unwrap();
    let (_root, mut copy) = s.packed_test_copy("empty.veltopack");
    assert!(check(&mut copy).as_array().unwrap().is_empty());
    assert!(copy.undo.is_empty() && copy.redo.is_empty());
    assert_eq!(s.undo.len(), 20);
    drop(s);
    assert_eq!(fs::read(&file).unwrap(), b"original bytes");
    assert_eq!(fs::read_dir(pool).unwrap().count(), 1);
}

#[test]
fn transaction_preview_rollback_stale_revision_and_midi_guards() {
    let (mut s, _dir) = fixture();
    let revision = s.doc.revision;
    let before = s.doc.source.clone();
    let edits = json!([
        {"op":"edit_media","action":"add","id":"vox","path":"pool/vox.mock","duration_seconds":5},
        {"op":"edit_clip","action":"add","track":"keys","media_id":"vox","offset_seconds":2,"start":6}
    ]);
    let preview = send(&mut s, json!({"op":"preview_transaction","edits":edits}));
    assert_eq!(
        preview["result"]["project"]["tracks"][0]["clips"][2]["media"]["duration_seconds"],
        3.
    );
    assert_eq!(s.doc.source, before);
    let mut failed = edits.clone();
    failed[1]["duration_seconds"] = json!(4.);
    // After the ramp, two seconds span six eighth-note beats.
    let last = s.project().unwrap().beats() - 6.;
    let moved = send(
        &mut s,
        json!({"op":"preview_transaction","edits":[
            {"op":"edit_clip","action":"update","track":"keys","clip":"take","start":last}
        ]}),
    );
    assert_eq!(moved["ok"], true, "{moved}");
    for req in [
        json!({"op":"transaction","edits":failed}),
        json!({"op":"transaction","edits":[{"op":"check_media"}]}),
        json!({"op":"edit_media","action":"delete","id":"mic"}),
        json!({"op":"edit_media","action":"relink","id":"mic","path":"new.mock","duration_seconds":2}),
        json!({"op":"edit_media","action":"add","id":"bad","path":"x\nfinish"}),
        json!({"op":"edit_media","action":"add","id":"bad","path":"//server/share/file"}),
        json!({"op":"edit_media","action":"add","id":"bad","path":"file:stream"}),
        json!({"op":"edit_clip","action":"update","track":"keys","clip":"take","transpose":1}),
        json!({"op":"edit_clip","action":"update","track":"keys","clip":"take","offset_seconds":-1}),
        json!({"op":"edit_clip","action":"update","track":"keys","clip":"take","duration_seconds":0}),
        json!({"op":"edit_clip","action":"update","track":"keys","clip":"take","start":last+1.}),
        json!({"op":"edit_clip","action":"update","track":"keys","clip":"piano","duration_seconds":1}),
        json!({"op":"edit_note","action":"add","scope":"pattern","track":"keys","clip":"take","start":0,"midi":60}),
    ] {
        assert_eq!(send(&mut s, req.clone())["ok"], false, "{req}");
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty());
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    }
    save(&mut s, json!({"op":"transaction","edits":edits}));
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.doc.source, preview["result"]["source"]);
    assert_eq!(
        send(
            &mut s,
            json!({"op":"edit_media","action":"relink","revision":revision,"id":"vox","path":"new.mock"})
        )["code"],
        "conflict"
    );
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    save(
        &mut s,
        json!({"op":"transaction","edits":[{"op":"edit_clip","track":"keys","clip":"take","action":"delete"},{"op":"edit_media","action":"delete","id":"mic"}]}),
    );
    assert!(s.doc.source.contains("// reference\r\n"));
    assert!(s.project().unwrap().media.is_empty());
    fs::write(&s.path, "external change").unwrap();
    assert_eq!(
        send(&mut s, json!({"op":"transaction","edits":edits}))["code"],
        "conflict"
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external change");
}

#[test]
fn pattern_users_exclude_media_in_mixed_tracks() {
    let (mut s, _dir) = fixture();
    let result = get(
        &mut s,
        json!({"op":"query","entity":"resources","filter":{"id":"pattern:phrase"}}),
    );
    let row = &result["items"][0];
    assert_eq!(row["users"], 2);
    let refs = row["references"].as_array().unwrap();
    assert_eq!(refs.len(), 2);
    assert!(refs.iter().all(|r| r["instance"] != "keys:take"));
}

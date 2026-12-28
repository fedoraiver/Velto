//! Only parse metadata, publish marker files and commit text edits.
use super::*;

const TRACKS: &str = r#"velto 1 id freeze_test
title "Instrument"
tempo 120
meter 4/4
bars 4
media other "offline.wav" frames 48000 48000
track keys "Piano"
    sound triangle
    gain -8
    pan 0.25
    point gain fade 4 -6 linear
    mute true
    clip clip1 1:1 shared repeat 2 transpose 3 uid original:a // keep me
    clip   c 3:1 solo
end
track bass "Bass"
    solo true
    clip b 1:1 shared
    media_clip off 1:1 other 0 1
end
pattern shared 1
    note 1:1 C4 1 id n
end
pattern solo 1
    note 1:1 A3 2
end
finish"#;

fn marker(source: &str, job: &ExportJob, progress: &Progress, _: &Snapshot) -> Result<(), String> {
    let selection = job.consolidation.as_ref().unwrap();
    assert_eq!(selection.freeze_track.as_deref(), Some("keys"));
    assert_eq!(selection.clips, ["original:a", "keys:c"]);
    assert_eq!(job.source.as_deref(), Some("keys"));
    assert!(!job.through_master);
    assert_eq!(
        (job.first_frame, job.start, job.end, job.tail_frames),
        (0, 0., 16., 0)
    );
    assert_eq!((job.format, job.bit_depth), (ExportFormat::Wav, 32));
    let mut p = format::parse(source)?;
    crate::media::isolate_selection(&mut p, selection, job.start, job.end, job.sample_rate)?;
    assert!(p.media.is_empty() && p.tracks.len() == 1);
    let t = &p.tracks[0];
    assert!(!t.mute && !t.solo && t.automation.is_empty() && t.inserts.is_empty());
    assert_eq!((t.gain_db, t.pan), (0., 0.));
    assert_eq!(t.clips[0].notes.len(), 2);
    assert_eq!(t.clips[0].notes[0].midi, 63);
    if job.path.ends_with("fail.wav") {
        return Err("Simulated failure".into());
    }
    if job.path.ends_with("wait.wav") {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !progress.cancelled() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
    }
    progress.begin_publication()?;
    if !job.path.ends_with("gone.wav") {
        fs::File::create_new(&job.path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn setup(text: &str) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("instrument.velto");
    fs::write(&path, text.replace('\n', "\r\n")).unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(s.doc.error, None);
    s.export.render = marker;
    (dir, s)
}

fn run(s: &mut Session, mut request: Value) -> Outcome<Value> {
    if request.get("revision").is_none() {
        request["revision"] = json!(s.doc.revision);
    }
    s.run_command(serde_json::from_value(request).unwrap(), "mcp")
}

fn submit(s: &mut Session, path: &str) -> Outcome<Value> {
    run(
        s,
        json!({"op":"freeze_track","track":"keys","path":path,"sample_rate":44100}),
    )
}

fn finish(s: &mut Session) {
    wait_for(s, |jobs| jobs.iter().all(|j| j.state.finished()));
    assert!(s.audio.is_none() && s.export.hosted.is_empty());
    assert!(s.export.snapshots.is_empty() && s.export.media.is_empty());
}

fn resource(s: &Session, id: &str) -> Value {
    s.resource_pool()
        .unwrap()
        .rows()
        .find(|row| row["id"] == id)
        .unwrap()
}

#[test]
fn freeze_and_thaw_preserve_identities_resources_and_history() {
    let (dir, mut s) = setup(TRACKS);
    let before = s.doc.source.clone();
    let original = s.project().unwrap().tracks[0].clips.clone();
    let revision = s.doc.revision;
    let reply = submit(&mut s, "frozen.wav").unwrap();
    assert_eq!(s.doc.source, before);
    assert!(s.undo.is_empty());
    finish(&mut s);
    let job = &s.state.exports[0];
    assert_eq!(reply["jobs"], json!([job.id]));
    assert_eq!(job.state, Completed, "{:?}", job.error);
    assert_eq!(job.frames, 8 * 44100);
    let result = job.consolidation.as_ref().unwrap();
    assert_eq!(result.error, None);
    assert_eq!(result.committed_revision, Some(revision + 1));
    assert_eq!(result.clip_uid.as_deref(), Some("keys:clip2"));
    let media = result.media_id.clone();
    let resource_id = format!("media:{media}");
    assert!(!s.media.prepared(&media));
    let t = &s.project().unwrap().tracks[0];
    assert_eq!(t.clips.len(), 1);
    assert_eq!(t.clips[0].media.as_ref().unwrap().source, media);
    assert_eq!(t.frozen_clips.len(), 2);
    assert!(t.mute && t.gain_db == -8. && t.pan == 0.25 && t.automation.len() == 1);
    assert_eq!(resource(&s, "pattern:shared")["users"], 2);
    assert_eq!(
        resource(&s, "pattern:solo")["references"][0]["frozen"],
        true
    );
    assert_eq!(resource(&s, &resource_id)["users"], 1);
    assert_eq!(s.undo.len(), 1);
    let frozen = s.doc.source.clone();
    assert!(frozen.contains(
        "frozen_clip clip1 1:1 shared repeat 2 transpose 3 uid original:a // keep me\r\n"
    ));
    assert!(frozen.contains("frozen_clip   c 3:1 solo\r\n"));
    assert!(
        frozen.contains(
            before
                .split_once("track bass")
                .unwrap()
                .1
                .split_once("end")
                .unwrap()
                .0
        )
    );
    assert!(
        submit(&mut s, "twice.wav")
            .unwrap_err()
            .1
            .contains("already frozen")
    );
    assert_eq!(
        run(
            &mut s,
            json!({"op":"thaw_track","revision":revision,"track":"keys"})
        )
        .unwrap_err()
        .0,
        "conflict"
    );
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, before);
    assert_eq!(resource(&s, &resource_id)["unused"], true);
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(s.doc.source, frozen);
    run(&mut s, json!({"op":"thaw_track","track":"keys"})).unwrap();
    let thawed = s.doc.source.clone();
    assert_eq!(s.undo.len(), 2);
    assert_eq!(
        thawed
            .split_once("track keys")
            .unwrap()
            .1
            .split_once("track bass")
            .unwrap()
            .0,
        before
            .split_once("track keys")
            .unwrap()
            .1
            .split_once("track bass")
            .unwrap()
            .0
    );
    let track = &s.project().unwrap().tracks[0];
    assert!(track.frozen_clips.is_empty());
    for (now, old) in track.clips.iter().zip(&original) {
        assert_eq!(
            (&now.uid, &now.pattern, &now.notes),
            (&old.uid, &old.pattern, &old.notes)
        );
    }
    let row = resource(&s, &resource_id);
    assert_eq!(
        (row["unused"].as_bool(), row["in_source"].as_bool()),
        (Some(true), Some(true))
    );
    assert!(run(&mut s, json!({"op":"thaw_track","track":"keys"})).is_err());
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, frozen);
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(s.doc.source, thawed);
    assert!(dir.path().join("frozen.wav").is_file());
}

#[test]
fn retained_offline_versions_reserve_their_paths() {
    let (dir, mut s) = setup(TRACKS);
    run(
        &mut s,
        json!({"op":"edit_media","action":"relink","id":"other","path":"later.wav"}),
    )
    .unwrap();
    assert_eq!(
        resource(&s, "media:other")["versions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    for path in ["offline.wav", "later.wav"] {
        assert!(submit(&mut s, path).unwrap_err().1.contains("unused"));
        assert!(!dir.path().join(path).exists());
    }
    assert!(s.state.exports.is_empty());
}

#[test]
fn shared_edits_keep_the_inactive_pattern_and_other_users_of_the_wav() {
    let (dir, mut s) = setup(TRACKS);
    submit(&mut s, "shared.wav").unwrap();
    finish(&mut s);
    let media = s.state.exports[0]
        .consolidation
        .as_ref()
        .unwrap()
        .media_id
        .clone();
    let id = format!("media:{media}");
    run(
        &mut s,
        json!({"op":"protect_resource","id":id,"protected":true}),
    )
    .unwrap();
    run(&mut s, json!({"op":"transaction","edits":[
        {"op":"edit_note","action":"update","track":"bass","clip":"b","note_id":"bass:b:n","midi":69},
        {"op":"edit_clip","action":"add","track":"bass","media_id":media,"start":0,"duration_seconds":1},
        {"op":"set_track","track":"keys","pan":-0.25}
    ]})).unwrap();
    let p = s.project().unwrap();
    assert_ne!(p.tracks[1].clips[0].pattern, "shared");
    assert_eq!(p.tracks[0].frozen_clips[0].notes[0].midi, 63);
    assert_eq!(resource(&s, &id)["users"], 2);
    let before = s.doc.source.clone();
    assert!(
        run(
            &mut s,
            json!({"op":"edit_clip","action":"delete","track":"keys","clip":"clip2"})
        )
        .is_err()
    );
    assert_eq!(s.doc.source, before);
    run(&mut s, json!({"op":"thaw_track","track":"keys"})).unwrap();
    let p = s.project().unwrap();
    assert_eq!(p.tracks[0].clips[0].notes[0].midi, 63);
    assert_eq!(p.tracks[0].pan, -0.25);
    assert_eq!(p.tracks[1].clips[0].notes[0].midi, 69);
    let row = resource(&s, &id);
    assert_eq!(row["protected"], true);
    assert_eq!(row["users"], 1);
    assert_eq!(row["references"][0]["track"], "bass");
    assert!(dir.path().join("shared.wav").is_file());
}

#[test]
fn stale_freeze_and_thaw_leave_disk_and_history_alone() {
    let (dir, mut s) = setup(TRACKS);
    submit(&mut s, "stale.wav").unwrap();
    run(&mut s, json!({"op":"set_track","track":"keys","pan":0.5})).unwrap();
    let before = s.doc.source.clone();
    finish(&mut s);
    assert!(dir.path().join("stale.wav").is_file());
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.doc.source, before);
    assert!(
        s.state.exports[0]
            .consolidation
            .as_ref()
            .unwrap()
            .error
            .is_some()
    );
    submit(&mut s, "current.wav").unwrap();
    finish(&mut s);
    let frozen = s.doc.source.clone();
    fs::write(&s.path, "external save").unwrap();
    assert_eq!(
        run(&mut s, json!({"op":"thaw_track","track":"keys"}))
            .unwrap_err()
            .0,
        "conflict"
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external save");
    assert_eq!(s.doc.source, frozen);
    assert_eq!(s.undo.len(), 2);
}

#[test]
fn trusted_actions_survive_reopen_without_media_or_implicit_access() {
    let (dir, mut s) = setup(TRACKS);
    let status = s
        .simulate_media_action(
            "velto.freeze_track",
            json!({"track":"keys","path":"keys.wav"}),
        )
        .unwrap();
    assert_eq!(status["export_jobs"], json!([s.state.exports[0].id]));
    finish(&mut s);
    let media = s.state.exports[0]
        .consolidation
        .as_ref()
        .unwrap()
        .media_id
        .clone();
    let path = s.path.clone();
    drop(s);
    fs::rename(
        dir.path().join("keys.wav"),
        dir.path().join("offline.marker"),
    )
    .unwrap();
    let mut s = Session::open(path, dir.path().join("reopened.json"));
    assert_eq!(s.doc.error, None);
    assert!(!s.media.prepared(&media));
    let tracks = s
        .query("tracks", Some(json!({"frozen":true})), None, 0, 10, false)
        .unwrap();
    assert_eq!(tracks["items"][0]["id"], "keys");
    assert_eq!(tracks["total"], 1);
    s.simulate_media_action("velto.thaw_track", json!({"track":"keys"}))
        .unwrap();
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.project().unwrap().tracks[0].clips[0].uid, "original:a");
    assert_eq!(resource(&s, &format!("media:{media}"))["unused"], true);
    assert!(s.audio.is_none() && s.state.exports.is_empty());
}

#[test]
fn no_replacement_on_cancel_failure_missing_file_or_racing_save() {
    let (dir, mut s) = setup(TRACKS);
    let before = s.doc.source.clone();
    let cancel = submit(&mut s, "wait.wav").unwrap()["jobs"][0]
        .as_u64()
        .unwrap();
    s.cancel_export(cancel).unwrap();
    finish(&mut s);
    assert_eq!(s.state.exports[0].state, Cancelled);
    assert!(s.retry_export(cancel, None, None).is_err());
    submit(&mut s, "fail.wav").unwrap();
    finish(&mut s);
    assert_eq!(s.state.exports[1].state, Failed);
    submit(&mut s, "gone.wav").unwrap();
    finish(&mut s);
    assert!(
        s.state.exports[2]
            .consolidation
            .as_ref()
            .unwrap()
            .error
            .is_some()
    );
    submit(&mut s, "race.wav").unwrap();
    fs::write(&s.path, "external save").unwrap();
    finish(&mut s);
    let result = s.state.exports[3].consolidation.as_ref().unwrap();
    assert!(result.error.as_ref().unwrap().contains("Project changed"));
    assert!(result.committed_revision.is_none());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external save");
    assert!(dir.path().join("race.wav").is_file());
    assert_eq!(s.doc.source, before);
    assert!(s.undo.is_empty());
}

#[test]
fn reject_unsupported_sources_routes_processing_and_delegated_authority() {
    let curves = "curve_source rise 2\ncurve_point rise a 0 0 linear\ncurve_point rise b 2 1 linear\ncurve_instance mod rise 2 6 midi:keys:1:cc:1 m1 20 110\nfinish";
    for (source, diagnostic) in [
        (TRACKS.replace("gain -8", "output bass"), "direct master"),
        (
            TRACKS.replace("gain -8", "send room post bass -9"),
            "direct master",
        ),
        (TRACKS.replace("solo true", "output keys"), "direct master"),
        (
            TRACKS.replace("solo true", "send room pre keys -9"),
            "direct master",
        ),
        (
            TRACKS.replace("gain -8", "media_clip take 1:1 other 0 1"),
            "no media",
        ),
        (TRACKS.replace("finish", curves), "MIDI"),
        (
            TRACKS.replace("gain -8", "insert slot 1024").replace(
                "finish",
                "plugin_device fx keys slot vst3 0123456789ABCDEF0123456789ABCDEF - on\nfinish",
            ),
            "plug-ins",
        ),
    ] {
        let (_dir, mut s) = setup(&source);
        let error = submit(&mut s, "x.wav").unwrap_err();
        assert!(error.1.contains(diagnostic), "{error:?}");
        assert!(s.state.exports.is_empty() && s.export.hosted.is_empty() && s.undo.is_empty());
    }
    let (dir, mut s) = setup(TRACKS);
    fs::write(dir.path().join("original.wav"), "original").unwrap();
    for path in ["original.wav", "offline.wav", "../escape.wav", "bad.aiff"] {
        assert!(submit(&mut s, path).is_err());
    }
    for extra in [
        "request_plugin_hosts",
        "tail_frames",
        "through_master",
        "freeze_track",
    ] {
        assert!(
            serde_json::from_value::<Command>(json!({"op":"freeze_track","revision":1,
            "track":"keys","path":"x.wav",(extra):true}))
            .is_err()
        );
    }
    assert_eq!(
        fs::read_to_string(dir.path().join("original.wav")).unwrap(),
        "original"
    );
    assert!(s.state.exports.is_empty() && s.undo.is_empty());
}

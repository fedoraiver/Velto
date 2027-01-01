//! Frozen metadata and marker files only. No decoder, render plan or device.
use super::*;

const ORIGINAL: &str = r#"velto 1
title "Clips"
tempo 120
meter 4/4
bars 4
media take "original.wav" frames 192000 48000
media missing "offline.wav" frames 48000 48000
track t "Selected"
  gain -6
  pan 0.4
  mute true
  output bus
  media_clip clip1 1:2 take 0 1 reverse true gain_db -3 // keep this
  media_clip b 2:1 take 1 1 fade_in_seconds 0.25 uid old:b
  media_clip other 1:2 missing 0 1 pitch_semitones 2
end
track bus "Bus"
  media_clip sibling 1:2 missing 0 1
end
finish"#;

fn marker(source: &str, job: &ExportJob, progress: &Progress, _: &Snapshot) -> wav::Output {
    let selection = job.consolidation.as_ref().unwrap();
    let mut p = format::parse(source)?;
    crate::media::isolate_clips(
        &mut p,
        &selection.clips,
        job.start,
        job.end,
        job.sample_rate,
    )?;
    let t = &p.tracks[0];
    assert_eq!(p.tracks.len(), 1);
    assert!(!t.mute && !t.solo && t.output.is_none());
    assert_eq!((t.gain_db, t.pan), (0., 0.));
    assert_eq!(t.clips.len(), 2);
    assert!(t.clips[0].media.as_ref().unwrap().edits.reverse);
    assert_eq!(t.clips[1].uid, "old:b");
    assert!(!job.through_master);
    if job.path.ends_with("fail.wav") {
        return Err("Simulated write failure".into());
    }
    if job.path.ends_with("wait.wav") {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !progress.cancelled() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
    }
    progress.begin_publication()?;
    if !job.path.ends_with("gone.wav") {
        fs::write(&job.path, "published marker").map_err(|e| e.to_string())?;
    }
    Ok(None)
}

fn setup() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.velto");
    fs::write(&path, ORIGINAL.replace('\n', "\r\n")).unwrap();
    fs::write(dir.path().join("original.wav"), "original marker").unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(s.doc.error, None);
    s.export.render = marker;
    (dir, s)
}

fn prepare(s: &mut Session) {
    let source = s
        .project()
        .unwrap()
        .media
        .iter()
        .find(|m| m.id == "take")
        .unwrap()
        .clone();
    s.media.install_metadata(source);
}

fn request(s: &Session, path: &str) -> Value {
    json!({"op":"consolidate","revision":s.doc.revision,
        "clips":["old:b","t:clip1"],"start":0.5,"end":7,"path":path})
}

fn run(s: &mut Session, path: &str) -> u64 {
    let cmd = serde_json::from_value(request(s, path)).unwrap();
    let result = s.run_command(cmd, "mcp").unwrap();
    assert_eq!(result["revision"], s.doc.revision);
    result["jobs"][0].as_u64().unwrap()
}

fn finish(s: &mut Session) {
    wait_for(s, |jobs| jobs.iter().all(|j| j.state.finished()));
    assert!(s.audio.is_none());
    assert!(s.export.snapshots.is_empty() && s.export.media.is_empty());
}

#[test]
fn publication_replaces_only_selected_uids_once_and_undo_preserves_both_files() {
    let (dir, mut s) = setup();
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    let project_id = s.project().unwrap().id.clone();
    prepare(&mut s);
    let id = run(&mut s, "new.wav");
    assert_eq!(s.doc.source, before);
    assert!(s.undo.is_empty());
    s.media.unload("take");
    finish(&mut s);
    let job = &s.state.exports[0];
    assert_eq!(job.id, id);
    assert_eq!(job.state, Completed, "{:?}", job.error);
    assert_eq!(
        (job.first_frame, job.frames, job.bit_depth),
        (12000, 156000, 32)
    );
    let result = job.consolidation.as_ref().unwrap();
    assert_eq!(result.error, None);
    assert_eq!(result.committed_revision, Some(revision + 1));
    assert_eq!(result.clip_uid.as_deref(), Some("t:clip2"));
    assert!(!s.media.prepared(&result.media_id));
    let p = s.project().unwrap();
    assert!(!p.id_persisted && p.id == project_id);
    assert_eq!(p.media.len(), 3);
    let media = p.media.iter().find(|m| m.id == result.media_id).unwrap();
    assert_eq!(media.path, "new.wav");
    assert_eq!(
        (media.frames, media.sample_rate),
        (Some(156000), Some(48000))
    );
    let t = &p.tracks[0];
    assert!(t.mute && t.gain_db == -6. && t.output.as_deref() == Some("bus"));
    assert_eq!(t.clips.len(), 2);
    let replacement = t.clips.iter().find(|c| c.uid == "t:clip2").unwrap();
    assert_eq!((replacement.start, replacement.length), (0.5, 6.5));
    assert_eq!(replacement.media.as_ref().unwrap().source, result.media_id);
    assert!(s.doc.source.contains("// keep this\r\n"));
    assert!(
        s.doc
            .source
            .contains("other 1:2 missing 0 1 pitch_semitones 2\r\n")
    );
    assert_eq!(s.undo.len(), 1);
    let events = s
        .execute(Command::GetChanges {
            since: Some(0),
            topics: Some(vec!["export".into(), "project".into()]),
            subscription: None,
            limit: None,
        })
        .unwrap();
    let events = events["events"].as_array().unwrap();
    assert_eq!(events.len(), 3);
    assert!(
        events
            .iter()
            .all(|e| e["change_id"] == events[0]["change_id"])
    );
    assert_eq!(events[1]["data"]["revision"], revision + 1);
    assert_eq!(events[2]["data"]["state"], "completed");
    let joined = s.doc.source.clone();
    s.execute(Command::Undo {
        transaction_id: None,
        revision: revision + 1,
    })
    .unwrap();
    assert_eq!(s.doc.source, before);
    assert!(s.undo.is_empty());
    assert_eq!(
        fs::read_to_string(dir.path().join("original.wav")).unwrap(),
        "original marker"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("new.wav")).unwrap(),
        "published marker"
    );
    s.execute(Command::Redo {
        transaction_id: None,
        revision: revision + 2,
    })
    .unwrap();
    assert_eq!(s.doc.source, joined);
}

#[test]
fn trusted_action_uses_the_invocation_revision_and_the_same_queue() {
    let (_dir, mut s) = setup();
    prepare(&mut s);
    let revision = s.doc.revision;
    let result = s
        .simulate_media_action(
            "velto.consolidate",
            json!({
                "clips":["t:clip1", "old:b"], "start":0, "end":8, "path":"action.wav"
            }),
        )
        .unwrap();
    assert_eq!(result["export_jobs"], json!([s.state.exports[0].id]));
    assert_eq!(s.doc.revision, revision);
    finish(&mut s);
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn failed_cancelled_and_missing_outputs_never_replace_or_retry() {
    let (_dir, mut s) = setup();
    prepare(&mut s);
    let before = s.doc.source.clone();
    let running = run(&mut s, "wait.wav");
    let queued = run(&mut s, "pending.wav");
    s.cancel_export(queued).unwrap();
    s.cancel_export(running).unwrap();
    finish(&mut s);
    assert!(s.state.exports.iter().all(|j| j.state == Cancelled));
    let failed = run(&mut s, "fail.wav");
    finish(&mut s);
    assert_eq!(s.state.exports.last().unwrap().state, Failed);
    for id in [running, queued, failed] {
        assert!(s.retry_export(id, None, None).is_err());
    }
    run(&mut s, "gone.wav");
    finish(&mut s);
    let result = s
        .state
        .exports
        .last()
        .unwrap()
        .consolidation
        .as_ref()
        .unwrap();
    assert!(result.error.is_some() && result.committed_revision.is_none());
    assert_eq!(s.doc.source, before);
    assert!(s.undo.is_empty());
}

#[test]
fn intervening_revision_or_unobserved_disk_save_keeps_published_file_separate() {
    for external in [true, false] {
        let (dir, mut s) = setup();
        prepare(&mut s);
        let revision = s.doc.revision;
        run(&mut s, "new.wav");
        if external {
            fs::write(&s.path, "invalid external save").unwrap();
        } else {
            s.execute(
                serde_json::from_value(json!({"op":"set_tempo","revision":revision,"tempo":110}))
                    .unwrap(),
            )
            .unwrap();
        }
        let text = fs::read_to_string(&s.path).unwrap();
        let current = s.doc.revision;
        let undo = s.undo.len();
        finish(&mut s);
        let result = s.state.exports[0].consolidation.as_ref().unwrap();
        assert!(result.error.as_ref().unwrap().contains("Project changed"));
        assert!(result.committed_revision.is_none());
        assert!(dir.path().join("new.wav").is_file());
        assert_eq!(fs::read_to_string(&s.path).unwrap(), text);
        assert_eq!((s.doc.revision, s.undo.len()), (current, undo));
    }
}

#[test]
fn rejects_offline_partial_and_ambiguous_inputs_before_submission() {
    let (dir, mut s) = setup();
    let original = s.doc.source.clone();
    let reject = |s: &mut Session, overrides: Value| {
        let mut q = request(s, "new.wav");
        q.as_object_mut()
            .unwrap()
            .extend(overrides.as_object().unwrap().clone());
        s.execute(serde_json::from_value(q).unwrap()).unwrap_err()
    };
    assert!(reject(&mut s, json!({})).1.contains("prepare_media"));
    prepare(&mut s);
    assert_eq!(reject(&mut s, json!({"revision":0})).0, "conflict");
    assert!(
        reject(&mut s, json!({"clips":["t:other"]}))
            .1
            .contains("prepare_media")
    );
    let mut selected = s.project().unwrap().clone();
    crate::media::isolate_clips(&mut selected, &["t:other".into()], 0.5, 7., 48000).unwrap();
    let region = selected.tracks[0].clips[0].media.as_ref().unwrap();
    assert_eq!(region.edits.pitch_semitones, 2.);
    assert_eq!(region.output_seconds(), 1.);
    for overrides in [
        json!({"clips":[]}),
        json!({"clips":["t:clip1","t:clip1"]}),
        json!({"clips":["t:clip1","bus:sibling"]}),
        json!({"clips":["b"]}),
        json!({"start":2}),
        json!({"end":5}),
        json!({"sample_rate":1}),
        json!({"path":"original.wav"}),
        json!({"path":"offline.wav"}),
        json!({"path":"x.aiff"}),
    ] {
        assert_eq!(reject(&mut s, overrides).0, "invalid");
    }
    assert_eq!(s.doc.source, original);
    assert!(s.undo.is_empty() && s.state.exports.is_empty() && s.audio.is_none());
    assert!(!dir.path().join("new.wav").exists());
}

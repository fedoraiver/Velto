//! Queue and planning tests only. No device, DSP or audio writer is involved.
use super::*;
use crate::{api::Command, format};
#[path = "consolidation_tests.rs"]
mod consolidation;
#[path = "freeze_tests.rs"]
mod freeze;
#[path = "tests/offline.rs"]
mod offline;
#[path = "tests/package_consolidation.rs"]
mod package_consolidation;
use std::{
    fs, thread,
    time::{Duration, Instant},
};

const SOURCE: &str = r#"velto 1
title "Queue"
tempo 120
meter 4/4
bars 4
track left "Keys"
    gain -3
    output bus
    clip c 2:1 p
end
track right "Keys"
    output bus
    clip d 3:1 p
end
track bus "Group"
    output sum
    gain -6
    clip e 1:1 p
end
track sum "Sum"
    clip f 1:1 p
end
pattern p 1
    note 1:1 A4 1
end
finish"#;

fn fake(source: &str, job: &ExportJob, progress: &Progress, _media: &Snapshot) -> wav::Output {
    assert_eq!(source, SOURCE);
    progress.written.store(7, Ordering::Relaxed);
    if job.path.ends_with("wait.wav") {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !progress.cancelled() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(1));
        }
    }
    if job.path.ends_with("fail.wav") {
        return Err("Simulated write failure".into());
    }
    progress.begin_publication()?;
    Ok(None)
}

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.velto");
    fs::write(&path, SOURCE).unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    s.export.render = fake;
    assert!(s.doc.error.is_none(), "{:?}", s.doc.error);
    (dir, s)
}

fn submit(s: &mut Session, outputs: Value) -> Outcome<Value> {
    let cmd = serde_json::from_value(json!({
        "op":"queue_exports","revision":s.doc.revision,
        "start":0.25,"end":12.75,"sample_rate":44100,"outputs":outputs
    }))
    .unwrap();
    s.run_command(cmd, "client")
}

#[test]
fn export_attempts_deny_implicit_and_delegated_native_execution() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("frozen.velto");
    let text = SOURCE
        .replacen("    gain -3", "    insert slot 0\n    gain -3", 1)
        .replace(
            "finish",
            "plugin_device fx left slot vst3 0123456789ABCDEF0123456789ABCDEF - on\nfinish",
        );
    fs::write(&path, text).unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    session.export.render = fake;
    assert!(session.doc.error.is_none(), "{:?}", session.doc.error);
    let revision = session.doc.revision;
    let batch = |prompt: bool| {
        serde_json::from_value::<Command>(json!({
            "op":"queue_exports","revision":revision,"request_plugin_hosts":prompt,
            "outputs":[{"path":"right.wav","source":"right"},{"path":"mix.wav"}]
        }))
        .unwrap()
    };
    for origin in ["mcp", "script", "client", "node"] {
        assert_eq!(
            session.run_command(batch(true), origin).unwrap_err().0,
            "denied"
        );
    }
    for origin in ["gui", "cli"] {
        assert_eq!(
            session.run_command(batch(false), origin).unwrap_err().0,
            "denied"
        );
        // The test executable cannot offer native approval or load a bridge.
        assert!(session.run_command(batch(true), origin).is_err());
    }
    assert_eq!(
        session.export_wav("whole.wav".into()).unwrap_err().0,
        "denied"
    );
    assert!(session.state.exports.is_empty() && session.export.hosted.is_empty());
    assert!(session.export.active.is_none() && session.export.snapshots.is_empty());
    assert_eq!(session.export.next, 0);
    assert_eq!(session.doc.revision, revision);
}

#[test]
fn realtime_loudness_batch_keeps_the_input_and_bounds_the_complete_tail() {
    use crate::model::loudness::MAX_LOUDNESS_FRAMES as LIMIT;
    let request = json!({
        "op":"queue_exports", "revision":17, "outputs":[{"path":"mix.wav"}],
        "sample_rate":48000, "realtime":true, "realtime_input":"line",
        "tail_frames":2, "loudness":{"target_lufs":-18.0, "true_peak_dbtp":-1.5}
    });
    let Command::QueueExports(batch) = serde_json::from_value(request.clone()).unwrap() else {
        panic!("Expected an export batch");
    };
    assert!(batch.realtime);
    assert_eq!(batch.realtime_input.as_deref(), Some("line"));
    assert_eq!(json!(batch.loudness), request["loudness"]);
    assert_eq!(batch.output_frames(LIMIT - 2, 48000).unwrap(), LIMIT);
    assert_eq!(
        batch.output_frames(LIMIT - 1, 48000).unwrap_err().0,
        "invalid"
    );
}

#[test]
fn loudness_budget_includes_the_tail_before_queue_admission() {
    use crate::model::loudness::MAX_LOUDNESS_FRAMES as LIMIT;
    let mut batch: ExportBatch = serde_json::from_value(json!({
        "revision":1, "outputs":[{"path":"mix.wav"}], "tail_frames":2,
        "loudness":{"true_peak_dbtp":-1}
    }))
    .unwrap();
    assert_eq!(batch.output_frames(LIMIT - 2, 48000).unwrap(), LIMIT);
    assert_eq!(
        batch.output_frames(LIMIT - 1, 48000).unwrap_err().0,
        "invalid"
    );
    assert!(batch.output_frames(u64::MAX, 48000).is_err());
    batch.loudness = None;
    assert_eq!(batch.output_frames(LIMIT - 1, 48000).unwrap(), LIMIT + 1);
    batch.tail_frames = 30 * 48000 + 1;
    assert!(batch.output_frames(1, 48000).is_err());
}

#[test]
fn loudness_batch_rejects_invalid_settings_and_retries_the_frozen_request() {
    let (_dir, mut s) = fixture();
    // Keep all jobs pending, including the retry.
    let _backup = s.background.try_start(Work::Backup, &mut None).unwrap();
    let _discovery = s.background.try_start(Work::Discovery, &mut None).unwrap();
    let revision = s.doc.revision;
    let command = |settings: Value| {
        serde_json::from_value(json!({
            "op":"queue_exports","revision":revision,"loudness":settings,
            "outputs":[{"path":"mix.aif"},{"path":"bus.aif","source":"bus"}],
            "format":"aiff","bit_depth":24,"start":1,"end":2,"tail_frames":480
        }))
        .unwrap()
    };
    for invalid in [
        json!({}),
        json!({"target_lufs":1}),
        json!({"true_peak_dbtp":-21}),
    ] {
        assert_eq!(
            s.run_command(command(invalid), "cli").unwrap_err().0,
            "invalid"
        );
        assert!(s.state.exports.is_empty() && s.export.snapshots.is_empty());
        assert_eq!(s.export.next, 0);
    }
    let settings = json!({"target_lufs":-16.0, "true_peak_dbtp":-1.0});
    let result = s.run_command(command(settings.clone()), "cli").unwrap();
    assert_eq!(result["jobs"], json!([1, 2]));
    for job in result["status"]["exports"].as_array().unwrap() {
        assert_eq!(job["loudness"], settings);
        assert_eq!(job["frames"], 24480);
        assert_eq!(job["state"], "queued");
    }
    assert_eq!(s.cancel_export(2).unwrap()["job"]["loudness"], settings);
    let retry = s.retry_export(2, Some("another.aif".into()), None).unwrap();
    assert_eq!(retry["job"]["loudness"], settings);
    assert_eq!(retry["job"]["attempt"], 2);
    assert_eq!(retry["job"]["written"], 0);
    assert!(s.export.active.is_none() && s.undo.is_empty());
    assert_eq!(s.doc.revision, revision);
}

#[test]
fn tail_frames_are_bounded_and_uniform_for_mix_and_stem_metadata() {
    let (_dir, mut s) = fixture();
    let revision = s.doc.revision;
    let batch = |tail| {
        serde_json::from_value::<Command>(json!({"op":"queue_exports","revision":revision,
        "outputs":[{"path":"mix.wav"},{"path":"stem.wav","source":"bus"}],
        "start":1,"end":2,"sample_rate":48000,"tail_frames":tail}))
        .unwrap()
    };
    assert!(s.run_command(batch(1_440_001), "cli").is_err());
    assert!(s.state.exports.is_empty());
    s.run_command(batch(480), "cli").unwrap();
    for job in &s.state.exports {
        assert_eq!(
            (job.first_frame, job.frames, job.tail_frames),
            (24000, 24480, 480)
        );
    }
    wait_for(&mut s, |jobs| jobs.iter().all(|j| j.state == Completed));
}

fn wait_for(s: &mut Session, ready: impl Fn(&[ExportJob]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ready(&s.state.exports) {
        assert!(Instant::now() < deadline, "{:?}", s.state.exports);
        s.poll_exports();
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn formats_keep_aligned_frames_and_retry_the_original_options() {
    let (_dir, mut s) = fixture();
    let revision = s.doc.revision;
    for (format, bits, suffix) in [
        ("wav", 16, "wav"),
        ("wav", 24, "WAV"),
        ("wav", 32, "wav"),
        ("aiff", 16, "aif"),
        ("aiff", 24, "AIFF"),
    ] {
        let cmd = serde_json::from_value(json!({
            "op":"queue_exports","revision":revision,"format":format,"bit_depth":bits,
            "start":0.25,"end":12.75,"sample_rate":44100,
            "outputs":[
                {"path":format!("mix-{bits}.{suffix}")},
                {"source":"bus","path":format!("bus-{bits}.{suffix}"),"through_master":true}
            ]
        }))
        .unwrap();
        let reply = s.run_command(cmd, "client").unwrap();
        for job in reply["status"]["exports"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .take(2)
        {
            assert_eq!(job["format"], format);
            assert_eq!(job["bit_depth"], bits);
            assert_eq!(job["first_frame"], 5513);
            assert_eq!(job["frames"], 275625);
        }
    }
    // No polling yet, so only the first job could have started.
    let id = s.state.exports.last().unwrap().id;
    s.cancel_export(id).unwrap();
    let retry = |path: &str| Command::RetryExport {
        job: id,
        path: Some(path.into()),
        priority: None,
    };
    assert!(s.run_command(retry("new.wav"), "client").is_err());
    let job = s.state.exports.last().unwrap();
    assert_eq!((job.attempt, job.state), (1, Cancelled));
    s.run_command(retry("new.AIF"), "client").unwrap();
    wait_for(&mut s, |jobs| jobs.iter().all(|j| j.state.finished()));
    let job = s.state.exports.last().unwrap();
    assert_eq!((job.id, job.attempt, job.state), (id, 2, Completed));
    assert_eq!((job.format, job.bit_depth), (ExportFormat::Aiff, 24));
    assert_eq!(
        (job.first_frame, job.frames, job.written),
        (5513, 275625, 275625)
    );
    assert!(job.through_master && job.source.as_deref() == Some("bus"));
    let page = s
        .execute(Command::GetChanges {
            since: Some(0),
            topics: Some(vec!["export".into()]),
            subscription: None,
            limit: Some(100),
        })
        .unwrap();
    let events = page["events"].as_array().unwrap();
    for state in ["queued", "cancelled", "failed", "completed"] {
        assert!(
            events.iter().any(|e| {
                let data = &e["data"];
                data["format"] == "aiff"
                    && data["bit_depth"] == 24
                    && data["state"] == state
                    && (state == "failed" || data["id"] == id)
            }),
            "{events:?}"
        );
    }
    assert!(!page.to_string().contains("new."));
    assert!(s.undo.is_empty());
    assert_eq!(s.doc.revision, revision);
}

#[test]
fn invalid_formats_and_mismatched_paths_reject_the_entire_batch() {
    let (_dir, mut s) = fixture();
    for (format, bits, first, second) in [
        ("wav", 8, "a.wav", "b.wav"),
        ("wav", 24, "a.wav", "b.aif"),
        ("aiff", 32, "a.aif", "b.aiff"),
        ("aiff", 24, "a.aiff", "b.wav"),
        ("aiff", 16, "a.aiff", "b.aifc"),
        ("wav", 32, "a.wav", "b"),
    ] {
        let cmd = serde_json::from_value(json!({
            "op":"queue_exports","revision":s.doc.revision,"format":format,"bit_depth":bits,
            "outputs":[{"path":first},{"path":second}]
        }))
        .unwrap();
        assert_eq!(s.run_command(cmd, "client").unwrap_err().0, "invalid");
    }
    assert!(
        s.state.exports.is_empty() && s.export.active.is_none() && s.export.snapshots.is_empty()
    );
    assert_eq!(s.export.next, 0);
}

#[test]
fn export_job_snapshots_require_the_resolved_format_and_tail() {
    let (_dir, mut s) = fixture();
    let reply = s.export_wav("default.wav".into()).unwrap();
    let snapshot = &reply["status"]["exports"][0];
    let job = serde_json::from_value::<ExportJob>(snapshot.clone()).unwrap();
    assert_eq!(job.format, ExportFormat::Wav);
    assert_eq!(job.bit_depth, 16);
    assert_eq!(job.sample_rate, 48000);
    for field in ["format", "bit_depth", "tail_frames"] {
        let mut incomplete = snapshot.clone();
        incomplete.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<ExportJob>(incomplete).is_err());
    }
    wait_for(&mut s, |jobs| jobs[0].state == Completed);
}

#[test]
fn frame_limits_include_the_selected_container_and_stereo_frame_size() {
    use crate::audio::export_format::FileSpec;
    use ExportFormat::*;
    for (format, bits, limit, overhead) in [
        (Wav, 16, u32::MAX, 36),
        (Wav, 24, u32::MAX, 36),
        (Wav, 32, u32::MAX, 50),
        (Aiff, 16, i32::MAX as u32, 46),
        (Aiff, 24, i32::MAX as u32, 46),
    ] {
        let max = u64::from(limit - overhead) / (u64::from(bits) / 8 * 2);
        assert!(FileSpec::new(format, bits, max).is_ok());
        for bad in [0, max + 1, u64::MAX] {
            assert!(FileSpec::new(format, bits, bad).is_err());
        }
    }
}

#[test]
fn three_files_align_and_only_the_failure_retries_on_the_original_snapshot() {
    let (dir, mut s) = fixture();
    let revision = s.doc.revision;
    s.state.master_gain = -5.;
    let reply = submit(
        &mut s,
        json!([
            {"source":"left","path":"left.wav"},
            {"source":"right","path":"fail.wav","through_master":true},
            {"source":"bus","path":"group.wav"}
        ]),
    )
    .unwrap();
    let ids: Vec<u64> = serde_json::from_value(reply["jobs"].clone()).unwrap();
    assert_eq!(ids.len(), 3);
    assert_eq!(
        s.state
            .exports
            .iter()
            .filter(|j| j.state == Running)
            .count(),
        1
    );
    for job in &s.state.exports {
        assert_eq!((job.format, job.bit_depth), (ExportFormat::Wav, 16));
        assert_eq!((job.first_frame, job.frames), (5513, 275625));
        assert_eq!((job.start, job.end), (0.25, 12.75));
        assert_eq!(job.master_gain, -5.);
    }
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    // A second session has its own queue. Edits here must not change the
    // snapshot used by the pending jobs or the later retry.
    let (_other_dir, mut other) = fixture();
    assert!(other.state.exports.is_empty());
    s.execute(Command::SetTempo {
        revision,
        tempo: 90.,
    })
    .unwrap();
    s.state.master_gain = -12.;
    assert_ne!(s.doc.source, SOURCE);
    assert_ne!(s.doc.revision, revision);
    wait_for(&mut s, |jobs| jobs.iter().all(|j| j.state.finished()));
    let jobs = &s.state.exports;
    assert_eq!(
        (jobs[0].state, jobs[1].state, jobs[2].state),
        (Completed, Failed, Completed)
    );
    assert_eq!(jobs[1].error.as_deref(), Some("Simulated write failure"));
    assert!(other.retry_export(ids[1], None, None).is_err());
    assert!(s.retry_export(ids[0], None, None).is_err());
    // A directory at the destination exercises no-clobber without creating a WAV.
    fs::create_dir(dir.path().join("left.wav")).unwrap();
    assert!(
        s.retry_export(ids[1], Some("left.wav".into()), None)
            .is_err()
    );
    s.retry_export(ids[1], Some("again.wav".into()), None)
        .unwrap();
    wait_for(&mut s, |jobs| jobs.iter().all(|j| j.state.finished()));
    let jobs = &s.state.exports;
    assert_eq!(
        jobs.iter().map(|j| j.attempt).collect::<Vec<_>>(),
        [1, 1, 2]
    );
    assert!(
        jobs.iter()
            .all(|j| j.state == Completed && j.frames == j.written)
    );
    assert_eq!(jobs[2].id, ids[1]);
    assert_eq!(jobs[2].revision, revision);
    assert_eq!(jobs[2].master_gain, -5.);
    assert_eq!(Path::new(&jobs[2].path), dir.path().join("again.wav"));
    assert!(s.export.snapshots.is_empty());
    let events = s
        .execute(Command::GetChanges {
            since: Some(0),
            topics: Some(vec!["export".into()]),
            subscription: None,
            limit: None,
        })
        .unwrap();
    let events = events["events"].as_array().unwrap();
    assert_eq!(events.len(), 8);
    assert!(
        events[..3]
            .iter()
            .all(|e| e["change_id"] == reply["change_id"])
    );
    assert_eq!(events[6]["change_id"], events[7]["change_id"]);
    assert_ne!(events[0]["change_id"], events[7]["change_id"]);
    assert_eq!(events[7]["data"]["id"], ids[1]);
    assert_eq!(events[7]["data"]["state"], "completed");
}

#[test]
fn background_pressure_preserves_queued_priority_summary_and_cancellation() {
    let (_dir, mut s) = fixture();
    let _backup = s.background.try_start(Work::Backup, &mut None).unwrap();
    let _discovery = s.background.try_start(Work::Discovery, &mut None).unwrap();
    let revision = s.doc.revision;
    submit(&mut s, json!([{"path":"a.wav"},{"path":"b.wav"}])).unwrap();
    let high = serde_json::from_value(json!({
        "op":"queue_exports", "revision":revision, "priority":5,
        "outputs":[{"path":"first.wav"}]
    }))
    .unwrap();
    s.run_command(high, "client").unwrap();
    assert!(s.state.exports.iter().all(|job| job.state == Queued));
    for index in [2, 0, 1] {
        s.poll_exports();
        assert!(s.export.active.is_none() && s.export.waiting.is_some());
        let job = &s.state.exports[index];
        let status = s.state.export.as_ref().unwrap();
        assert_eq!(status.path, job.path);
        assert!(!status.done);
        s.cancel_export(job.id).unwrap();
    }
    assert!(s.export.waiting.is_none());
    assert!(s.state.exports.iter().all(|job| job.state == Cancelled));
    let status = s.state.export.as_ref().unwrap();
    assert!(status.done && status.error.is_some());
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
}

#[test]
fn cancellation_and_priority_work_across_batches_without_preemption() {
    let (_dir, mut s) = fixture();
    submit(
        &mut s,
        json!([{"path":"wait.wav"},{"path":"second.wav"},{"path":"third.wav"}]),
    )
    .unwrap();
    wait_for(&mut s, |jobs| jobs[0].written == 7);
    let high = serde_json::from_value(json!({"op":"queue_exports","revision":s.doc.revision,
        "priority":5, "outputs":[{"path":"first.wav"}]}))
    .unwrap();
    s.run_command(high, "client").unwrap();
    let ids: Vec<_> = s.state.exports.iter().map(|j| j.id).collect();
    s.cancel_export(ids[1]).unwrap();
    assert_eq!(s.state.exports[1].state, Cancelled);
    s.cancel_export(ids[0]).unwrap();
    assert_eq!(s.state.exports[0].state, Cancelling);
    wait_for(&mut s, |jobs| jobs[0].state == Cancelled);
    assert_eq!(s.state.exports[3].state, Running);
    assert_eq!(s.state.exports[2].state, Queued);
    s.retry_export(ids[1], None, None).unwrap();
    wait_for(&mut s, |jobs| jobs.iter().all(|j| j.state.finished()));
    assert_eq!(s.state.exports.last().unwrap().attempt, 2);
    assert!(s.cancel_export(ids[3]).is_err());
    let progress = Progress::default();
    progress.begin_publication().unwrap();
    assert!(!progress.cancel());
}

#[test]
fn invalid_requests_are_atomic_and_do_not_start_a_worker() {
    let (_dir, mut s) = fixture();
    for outputs in [
        json!([]),
        json!([{"path":"a.wav"},{"source":"missing","path":"b.wav"}]),
        json!([{"path":"a.wav"},{"path":"a.wav"}]),
        json!([{"path":"a.wav"},{"path":"./a.wav"}]),
        json!([{"path":"x.txt"}]),
        json!([{"path":"mix.wav","through_master":false}]),
        json!(vec![json!({"path":"file.wav"}); LIMIT + 1]),
    ] {
        assert!(submit(&mut s, outputs).is_err());
    }
    let p = s.project().unwrap();
    for (start, end, rate) in [
        (0., 2., 8000),
        (-1., 2., 48000),
        (2., 2., 44100),
        (0., 17., 96000),
        (0., 1e-10, 48000),
    ] {
        assert!(wav::frame_range(p, start, end, rate).is_err());
    }
    let cmd = serde_json::from_value(json!({"op":"queue_exports","revision":s.doc.revision-1,
        "outputs":[{"path":"x.wav"}]}))
    .unwrap();
    assert_eq!(s.execute(cmd).unwrap_err().0, "conflict");
    assert!(s.state.exports.is_empty() && s.export.active.is_none());
}

#[test]
fn routing_plan_preserves_leading_silence_and_original_mute_and_solo_masks() {
    let p = format::parse(SOURCE).unwrap();
    let mut left = p.clone();
    wav::isolate(&mut left, "left", false).unwrap();
    assert_eq!(left.tracks[0].clips[0].start, 4.);
    assert_eq!(left.tracks[0].gain_db, -3.);
    assert!(left.tracks[0].output.is_none());
    assert!(left.tracks[1..].iter().all(|t| t.clips.is_empty()));
    let mut bus = p.clone();
    wav::isolate(&mut bus, "bus", true).unwrap();
    assert_eq!(bus.tracks[2].output.as_deref(), Some("sum"));
    assert_eq!(bus.tracks[2].gain_db, -6.);
    assert!(bus.tracks[..3].iter().all(|t| t.clips.len() == 1));
    assert!(bus.tracks[3].clips.is_empty());
    let mut solo = p.clone();
    solo.tracks[0].solo = true;
    wav::isolate(&mut solo, "bus", false).unwrap();
    assert_eq!(solo.tracks[0].clips.len(), 1);
    assert!(solo.tracks[1..].iter().all(|t| t.clips.is_empty()));
    let mut muted = p;
    muted.tracks[3].mute = true;
    wav::isolate(&mut muted, "left", false).unwrap();
    assert!(muted.tracks.iter().all(|t| t.clips.is_empty()));
}

#[test]
fn only_authorized_scripts_can_submit_named_outputs_and_priority() {
    use sha2::{Digest, Sha256};
    let (dir, mut s) = fixture();
    let source = r#"def run(ctx):
    outputs = [{"source": t.id, "path": t.id + "-custom.aiff"} for t in ctx.project.tracks[:2]]
    ctx.actions.invoke("velto.queue_exports", outputs=outputs, priority=12, format="aiff", bit_depth=24)
"#;
    fs::write(dir.path().join("export.py"), source).unwrap();
    let manifest = dir.path().join("actions.json");
    for allowed in [false, true] {
        let mut permissions = vec!["actions.invoke", "project.read", "transport.write"];
        if allowed {
            permissions.push("exports.write");
        }
        let entry = json!({"id":"user.batch","name":"Batch","description":"Test export permissions",
            "path":"export.py","sha256":format!("{:x}",Sha256::digest(source.as_bytes())),
            "permissions":permissions,"timeout_ms":15000});
        fs::write(&manifest, json!({"actions":[entry]}).to_string()).unwrap();
        s.trust_actions(manifest.clone()).unwrap();
        let cmd = serde_json::from_value(json!({"op":"execute_action","id":"user.batch"})).unwrap();
        let action = s.run_command(cmd, "client").unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let result = loop {
            s.poll_automation();
            let status = s
                .execute(Command::GetActionsStatus {
                    job: action["job"].as_u64(),
                    origin: None,
                })
                .unwrap();
            let task = &status["tasks"][0];
            if task["state"] != "running" {
                break task.clone();
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        };
        if allowed {
            assert_eq!(result["state"], "completed", "{result}");
            assert_eq!(result["export_jobs"].as_array().unwrap().len(), 2);
            wait_for(&mut s, |jobs| jobs.iter().all(|j| j.state.finished()));
            assert!(s.state.exports.iter().all(|j| j.priority == 12
                && j.path.ends_with("-custom.aiff")
                && j.format == ExportFormat::Aiff
                && j.bit_depth == 24));
        } else {
            assert_eq!(result["code"], "denied", "{result}");
            assert!(s.state.exports.is_empty());
        }
    }
}

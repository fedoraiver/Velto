use super::*;
use crate::model::{ExportJob, ExportState};

impl Runtime {
    // Register the same private cause as a direct GUI submission without
    // asking the queue to create a worker or resolve a module.
    pub(in crate::session) fn register_freeze_fixture(&mut self, job: &ExportJob, epoch: u64) {
        let mut cause = self
            .cause("gui", "freeze_track")
            .freeze_submission(true)
            .unwrap();
        cause.draft_epoch = epoch;
        self.submitting = Some(cause);
        self.export_event(job);
        self.submitting = None;
    }
}

#[test]
fn hosted_freeze_rechecks_the_requested_capability_and_original_epoch() {
    let mut runtime = Runtime::default();
    for source in ["gui", "cli", "client", "mcp", "node"] {
        let direct = runtime.cause(source, "freeze_track");
        assert_eq!(
            direct.freeze_submission(true).is_ok(),
            matches!(source, "gui" | "cli")
        );
        let action = runtime
            .action_cause(source, &json!({"id":"nested"}))
            .unwrap();
        assert_eq!(action.freeze_submission(true).err().unwrap().0, "denied");
        assert!(
            !action
                .freeze_submission(false)
                .unwrap()
                .freeze_plugin_request
        );
    }
    let mut job = queued_job(6);
    job.consolidation = Some(crate::model::Consolidation {
        freeze_track: Some("keys".into()),
        clips: vec!["keys:a".into()],
        media_id: "take".into(),
        media_path: "Media/take.wav".into(),
        committed_revision: None,
        clip_uid: None,
        error: None,
    });
    runtime.register_freeze_fixture(&job, 13);
    job.state = ExportState::Completed;
    for current in [None, Some(0), Some(14)] {
        assert_eq!(
            runtime
                .check_replacement(&job, current, |_| panic!("stale grant"))
                .unwrap_err()
                .0,
            "denied"
        );
    }
    for valid in [false, true] {
        let result = runtime.check_replacement(&job, Some(13), |command| {
            assert!(matches!(command, Command::FreezeTrack {
                revision: 6, sample_rate: Some(48000), track, request_plugin_hosts: true
            } if track == "keys"));
            valid.then_some(()).ok_or_else(denied)
        });
        assert_eq!(result.is_ok(), valid);
    }
    runtime.export_event(&job);
    assert_eq!(
        runtime
            .check_replacement(&job, Some(13), |_| Ok(()))
            .unwrap_err()
            .0,
        "denied"
    );
}

#[test]
fn draft_authority_for_worker_reads_and_completion_is_independent_of_selection() {
    let runtime = Runtime::default();
    let mut cause = runtime
        .action_cause("gui", &json!({"id":"observer"}))
        .unwrap();
    cause.draft_epoch = 7;
    for selection in [None, Some(7), Some(91)] {
        cause.context_connection = selection;
        cause.check_epoch(Some(7)).unwrap();
        // Revocation, switching out of managed mode and reauthorization all
        // invalidate the pending request, even with the same selection.
        for current in [None, Some(0), Some(8)] {
            assert_eq!(cause.check_epoch(current).unwrap_err().0, "denied");
        }
    }
}

#[test]
fn draft_authority_for_export_requires_original_epoch_and_current_command_grant() {
    let mut runtime = Runtime::default();
    let mut cause = runtime
        .action_cause("gui", &json!({"id":"nested"}))
        .unwrap();
    cause.draft_epoch = 11;
    for freeze in [false, true] {
        let mut job = queued_job(4);
        job.consolidation = Some(crate::model::Consolidation {
            freeze_track: freeze.then(|| "keys".into()),
            clips: vec!["keys:one".into()],
            media_id: "take".into(),
            media_path: "Media/take.wav".into(),
            clip_uid: None,
            committed_revision: None,
            error: None,
        });
        runtime.submitting = Some(cause.clone());
        runtime.export_event(&job);
        runtime.submitting = None;
        for current in [None, Some(0), Some(12)] {
            let stale = runtime.check_replacement(&job, current, |_| panic!("stale grant"));
            assert_eq!(stale.unwrap_err().0, "denied");
        }
        let rejected = runtime.check_replacement(&job, Some(11), |_| Err(denied()));
        assert_eq!(rejected.unwrap_err().0, "denied");
        runtime
            .check_replacement(&job, Some(11), |command| {
                match command {
                    Command::FreezeTrack {
                        revision: 4, track, ..
                    } if freeze => assert_eq!(track, "keys"),
                    Command::Consolidate {
                        revision: 4,
                        clips,
                        path,
                        ..
                    } if !freeze => {
                        assert_eq!(clips[0], "keys:one");
                        assert_eq!(path, &job.path);
                    }
                    _ => panic!("Unexpected replacement command"),
                }
                Ok(())
            })
            .unwrap();
        job.state = ExportState::Completed;
        runtime.export_event(&job);
        let duplicate = runtime.check_replacement(&job, Some(11), |_| Ok(()));
        assert_eq!(duplicate.unwrap_err().0, "denied");
    }

    let direct = runtime.cause("client", "consolidate");
    direct
        .check_command(Some(0), || panic!("unmanaged session"))
        .unwrap();
    assert_eq!(
        direct.check_command(Some(11), || Ok(())).unwrap_err().0,
        "denied"
    );
}

fn session() -> (tempfile::TempDir, Session) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("events.velto");
    std::fs::write(&path, crate::package::sketch_source()).unwrap();
    let session = Session::open(path, directory.path().join("settings.json"));
    (directory, session)
}

#[test]
fn stop_sounds_publishes_transport_only_after_success_without_opening_output() {
    let (_dir, mut s) = session();
    s.state.beat = 2.5;
    let revision = s.doc.revision;
    let before = json!({"revision":revision,"status":s.state});
    let since = s.automation.cursor;
    s.run_command(
        Command::StopSounds {
            track: Some("missing".into()),
        },
        "cli",
    )
    .unwrap_err();
    assert_eq!(s.automation.cursor, since);
    for track in [None, Some("keys".to_owned())] {
        let result = s.run_command(Command::StopSounds { track }, "cli").unwrap();
        assert_eq!(result, before);
        let event = &s.automation.events.back().unwrap().value;
        assert_eq!(event["topic"], "transport");
        assert_eq!(event["operation"], "stop_sounds");
        assert_eq!(event["source"], "cli");
        assert_eq!(event["data"]["beat"], 2.5);
        assert_eq!(event["data"]["revision"], revision);
    }
    assert_eq!(s.automation.cursor, since + 2);
    assert!(s.audio.is_none() && s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn stop_sounds_scripts_require_transport_write_and_reject_preview() {
    let (_dir, mut s) = session();
    let since = s.automation.cursor;
    let mut run = |permissions: &[&str], preview: bool, arguments: Value| {
        let info = json!({"id":"user.silence","kind":"script","permissions":permissions});
        let mut task = Task {
            targets: None,
            armed_connection: None,
            worker: None,
            status: json!({"base_revision":s.doc.revision,"preview":preview}),
            cause: s.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: s.automation.catalog,
            stop_epoch: s.automation.timed.stop_epoch,
        };
        let mut reply =
            json!({"edits":[],"actions":[{"id":"velto.stop_sounds","arguments":arguments}]});
        s.complete(&mut task, &mut reply)
    };
    let grants = ["transport.write"];
    for args in [json!({}), json!({"track":"keys"})] {
        assert_eq!(
            run(
                &["actions.invoke", "midi.write", "project.write"],
                false,
                args.clone()
            )
            .unwrap_err()
            .0,
            "denied"
        );
        assert_eq!(run(&grants, true, args.clone()).unwrap_err().0, "invalid");
        run(&grants, false, args).unwrap();
    }
    assert!(run(&grants, false, json!({"track":"missing"})).is_err());
    assert_eq!(s.automation.cursor, since + 2);
    let event = &s.automation.events.back().unwrap().value;
    assert_eq!(event["topic"], "transport");
    assert_eq!(event["origin"], "user.silence");
    assert_eq!(event["operation"], "execute_action");
    assert!(s.audio.is_none() && s.undo.is_empty());
}

#[test]
fn png_import_checks_both_grants_before_reading_the_file() {
    use scripts::events::{ReadQuery, Request};
    let (dir, mut s) = session();
    let revision = s.doc.revision;
    let mut read = |permissions: &[&str]| {
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        let params = json!({"input":{"format":"png","path":"line.png"},"options":{"fold":"upper"}});
        serve(
            &mut s,
            &json!({"permissions":permissions}),
            &json!(revision),
            Request {
                query: ReadQuery::Import(serde_json::from_value(params).unwrap()),
                reply,
            },
        );
        rx.try_recv().unwrap()
    };
    assert_eq!(read(&["project.read"])["error"]["message"], denied().1);
    let file = std::fs::File::create(dir.path().join("line.png")).unwrap();
    png::Encoder::new(file, 2, 1)
        .write_header()
        .unwrap()
        .write_image_data(&[0, 0])
        .unwrap();
    assert_eq!(read(&["project.read"])["error"]["message"], denied().1);
    assert_eq!(read(&["files.read"])["error"]["message"], denied().1);
    let result = read(&["project.read", "files.read"]);
    assert_eq!(result["result"]["revision"], s.doc.revision, "{result}");
    assert_eq!(result["result"]["paths"][0]["source"]["length"], 1.);
    assert!(s.undo.is_empty());
}

#[test]
fn a_local_action_origin_cannot_request_an_export_prompt() {
    let (_dir, mut s) = session();
    for origin in ["gui", "cli"] {
        let cmd = serde_json::from_value(json!({"op":"queue_exports","revision":s.doc.revision,
            "request_plugin_hosts":true,"outputs":[{"path":"denied.wav"}]}))
        .unwrap();
        let action = s
            .automation
            .action_cause(origin, &json!({"id":"script"}))
            .unwrap();
        assert_eq!(s.command_events(cmd, &action).unwrap_err().0, "denied");
    }
    assert!(s.state.exports.is_empty());
}

fn queued_job(revision: u64) -> ExportJob {
    ExportJob {
        id: 1,
        attempt: 1,
        state: ExportState::Queued,
        priority: 0,
        project: "private project".into(),
        revision,
        source: None,
        realtime: false,
        realtime_input: None,
        through_master: true,
        master_gain: 0.,
        start: 0.,
        end: 1.,
        sample_rate: 48000,
        format: crate::model::ExportFormat::Wav,
        bit_depth: 16,
        first_frame: 0,
        tail_frames: 0,
        loudness: None,
        frames: 1,
        written: 0,
        path: "private path".into(),
        error: None,
        consolidation: None,
    }
}

#[test]
fn realtime_export_job_and_event_metadata_preserve_track_only() {
    let mut job = queued_job(3);
    let data = json!({"id":job.id});
    assert_eq!(export_metadata(data.clone(), false, None, None), data);
    job.realtime = true;
    job.realtime_input = Some("line".into());
    let roundtrip: ExportJob = serde_json::from_value(json!(&job)).unwrap();
    assert!(roundtrip.realtime);
    assert_eq!(
        export_metadata(
            data,
            roundtrip.realtime,
            roundtrip.realtime_input.as_deref(),
            roundtrip.loudness,
        ),
        json!({"id":1, "realtime":true, "realtime_input":"line"})
    );
}

#[test]
fn export_metadata_keeps_loudness_and_realtime_input_without_private_paths() {
    let settings = json!({"target_lufs":-18.0,"true_peak_dbtp":-1.5});
    let mut job = queued_job(3);
    job.loudness = Some(serde_json::from_value(settings.clone()).unwrap());
    assert_eq!(
        export_metadata(json!({}), false, None, job.loudness),
        json!({"loudness":settings})
    );
    job.realtime = true;
    job.realtime_input = Some("line".into());
    let restored: ExportJob = serde_json::from_value(json!(&job)).unwrap();
    assert_eq!(
        export_metadata(
            json!({"attempt":restored.attempt}),
            restored.realtime,
            restored.realtime_input.as_deref(),
            restored.loudness,
        ),
        json!({"attempt":1, "realtime":true, "realtime_input":"line", "loudness":settings})
    );
}

#[test]
fn completion_uses_export_snapshot_and_emits_once() {
    // Supply terminal status directly. No renderer or audio device is started.
    let (_directory, mut s) = session();
    for state in [
        ExportState::Completed,
        ExportState::Failed,
        ExportState::Cancelled,
    ] {
        let cause = s.automation.cause("cli", "export_wav");
        let revision = s.doc.revision;
        s.automation.submitting = Some(cause.clone());
        let mut job = queued_job(revision);
        s.automation.export_event(&job);
        s.automation.submitting = None;
        s.doc.revision += 1;
        job.state = state;
        job.error = Some("private detail".into());
        s.automation.export_event(&job);
        s.automation.export_event(&job);
        let page = s
            .automation
            .changes(Some(cause.id), None, None, None, false)
            .unwrap();
        let events = page["events"].as_array().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["change_id"], cause.id);
        assert_eq!(events[0]["origin"], "cli");
        assert_eq!(
            events[0]["data"],
            json!({"revision":revision,"format":"wav","bit_depth":16,"state":state,"id":1,"attempt":1})
        );
    }
}

#[test]
fn project_diff_skips_lines_and_bounds_large_edits() {
    let (_directory, mut s) = session();
    s.external_change(Ok(format!("\n{}", s.doc.source)));
    assert_eq!(s.automation.events.len(), 1);
    s.external_change(Err("private path".into()));
    let last = &s.automation.events.back().unwrap().value;
    assert_eq!(last["data"]["state"], "unreadable");
    assert!(!last.to_string().contains("private"));
    let mut p = s.project().unwrap().clone();
    let mut changed = 0;
    for note in p
        .tracks
        .iter_mut()
        .flat_map(|t| &mut t.clips)
        .flat_map(|c| &mut c.notes)
    {
        note.velocity = if note.velocity == 1 { 2 } else { 1 };
        changed += 1;
    }
    assert!(changed > 16);
    s.automation.compare_project(s.doc.project.as_ref(), &p);
    assert_eq!(s.automation.delta.len(), 1);
    let (topic, data) = &s.automation.delta[0];
    assert_eq!(*topic, "note");
    assert_eq!(data["count"], changed);
    assert_eq!(data["ids"].as_array().unwrap().len(), 16);
    assert_eq!(data["more"], true);
}

#[test]
fn exclusions_cannot_reveal_private_action_ids() {
    let mut rt = Runtime::default();
    let cause = rt
        .action_cause("cli", &json!({"id":"user.local","expose_to_mcp":false}))
        .unwrap();
    rt.record(&cause, "project", json!({"revision":7}));
    rt.action_event(&cause, "completed", 7, Some(5));
    let projected = |exclude| {
        let filter = Filter {
            mcp: true,
            exclude,
            ..Default::default()
        };
        page(&rt.events, rt.cursor, 0, 32, false, filter).unwrap().0
    };
    let events = projected(None);
    assert_eq!(events["events"].as_array().unwrap().len(), 1);
    assert_eq!(events["events"][0]["origin"], "private");
    assert_eq!(events, projected(Some("user.local")));
    assert_eq!(projected(Some("private"))["events"], json!([]));
}

#[test]
fn filters_and_limits_preserve_progress() {
    let mut rt = Runtime::default();
    let sub = rt
        .subscribe(
            Some(vec!["track".into(), "note".into()]),
            Some("cli".into()),
            None,
            false,
        )
        .unwrap();
    let id = sub["subscription"].as_u64();
    for (topic, origin) in [
        ("track", "cli"),
        ("note", "gui"),
        ("project", "gui"),
        ("track", "gui"),
        ("focus", "gui"),
    ] {
        rt.emit(topic, origin, json!({}));
    }
    for (since, topics, limit) in [
        (Some(0), None, None),
        (None, Some(vec!["unknown".into()]), None),
        (None, None, Some(501)),
    ] {
        assert!(rt.changes(since, topics, id, limit, false).is_err());
    }
    let page = rt
        .changes(None, Some(vec!["track".into()]), id, Some(1), false)
        .unwrap();
    assert_eq!(page["cursor"], 4);
    assert_eq!(page["events"][0]["origin"], "gui");
    let tail = rt.changes(None, None, id, None, false).unwrap();
    assert_eq!(tail["cursor"], 5);
    assert_eq!(tail["events"], json!([]));
    assert!(rt.changes(Some(6), None, None, None, false).is_err());
    assert!(rt.changes(None, None, id, None, true).is_err());
    rt.unsubscribe(id.unwrap(), false).unwrap();
    assert!(rt.changes(None, None, id, None, false).is_err());
}

#[test]
fn invalid_view_batch_is_atomic_and_window_focus_isolated() {
    let mut rt = Runtime::default();
    let view = json!({"window":"main","windowFocus":true,"panel":"piano"});
    assert!(
        rt.sync(json!({"windows":[view,7]}), None, None, 1, None)
            .is_err()
    );
    assert_eq!(rt.cursor, 0);
    rt.sync(view.clone(), None, None, 1, None).unwrap();
    rt.sync(
        json!({"window":"other","windowFocus":false}),
        None,
        None,
        1,
        None,
    )
    .unwrap();
    assert_eq!(rt.view(None).unwrap()["window"], "main");
    rt.sync(view, None, None, 1, None).unwrap();
    assert_eq!(rt.cursor, 3);
    rt.sync(
        json!({"windows":[{"window":"other","windowFocus":false}]}),
        None,
        None,
        1,
        None,
    )
    .unwrap();
    assert!(rt.view(None).is_none());
    assert_eq!(rt.events.back().unwrap().value["data"]["focused"], false);
}

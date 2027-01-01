//! Silent control tests. The fake exposes counters and an empty file only.
use super::*;
use crate::model::devices::StreamInfo;
use std::{cell::RefCell, fs, path::PathBuf, rc::Rc};
use tempfile::TempDir;

const SOURCE: &str = r#"velto 1
title "Take"
tempo 120
meter 4/4
bars 4
meter_point change 2 6/8
tempo_point ramp 2:1 60 linear

track keys "Keys"
  clip first 1:1 original // keep
end
pattern original 1
end
finish
"#;

#[derive(Default)]
struct Counts {
    pending: usize,
    timing: CaptureTiming,
    skipped: usize,
    kept: usize,
    drops: u64,
    overflow_after_snapshot: Option<usize>,
    fail_write: bool,
    fail_close: bool,
    race: Option<PathBuf>,
}

type Shared = Rc<RefCell<Counts>>;

struct Fake(Shared, NamedTempFile);

impl Writer for Fake {
    fn timing(&mut self) -> CaptureTiming {
        self.0.borrow().timing
    }
    fn pending(&self) -> usize {
        let mut counts = self.0.borrow_mut();
        let snapshot = counts.pending;
        if let Some(extra) = counts.overflow_after_snapshot.take() {
            counts.pending += extra;
            counts.drops += 1;
        }
        snapshot
    }
    fn dropped(&self) -> u64 {
        self.0.borrow().drops
    }
    fn consume(&mut self, skip: usize, keep: usize) -> io::Result<()> {
        let mut m = self.0.borrow_mut();
        if m.fail_write {
            return Err(io::Error::other("Full disk"));
        }
        m.pending -= skip + keep;
        m.skipped += skip;
        m.kept += keep;
        Ok(())
    }
    fn discard(self: Box<Self>) -> io::Result<()> {
        cleanup::remove(self.1)
    }
    fn finish(self: Box<Self>, frames: u64) -> io::Result<Finished> {
        let m = self.0.borrow();
        assert_eq!(m.kept as u64, frames);
        if m.fail_close {
            return Err(io::Error::other("Cannot finalize"));
        }
        if let Some(path) = &m.race {
            fs::write(path, "external")?;
        }
        Ok(Finished {
            temp: self.1,
            hash: format!("{:x}", Sha256::digest([])),
        })
    }
}

fn fixture() -> (TempDir, Session, Shared) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take.velto");
    fs::write(&path, SOURCE).unwrap();
    let mut s = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(s.doc.error, None);
    s.allow_audio_input(true);
    s.allow_audio_recording(true);
    s.input_owner = Some(17);
    s.connection = Some(17);
    let d = &mut s.state.devices;
    d.settings.input = Some("selected".into());
    d.armed_track = Some("keys".into());
    d.input = Some(StreamInfo {
        id: "selected".into(),
        name: "Metadata".into(),
        sample_rate: 1000,
        sample_format: String::new(),
        channels: 1,
        route: vec![1],
        requested_frames: None,
        callback_frames: None,
        buffer_frames: None,
        timestamp_latency_ns: None,
        xruns: 7,
    });
    (dir, s, Shared::default())
}

fn start(s: &Session) -> Value {
    json!({"action":"start","track":"keys","input":"selected","beat":3.,
        "project_id":s.project().unwrap().id,"revision":s.doc.revision})
}

fn command(s: &mut Session, counts: &Shared, request: Value) -> Outcome<Value> {
    s.take_command(serde_json::from_value(request).unwrap(), |s, rate, _| {
        assert_eq!(rate, 1000);
        Ok((
            Box::new(Fake(
                counts.clone(),
                NamedTempFile::new_in(s.path.parent().unwrap())?,
            )),
            s.state.devices.input.as_ref().unwrap().xruns,
        ))
    })
}

fn begin(s: &mut Session, counts: &Shared) -> Value {
    let request = start(s);
    let take = command(s, counts, request).unwrap();
    json!({"action":"stop","revision":s.doc.revision,"take_id":take["take_id"]})
}

fn unchanged(s: &Session) {
    assert!(s.undo.is_empty() && s.take.is_none() && s.state.devices.recording.is_none());
    assert_eq!(s.read().unwrap(), SOURCE);
}

#[test]
fn capture_delta_rounds_the_elapsed_span_once_at_fractional_periods() {
    let (_dir, mut s, c) = fixture();
    begin(&mut s, &c);
    let take = s.take.as_mut().unwrap();
    take.status.sample_rate = 44100;
    // 1 hour and 1 frame. Summing individually rounded frame periods
    // would introduce tens of milliseconds of artificial drift.
    c.borrow_mut().timing.span = Some((158_760_001, 3_600_000_022_680));
    assert_eq!(take.timing()["capture_delta_ns"], 4);
    c.borrow_mut().timing.span = Some((1, u64::MAX));
    assert_eq!(take.timing()["capture_delta_ns"], Value::Null);
}

#[test]
fn input_clock_keeps_fractional_anchors_and_reports_only_observed_timing() {
    let (_dir, mut s, c) = fixture();
    let mut request = start(&s);
    let beat = 0.0001;
    let punch = 1.0001;
    request["beat"] = json!(beat);
    request["count_in_beats"] = json!(1);
    request["punch"] = json!({"start":punch,"end":4.});
    let input = s.state.devices.input.as_mut().unwrap();
    input.buffer_frames = Some(512);
    input.requested_frames = Some(256);
    input.callback_frames = Some(127);
    input.timestamp_latency_ns = Some(123);
    s.state.devices.output = s.state.devices.input.clone();
    let take = command(&mut s, &c, request).unwrap();
    let status = |s: &mut Session| command(s, &c, json!({"action":"status"})).unwrap();
    s.poll_take();
    assert_eq!(status(&mut s)["take"]["beat"], beat);
    assert_eq!(
        status(&mut s)["timing"]["input_timestamp_latency_ns"],
        Value::Null
    );
    let lead = s.take.as_ref().unwrap().count_in.duration() as usize;
    c.borrow_mut().pending = lead;
    s.poll_take();
    assert_eq!(status(&mut s)["take"]["beat"], beat);
    let skip = s.project().unwrap().frame_at(punch, 1000.) as usize;
    c.borrow_mut().pending = skip;
    s.poll_take();
    assert_eq!(status(&mut s)["take"]["beat"], punch);
    c.borrow_mut().timing = CaptureTiming {
        span: Some((501, 500_999_990)),
        latency_ns: Some(2_000_000),
        end_xruns: None,
    };
    s.state.beat = 12.;
    c.borrow_mut().pending = 37;
    s.poll_take();
    let report = status(&mut s);
    assert_eq!(report["take"]["frames"], 37);
    assert_eq!(report["timing"]["clock"], "input_frames");
    assert_eq!(report["timing"]["input_timestamp_latency_ns"], 2_000_000);
    assert_eq!(report["timing"]["capture_span_frames"], 501);
    assert_eq!(report["timing"]["capture_delta_ns"], -10);
    assert_eq!(report["timing"]["calibrated_round_trip_ns"], Value::Null);
    assert_eq!(report["timing"]["applied_offset_frames"], 0);
    let stop = json!({"action":"stop","revision":s.doc.revision,"take_id":take["take_id"]});
    let saved = command(&mut s, &c, stop).unwrap();
    assert_eq!(saved["timing"], report["timing"]);
    assert_eq!(saved["frames"], 37);
    assert_eq!(c.borrow().skipped, lead + skip);
    let clips = &s.project().unwrap().tracks[0].clips;
    let saved_start = clips.iter().find(|c| c.media.is_some()).unwrap().start;
    assert!((saved_start - punch).abs() < 1e-10);
}

#[test]
fn retained_recording_survives_packing_and_reuse_but_blocks_snapshot_publication() {
    let (dir, mut s, counts) = fixture();
    let stop = begin(&mut s, &counts);
    counts.borrow_mut().pending = 333;
    s.poll_take();
    let result = command(&mut s, &counts, stop).unwrap();
    let id = result["resource_id"].as_str().unwrap();
    let version = &result["resource_version"];
    assert_eq!(
        id,
        format!("media:{}", result["media_id"].as_str().unwrap())
    );
    assert_eq!(result["sample_rate"], 1000);
    let file = dir.path().join(result["path"].as_str().unwrap());
    let row = |s: &Session| {
        s.list_resources(Some(json!({"id":id})), None, None)
            .unwrap()["resources"][0]
            .clone()
    };
    let write = |s: &mut Session, mut request: Value| {
        request["revision"] = json!(s.doc.revision);
        let reply = s.execute(serde_json::from_value(request).unwrap()).unwrap();
        assert!(s.audio.is_none() && s.capture.is_none());
        reply
    };
    let initial = row(&s);
    assert_eq!(initial["version"], *version);
    assert_eq!(initial["recording_version"], *version);
    assert_eq!(initial["recording"], true);
    assert_eq!(initial["users"], 1);
    assert_eq!(initial["size_bytes"], 0);
    assert_eq!(initial["media_versions"][0]["frames"], 333);
    assert_eq!(initial["media_versions"][0]["sample_rate"], 1000);
    assert_eq!(
        initial["references"][0]["source_frames"],
        json!({"start":0,"end":333})
    );
    assert!(!initial.to_string().contains(".wav"));
    write(&mut s, json!({"op":"undo"}));
    assert_eq!(row(&s)["users"], 0);
    write(
        &mut s,
        json!({"op":"protect_resource","id":id,"protected":true}),
    );
    assert_eq!(s.redo.len(), 1);
    let preview = write(
        &mut s,
        json!({"op":"preview_purge_unused_data","include_history":true}),
    );
    let entry = preview["resources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    assert_eq!(entry["history"], json!(["redo:1"]));
    assert_eq!(entry["candidate"], false);
    write(&mut s, json!({"op":"redo"}));
    assert_eq!(row(&s)["references"], initial["references"]);
    fs::write(dir.path().join("another.wav"), b"replacement").unwrap();
    write(
        &mut s,
        json!({"op":"edit_media","action":"relink","id":result["media_id"],
        "path":"another.wav","frames":1000,"sample_rate":2000}),
    );
    let changed = row(&s);
    assert_ne!(changed["version"], *version);
    assert_eq!(changed["recording"], false);
    assert_eq!(changed["recording_version"], *version);
    assert_eq!(changed["media_versions"][1]["sample_rate"], 2000);
    write(
        &mut s,
        json!({"op":"transaction","edits":[
            {"op":"edit_clip","action":"delete","track":"keys","clip":initial["references"][0]["instance"]},
            {"op":"edit_media","action":"delete","id":result["media_id"]}
        ]}),
    );
    write(&mut s, json!({"op":"persist_project_id"}));
    let retained = row(&s);
    assert_eq!(retained["in_source"], false);
    assert_eq!(retained["protected"], true);
    assert_eq!(retained["versions"].as_array().unwrap().len(), 2);
    fs::create_dir(dir.path().join("other")).unwrap();
    let revision = s.doc.revision;
    let reject_snapshot = |s: &mut Session, mut request: Value| {
        request["revision"] = json!(revision);
        let (code, message) = s
            .execute(serde_json::from_value(request).unwrap())
            .unwrap_err();
        assert_eq!(code, "invalid", "{message}");
        assert!(message.contains("pack_project"), "{message}");
        assert_eq!(s.doc.revision, revision);
        assert_eq!(row(s), retained);
    };
    reject_snapshot(&mut s, json!({"op":"save_template","id":"Takes"}));
    let now = Instant::now();
    let backup = loop {
        s.poll_backups(now);
        assert!(s.backups.error.is_none(), "{:?}", s.backups.error);
        if let Some(entry) = s.list_backups().unwrap()["backups"]
            .as_array()
            .unwrap()
            .first()
            && s.visit_recovery_sources(|_, _| Ok(())).is_ok()
        {
            break entry["id"].clone();
        }
        assert!(now.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(5));
    };
    reject_snapshot(
        &mut s,
        json!({"op":"recover_backup","id":backup,"path":"other/recovered.veltopack"}),
    );
    assert!(!dir.path().join("other/recovered.veltopack").exists());
    // These two external fixture files are opaque, including the fake writer's empty take.
    s.allow_media_dirs(vec![dir.path().to_owned()]).unwrap();
    let (root, mut copy) = s.packed_test_copy("other/saved.veltopack");
    assert_eq!(row(&s), retained);
    let copied = row(&copy);
    assert_eq!(copied["protected"], true);
    assert_eq!(copied["in_source"], false);
    assert_eq!(copied["recording"], false);
    assert_eq!(copied["versions"].as_array().unwrap().len(), 2);
    let copied_version = &copied["recording_version"];
    assert_eq!(*copied_version, copied["versions"][0]);
    assert_eq!(copied["media_versions"][1]["sample_rate"], 2000);
    write(
        &mut copy,
        json!({"op":"reuse_resource","id":id,"version":copied_version,"track":"keys"}),
    );
    let source = &copy.project().unwrap().media[0];
    assert_eq!(source.frames, Some(333));
    assert_eq!(source.sample_rate, Some(1000));
    assert!(source.path.starts_with("Media/"));
    assert_eq!(fs::read(root.path().join(&source.path)).unwrap(), b"");
    assert_eq!(row(&copy)["recording"], true);
    assert_eq!(row(&copy)["version"], *copied_version);
    assert_eq!(copy.undo.len(), 1);
    write(&mut copy, json!({"op":"undo"}));
    assert_eq!(row(&copy)["users"], 0);
    let path = copy.path.clone();
    drop(copy);
    drop(s);
    // Purge only the unpacked fixture's unused pool entry after discarding its history.
    let mut copy = Session::open(path, root.path().join("private.json"));
    write(
        &mut copy,
        json!({"op":"protect_resource","id":id,"protected":false}),
    );
    let preview = write(&mut copy, json!({"op":"preview_purge_unused_data"}));
    assert_eq!(preview["candidates"], json!([id]));
    let done = write(
        &mut copy,
        json!({"op":"purge_unused_data","preview_id":preview["preview_id"]}),
    );
    assert_eq!(done["purged"], json!([id]));
    assert_eq!(fs::read(&file).unwrap(), b"");
    let original = Session::open(
        dir.path().join("take.velto"),
        dir.path().join("settings.json"),
    );
    assert_eq!(row(&original), retained);
}

#[test]
fn owner_and_startup_grants_precede_any_file_creation() {
    let (_dir, mut s, c) = fixture();
    let request = start(&s);
    s.allow_audio_recording(false);
    assert_eq!(
        command(&mut s, &c, request.clone()).unwrap_err().0,
        "denied"
    );
    s.allow_audio_recording(true);
    s.connection = Some(99);
    assert_eq!(
        command(&mut s, &c, request.clone()).unwrap_err().0,
        "denied"
    );
    s.connection = Some(17);
    for (key, value, code) in [
        ("revision", json!(1), "conflict"),
        ("project_id", json!("other"), "conflict"),
        ("input", json!("wrong"), "invalid"),
        ("track", json!("other"), "invalid"),
        ("beat", json!(-1), "invalid"),
        ("punch", json!({"start":2,"end":4}), "invalid"),
        ("punch", json!({"start":3,"end":3.00001}), "invalid"),
        ("punch", json!({"start":3,"end":40}), "invalid"),
    ] {
        let mut bad = request.clone();
        bad[key] = value;
        assert_eq!(command(&mut s, &c, bad).unwrap_err().0, code);
    }
    s.state.devices.input = None;
    assert_eq!(command(&mut s, &c, request.clone()).unwrap_err().0, "audio");
    unchanged(&s);
}

#[test]
fn punch_counts_absolute_boundaries_through_ramp_and_meter_then_undo_retains_file() {
    let (_dir, mut s, c) = fixture();
    let mut request = start(&s);
    request["punch"] = json!({"start":3.75,"end":5.25});
    let p = s.project().unwrap();
    let frame = |b| p.frame_at(b, 1000.) as usize;
    let skip = frame(3.75) - frame(3.);
    let kept = frame(5.25) - frame(3.75);
    let take = command(&mut s, &c, request.clone()).unwrap();
    assert_eq!(take["waiting"], true);
    assert_eq!(command(&mut s, &c, request).unwrap_err().0, "busy");
    c.borrow_mut().pending = skip - 1;
    s.poll_take();
    assert_eq!(c.borrow().kept, 0);
    c.borrow_mut().pending = 18;
    s.poll_take();
    assert_eq!(c.borrow().kept, 17);
    c.borrow_mut().pending = kept;
    s.poll_take();
    let status = command(&mut s, &c, json!({"action":"status"})).unwrap();
    assert_eq!(status["take"]["ready"], true);
    assert_eq!(status["take"]["beat"], 5.25);
    assert_eq!(
        (c.borrow().skipped, c.borrow().kept, c.borrow().pending),
        (skip, kept, 17)
    );
    assert_eq!(s.read().unwrap(), SOURCE);
    let revision = s.doc.revision;
    let stop = json!({"action":"stop","revision":revision,"take_id":take["take_id"]});
    let result = command(&mut s, &c, stop.clone()).unwrap();
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(result["count"], 2);
    let file = s.path.with_file_name(result["path"].as_str().unwrap());
    assert_eq!(file.metadata().unwrap().len(), 0);
    let p = s.project().unwrap();
    assert_eq!(p.media.len(), 1);
    assert_eq!(p.media[0].duration_seconds, Some(kept as f64 / 1000.));
    let clip = p.tracks[0]
        .clips
        .iter()
        .find(|c| c.media.is_some())
        .unwrap();
    assert_eq!(clip.start, 3.75);
    assert!(clip.start + clip.length <= 5.25000001);
    assert_eq!(clip.media.as_ref().unwrap().source, p.media[0].id);
    let uid = clip.uid.clone();
    assert!(command(&mut s, &c, stop).is_err());
    s.execute(super::super::Command::Undo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    assert_eq!(s.read().unwrap(), SOURCE);
    assert!(file.exists());
    s.execute(super::super::Command::Redo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    assert!(
        s.project().unwrap().tracks[0]
            .clips
            .iter()
            .any(|c| c.uid == uid)
    );
    let c = Shared::default();
    let stop = begin(&mut s, &c);
    c.borrow_mut().pending = 20;
    s.poll_take();
    let second = command(&mut s, &c, stop).unwrap();
    assert_ne!(second["path"], result["path"]);
    assert!(file.exists());
}

#[test]
fn peer_stale_and_duplicate_commands_cannot_control_a_take() {
    let (_dir, mut s, c) = fixture();
    let stop = begin(&mut s, &c);
    let cancel = json!({"action":"cancel","take_id":stop["take_id"]});
    s.connection = Some(22);
    for req in [stop.clone(), cancel.clone()] {
        assert_eq!(command(&mut s, &c, req).unwrap_err().0, "denied");
    }
    s.disconnect(22);
    s.connection = Some(17);
    let mut bad = stop.clone();
    bad["revision"] = json!(1);
    assert_eq!(command(&mut s, &c, bad).unwrap_err().0, "conflict");
    command(&mut s, &c, cancel.clone()).unwrap();
    unchanged(&s);
    let next = begin(&mut s, &c);
    assert_ne!(next["take_id"], stop["take_id"]);
    assert!(command(&mut s, &c, cancel).is_err());
    assert!(s.take.is_some());
    s.disconnect(17);
    unchanged(&s);
    assert!(s.input_owner.is_none());
}

#[test]
fn public_status_and_cancel_use_socket_identity_even_with_a_spoofed_label() {
    let (_dir, mut s, c) = fixture();
    let stop = begin(&mut s, &c);
    let mut dispatch = |connection, request| -> Value {
        let cmd = serde_json::from_value(request).unwrap();
        serde_json::from_str(&s.dispatch_from(connection, cmd, "gui")).unwrap()
    };
    let owner = dispatch(17, json!({"op":"status"}));
    let peer = dispatch(22, json!({"op":"status"}));
    assert_eq!(owner["result"]["status"]["devices"]["owns_input"], true);
    assert_eq!(peer["result"]["status"]["devices"]["owns_input"], false);
    let status = dispatch(22, json!({"op":"audio_recording","action":"status"}));
    assert_eq!(status["result"]["take"]["take_id"], stop["take_id"]);
    let cancel = json!({"op":"execute_action","id":"velto.audio_recording","origin":"gui",
        "arguments":{"action":"cancel","take_id":stop["take_id"]}});
    assert_eq!(dispatch(22, cancel.clone())["code"], "denied");
    let cancelled = dispatch(17, cancel);
    assert_eq!(cancelled["result"]["cancelled"], true, "{cancelled}");
    unchanged(&s);
}

#[test]
fn project_edits_invalidate_the_original_take_without_an_extra_undo_step() {
    let (_dir, mut s, c) = fixture();
    let stop = begin(&mut s, &c);
    c.borrow_mut().pending = 37;
    s.poll_take();
    let revision = s.doc.revision;
    s.transaction(revision, vec![json!({"op":"set_tempo","tempo":110})], false)
        .unwrap();
    assert_eq!(command(&mut s, &c, stop).unwrap_err().0, "conflict");
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), 1);
    assert!(s.take.is_none() && s.state.devices.recording.is_none());
    assert!(s.project().unwrap().media.is_empty());
    assert_eq!(s.project().unwrap().tempo, 110.);
}

#[test]
fn punch_out_excludes_only_overruns_after_the_last_accepted_block() {
    for (cutoff, complete) in [(Some(7), true), (Some(8), false), (None, false)] {
        let (_dir, mut s, c) = fixture();
        let mut request = start(&s);
        request["beat"] = json!(0.);
        request["punch"] = json!({"start":0.,"end":1.});
        command(&mut s, &c, request).unwrap();
        let limit = s.take.as_ref().unwrap().limit as usize;
        c.borrow_mut().pending = 17;
        s.poll_take();
        c.borrow_mut().pending = limit - 17;
        c.borrow_mut().timing.end_xruns = cutoff;
        s.state.devices.input.as_mut().unwrap().xruns = 9;
        s.poll_take();
        if complete {
            assert_eq!(c.borrow().kept, limit);
            assert!(s.state.devices.recording.as_ref().unwrap().ready);
            assert!(s.state.devices.recording_error.is_none());
        } else {
            unchanged(&s);
            assert_eq!(c.borrow().kept, 17);
            let reason = s.state.devices.recording_error.as_deref().unwrap();
            assert!(reason.contains("driver overruns") && reason.contains("Recover 17 frames"));
        }
    }
}

#[test]
fn interruption_keeps_only_the_known_contiguous_prefix() {
    for (cause, expected) in [("xrun", 17), ("write", 17), ("queue", 26), ("device", 26)] {
        let (_dir, mut s, c) = fixture();
        begin(&mut s, &c);
        c.borrow_mut().pending = 17;
        s.poll_take();
        c.borrow_mut().pending = 9;
        match cause {
            "xrun" => s.state.devices.input.as_mut().unwrap().xruns += 1,
            "write" => c.borrow_mut().fail_write = true,
            "queue" => c.borrow_mut().drops = 2,
            _ => {}
        }
        s.interrupt_take("Input disconnected.");
        unchanged(&s);
        assert_eq!(c.borrow().kept, expected, "{cause}");
        let message = s.state.devices.recording_error.as_deref().unwrap();
        assert!(
            message.contains(&format!("Recover {expected} frames")),
            "{message}"
        );
    }
}

#[test]
fn overflow_after_snapshot_preserves_the_entire_pre_gap_prefix() {
    for initial in [0, 17] {
        let (_dir, mut s, c) = fixture();
        begin(&mut s, &c);
        c.borrow_mut().pending = initial;
        c.borrow_mut().overflow_after_snapshot = Some(9);
        s.poll_take();
        unchanged(&s);
        assert_eq!(c.borrow().kept, initial + 9);
        assert_eq!(c.borrow().pending, 0);
        let error = s.state.devices.recording_error.as_deref().unwrap();
        assert!(
            error.contains(&format!("Recover {} frames", initial + 9)),
            "{error}"
        );
    }
}

#[test]
fn overflow_tail_is_rejected_when_the_driver_overruns_between_snapshots() {
    let (_dir, mut s, c) = fixture();
    begin(&mut s, &c);
    c.borrow_mut().pending = 17;
    c.borrow_mut().overflow_after_snapshot = Some(9);
    let mut take = s.take.take().unwrap();
    let counter = std::cell::Cell::new(take.xruns);
    let error = take
        .advance(s.project().unwrap(), || {
            let n = counter.get();
            counter.set(n + 1);
            n
        })
        .unwrap_err();
    assert!(error.contains("driver overruns"), "{error}");
    assert_eq!(c.borrow().kept, 17);
    assert_eq!(c.borrow().pending, 9);
}

#[test]
fn interruptions_and_failed_writes_leave_no_published_file() {
    for mode in [
        "drops",
        "overrun",
        "stall",
        "write",
        "close",
        "empty",
        "revoke",
        "disarm",
        "collision",
    ] {
        let (_dir, mut s, c) = fixture();
        let stop = begin(&mut s, &c);
        let file = s
            .path
            .with_file_name(format!("{}.wav", stop["take_id"].as_str().unwrap()));
        c.borrow_mut().pending = 27;
        match mode {
            "drops" => c.borrow_mut().drops = 3,
            "overrun" => s.state.devices.input.as_mut().unwrap().xruns += 1,
            "stall" => {
                c.borrow_mut().pending = 0;
                s.take.as_mut().unwrap().progress -= Duration::from_secs(10);
            }
            "write" => c.borrow_mut().fail_write = true,
            "close" => c.borrow_mut().fail_close = true,
            "empty" => c.borrow_mut().pending = 0,
            "revoke" => s.allow_audio_recording(false),
            "disarm" => s.disarm(),
            "collision" => {
                std::fs::File::create_new(&file).unwrap();
            }
            _ => unreachable!(),
        }
        s.poll_take();
        assert!(command(&mut s, &c, stop).is_err(), "{mode}");
        unchanged(&s);
        assert!(s.state.devices.recording_error.is_some());
        assert_eq!(file.exists(), mode == "collision");
    }
}

#[test]
fn concurrent_writes_never_replace_external_text_and_late_conflict_can_be_recovered() {
    for late in [false, true] {
        let (_dir, mut s, c) = fixture();
        let stop = begin(&mut s, &c);
        c.borrow_mut().pending = 35;
        s.poll_take();
        if late {
            c.borrow_mut().race = Some(s.path.clone());
        } else {
            fs::write(&s.path, "external").unwrap();
        }
        let (code, message) = command(&mut s, &c, stop.clone()).unwrap_err();
        assert_eq!(code, "conflict");
        assert_eq!(s.read().unwrap(), "external");
        assert!(s.undo.is_empty() && s.take.is_none());
        let name = format!("{}.wav", stop["take_id"].as_str().unwrap());
        assert_eq!(s.path.with_file_name(&name).exists(), late);
        assert_eq!(message.contains(&name), late);
    }
}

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
    skipped: usize,
    kept: usize,
    drops: u64,
    fail_write: bool,
    fail_close: bool,
    race: Option<PathBuf>,
}

type Shared = Rc<RefCell<Counts>>;

struct Fake(Shared, NamedTempFile);

impl Writer for Fake {
    fn pending(&self) -> usize {
        self.0.borrow().pending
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
    fn finish(self: Box<Self>, frames: u64) -> io::Result<NamedTempFile> {
        let m = self.0.borrow();
        assert_eq!(m.kept as u64, frames);
        if m.fail_close {
            return Err(io::Error::other("Cannot finalize"));
        }
        if let Some(path) = &m.race {
            fs::write(path, "external")?;
        }
        Ok(self.1)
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
        Ok(Box::new(Fake(
            counts.clone(),
            NamedTempFile::new_in(s.path.parent().unwrap())?,
        )))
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
        revision: s.doc.revision,
    })
    .unwrap();
    assert_eq!(s.read().unwrap(), SOURCE);
    assert!(file.exists());
    s.execute(super::super::Command::Redo {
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

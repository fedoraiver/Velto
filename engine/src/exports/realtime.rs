//! Keep device and input authority on the session thread. A worker can ask
//! to lend one prepared graph and to verify its snapshot before publication.
use super::{ExportJob, Frozen, Outcome, Progress, Queue, Session, Snapshot, invalid, wav};
use crate::audio::realtime_export::{self, Binding, Pass};
use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(super) struct Reservation {
    binding: Binding,
    owner: Option<u64>,
    desktop: bool,
}

impl Queue {
    pub(in super::super) fn is_realtime(&self, id: u64) -> bool {
        self.realtime.contains_key(&id)
    }

    pub(in super::super) fn realtime_pending(&self) -> bool {
        self.realtime.values().any(Option::is_some)
    }
}

impl Session {
    pub(super) fn reserve_export(&self, rate: u32, input: Option<&str>) -> Outcome<Reservation> {
        let devices = &self.state.devices;
        let capture = if let Some(track) = input {
            if !self.recording_allowed()
                || (!devices.input_allowed && !self.trusted_device_request)
                || self.connection.is_none()
                || self.connection != self.input_owner
            {
                return Err((
                    "denied",
                    "Recording permission and ownership of the monitored input are required."
                        .into(),
                ));
            }
            if !devices.monitoring || devices.armed_track.as_deref() != Some(track) {
                return Err(invalid("Specify the currently monitored input track."));
            }
            let capture = self
                .capture
                .as_ref()
                .ok_or_else(|| invalid("The monitored input is unavailable."))?;
            Some((capture, track))
        } else {
            if devices.monitoring {
                return Err(invalid(
                    "Disable monitoring or explicitly include its track with realtime_input.",
                ));
            }
            None
        };
        let audio = self
            .audio
            .as_ref()
            .ok_or_else(|| invalid("Realtime export requires an already active output."))?;
        if self.recording_active() || audio.live.has_notes() {
            return Err((
                "busy",
                "Finish recording and release live notes first.".into(),
            ));
        }
        self.verify_source()?;
        Ok(Reservation {
            binding: audio.export_binding(rate, capture).map_err(invalid)?,
            owner: input.and(self.connection),
            desktop: self.trusted_device_request,
        })
    }

    fn validate_export(&self, job: &ExportJob, reservation: &Reservation) -> Result<(), String> {
        if self.doc.revision != job.revision
            || self.doc.error.is_some()
            || self.read_error.is_some()
            || !reservation.binding.valid()
            || self.recording_active()
            || self.audio.as_ref().is_none_or(|a| a.live.has_notes())
        {
            return Err("The realtime export session or playback plan changed.".into());
        }
        let devices = &self.state.devices;
        if devices.monitoring != job.realtime_input.is_some() {
            return Err("Input monitoring changed during realtime export.".into());
        }
        if let Some(track) = &job.realtime_input {
            let desktop = reservation.desktop && self.desktop_connection == reservation.owner;
            if reservation.owner.is_none()
                || self.input_owner != reservation.owner
                || (!desktop && !(devices.input_allowed && devices.recording_allowed))
                || devices.armed_track.as_ref() != Some(track)
                || self.capture.as_ref().is_none_or(|c| c.failed())
            {
                return Err("Realtime export lost its input or recording permission.".into());
            }
        }
        Ok(())
    }

    pub(super) fn poll_realtime_export(&mut self) {
        if let Some(audio) = &mut self.audio {
            audio.realtime_export.reclaim();
        }
        let Some(worker) = &self.export.active else {
            return;
        };
        let Some(control) = &worker.realtime else {
            return;
        };
        let Some(job) = self.state.exports.iter().find(|job| job.id == worker.id) else {
            return;
        };
        let check = self.validate_export(job, &control.reservation);
        if check.is_err()
            && control.reservation.binding.valid()
            && let Some(audio) = &self.audio
        {
            audio.realtime_export.invalidate();
        }
        let Ok(request) = control.requests.try_recv() else {
            return;
        };
        let cancelled = worker.progress.cancelled();
        let same_source = self
            .export
            .snapshots
            .get(&job.revision)
            .is_some_and(|text| {
                text.as_ref() == self.doc.source.as_str()
                    && self.output_base().to_string_lossy() == job.project.as_str()
            });
        let result = check.and_then(|()| {
            if cancelled {
                return Err("Export cancelled.".into());
            }
            if !same_source {
                return Err("The realtime export project changed.".into());
            }
            self.verify_source().map_err(|(_, message)| message)?;
            if let Some(pass) = request.pass {
                self.audio
                    .as_mut()
                    .ok_or("The realtime export device was released.")?
                    .realtime_export
                    .install(pass)?;
            }
            Ok(())
        });
        let _ = request.reply.send(result);
    }
}

struct Request {
    pass: Option<Box<Pass>>,
    reply: Sender<Result<(), String>>,
}

pub(super) struct Control {
    requests: Receiver<Request>,
    reservation: Reservation,
}

pub(super) struct Attempt {
    requests: Sender<Request>,
    binding: Binding,
}

pub(super) fn channel(
    reservation: Option<&Option<Reservation>>,
) -> (Option<Attempt>, Option<Control>) {
    let Some(Some(reservation)) = reservation else {
        return (None, None);
    };
    let (requests, receive) = mpsc::channel();
    (
        Some(Attempt {
            requests,
            binding: reservation.binding.clone(),
        }),
        Some(Control {
            requests: receive,
            reservation: reservation.clone(),
        }),
    )
}

impl Attempt {
    pub(super) fn write(
        self,
        source: &str,
        job: &ExportJob,
        progress: &Progress,
        media: &Snapshot,
        frozen: Option<&Frozen>,
    ) -> wav::Output {
        // At most one request is outstanding. Only the file worker waits.
        let check = |pass| {
            let (reply, response) = mpsc::channel();
            self.requests
                .send(Request { pass, reply })
                .map_err(|_| "The realtime export session ended.")?;
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                match response.recv_timeout(Duration::from_millis(20)) {
                    Ok(result) => return result,
                    Err(mpsc::RecvTimeoutError::Timeout)
                        if Instant::now() < deadline && !progress.cancelled() => {}
                    Err(_) => return Err("The realtime export session stopped responding.".into()),
                }
            }
        };
        // Reject stale queued attempts before any private plugin prompt.
        check(None)?;
        realtime_export::write(source, job, progress, media, frozen, self.binding, check)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::Command,
        audio::{Audio, capture::Capture},
        model::ExportState::{Cancelled, Completed, Failed, Running},
    };
    use serde_json::json;
    use std::{fs, thread};

    const SOURCE: &str = "velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\n\
        track line \"Line\"\ninsert delay 37\nend\ntrack other \"Other\"\nend\nfinish";

    fn fixture() -> (tempfile::TempDir, Session, impl FnMut(usize)) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("silent.velto");
        fs::write(&path, SOURCE).unwrap();
        let mut s = Session::open(path, dir.path().join("settings.json"));
        let (mut audio, callback) = Audio::realtime_test_output();
        s.state.beat = 0.25;
        s.state.playing = true;
        s.state.looping = true;
        audio.update(s.project().unwrap(), &s.state).unwrap();
        s.state.devices.output = audio.stream_info();
        s.audio = Some(audio);
        (dir, s, callback)
    }

    fn request(s: &Session) -> serde_json::Value {
        json!({
            "op":"queue_exports", "revision":s.doc.revision, "realtime":true,
            "start":1., "end":1.002, "tail_frames":11,
            "outputs":[{"path":"capture.wav"}]
        })
    }

    fn start(s: &mut Session) {
        let cmd = serde_json::from_value(request(s)).unwrap();
        s.run_command(cmd, "cli").unwrap();
        wait(s, |s| s.audio.as_ref().unwrap().realtime_test_pending());
    }

    fn wait(s: &mut Session, ready: impl Fn(&Session) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready(s) {
            assert!(Instant::now() < deadline, "{:?}", s.state.exports);
            s.poll_exports();
            thread::yield_now();
        }
    }

    #[test]
    fn realtime_export_only_device_callbacks_advance_and_original_plan_resumes() {
        let (dir, mut s, mut callback) = fixture();
        let revision = s.doc.revision;
        start(&mut s);
        assert!(s.export.realtime_pending());
        let job = &s.state.exports[0];
        assert_eq!(job.state, Running);
        assert_eq!((job.first_frame, job.frames, job.written), (24000, 59, 0));
        callback(64);
        s.refresh();
        assert_eq!(s.state.beat, 0.25);
        assert!(!dir.path().join("capture.wav").exists());
        callback(32);
        wait(&mut s, |s| s.state.exports[0].state.finished());
        let job = &s.state.exports[0];
        assert_eq!(job.state, Completed, "{job:?}");
        assert_eq!(job.written, job.frames);
        assert!(dir.path().join("capture.wav").is_file());
        assert!(!s.export.realtime_pending());
        assert!(s.state.playing && s.state.looping);
        assert_eq!(s.state.beat, 0.25);
        callback(64);
        s.refresh();
        assert!(s.state.beat > 0.25);
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty());
    }

    #[test]
    fn realtime_export_failure_or_cancellation_never_publishes() {
        for failure in ["cancel", "xrun", "replacement", "source", "disconnect"] {
            let (dir, mut s, mut callback) = fixture();
            start(&mut s);
            callback(64);
            let id = s.state.exports[0].id;
            match failure {
                "cancel" => {
                    s.cancel_export(id).unwrap();
                }
                "xrun" => s.audio.as_ref().unwrap().realtime_test_xrun(),
                "replacement" => s.update_audio(),
                "source" => fs::write(&s.path, format!("{SOURCE}\n")).unwrap(),
                _ => s.audio = None,
            }
            callback(32);
            wait(&mut s, |s| s.state.exports[0].state.finished());
            let job = &s.state.exports[0];
            let expected = if failure == "cancel" {
                Cancelled
            } else {
                Failed
            };
            assert_eq!(job.state, expected, "{failure}: {job:?}");
            assert!(!dir.path().join("capture.wav").exists());
            assert!(!s.export.realtime_pending());
            assert!(s.export.is_realtime(id));
            let retry = Command::RetryExport {
                job: id,
                path: None,
                priority: None,
            };
            assert_eq!(s.run_command(retry, "mcp").unwrap_err().0, "denied");
            assert_eq!(s.state.exports[0].attempt, 1);
        }
    }

    #[test]
    fn realtime_export_rejects_wrong_rate_implicit_input_and_nonlocal_submission() {
        let (_dir, mut s, _) = fixture();
        for origin in ["mcp", "script", "client"] {
            let cmd = serde_json::from_value(request(&s)).unwrap();
            assert_eq!(s.run_command(cmd, origin).unwrap_err().0, "denied");
        }
        let mut batch = request(&s);
        batch["sample_rate"] = json!(44100);
        assert!(
            s.run_command(serde_json::from_value(batch).unwrap(), "cli")
                .is_err()
        );
        let mut batch = request(&s);
        batch["realtime_input"] = json!("line");
        let cmd = serde_json::from_value(batch.clone()).unwrap();
        assert_eq!(s.run_command(cmd, "cli").unwrap_err().0, "denied");
        batch["realtime"] = json!(false);
        assert!(
            s.run_command(serde_json::from_value(batch).unwrap(), "cli")
                .is_err()
        );
        s.audio = None;
        let cmd = serde_json::from_value(request(&s)).unwrap();
        assert!(s.run_command(cmd, "cli").is_err());
        assert!(s.audio.is_none() && s.state.exports.is_empty());
        assert_eq!(s.export.next, 0);
    }

    #[test]
    fn realtime_export_requires_an_audible_monitored_arm_and_rechecks_ownership_on_retry() {
        let (dir, mut s, mut callback) = fixture();
        s.connection = Some(7);
        s.input_owner = Some(7);
        s.capture = Some(Capture::simulated(s.state.devices.output.clone().unwrap()));
        s.state.devices.armed_track = Some("line".into());
        s.state.devices.monitoring = true;
        s.state.devices.input_allowed = true;
        let mut batch = request(&s);
        batch["realtime_input"] = json!("line");
        let cmd = || serde_json::from_value(batch.clone()).unwrap();
        assert_eq!(s.run_command(cmd(), "cli").unwrap_err().0, "denied");
        s.state.devices.recording_allowed = true;
        let mut excluded = batch.clone();
        excluded["outputs"][0]["source"] = json!("other");
        let excluded = serde_json::from_value(excluded).unwrap();
        assert!(s.run_command(excluded, "cli").is_err());
        assert!(s.state.exports.is_empty());
        s.run_command(cmd(), "cli").unwrap();
        wait(&mut s, |s| {
            s.audio.as_ref().unwrap().realtime_test_pending()
        });
        let id = s.state.exports[0].id;
        s.input_owner = Some(8);
        s.poll_exports();
        callback(96);
        wait(&mut s, |s| s.state.exports[0].state.finished());
        assert_eq!(s.state.exports[0].state, Failed);
        assert_eq!(s.retry_export(id, None, None).unwrap_err().0, "denied");
        assert!(!dir.path().join("capture.wav").exists());
        assert_eq!(s.state.exports[0].attempt, 1);
    }
}

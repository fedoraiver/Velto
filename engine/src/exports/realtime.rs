//! Keep device and input authority on the session thread. A worker can ask
//! to lend one prepared graph. Only the session can publish a finished file.
use super::{Command, ExportJob, Frozen, Outcome, Progress, Queue, Session, Snapshot, invalid};
use crate::audio::realtime_export::{self, Binding, Pass, Publication};
use crate::model::devices::DeviceStatus;
use std::sync::Weak;
use std::{
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(super) struct Reservation {
    binding: Binding,
    owner: Owner,
}

#[derive(Clone)]
struct Owner {
    connection: u64,
    socket: Weak<()>,
    desktop: bool,
    epoch: Option<u64>,
    plugins: bool,
}

impl Owner {
    fn current(&self, desktop: Option<u64>, epoch: Option<u64>) -> bool {
        self.socket.strong_count() != 0
            && (!self.desktop || desktop == Some(self.connection))
            && self.epoch == epoch
    }

    fn input_allowed(&self, devices: &DeviceStatus, owner: Option<u64>) -> bool {
        owner == Some(self.connection)
            && (self.desktop || (devices.input_allowed && devices.recording_allowed))
    }

    fn claim(&self, progress: &Progress) -> Result<(), String> {
        progress.begin_publication()?;
        // This is the last socket observation before the no-clobber rename.
        // Never upgrade the weak reference, even briefly on another thread.
        if self.socket.strong_count() == 0 {
            return Err("The realtime export connection closed.".into());
        }
        Ok(())
    }
}

pub(super) fn check_route(ara: bool) -> Outcome<()> {
    if ara {
        return Err(invalid("Use offline export for routes that require ARA."));
    }
    Ok(())
}

impl Queue {
    pub(in super::super) fn realtime_request(&self, command: &Command) -> bool {
        match command {
            Command::QueueExports(batch) => batch.realtime,
            Command::RetryExport { job, .. } => self.is_realtime(*job),
            _ => false,
        }
    }

    pub(in super::super) fn check_realtime_origin(
        &self,
        command: &Command,
        source: &str,
        delegated: bool,
    ) -> Outcome<()> {
        if self.realtime_request(command) && (delegated || !matches!(source, "cli" | "gui")) {
            return Err((
                "denied",
                "Request realtime export directly from the local GUI or CLI.".into(),
            ));
        }
        Ok(())
    }

    pub(in super::super) fn is_realtime(&self, id: u64) -> bool {
        self.realtime.contains_key(&id)
    }

    pub(in super::super) fn realtime_pending(&self) -> bool {
        self.realtime.values().any(Option::is_some)
    }
}

impl Session {
    pub(super) fn reserve_export(
        &self,
        rate: u32,
        input: Option<&str>,
        plugins: bool,
    ) -> Outcome<Reservation> {
        let denied = || {
            (
                "denied",
                String::from("Realtime export requires a live authorized connection."),
            )
        };
        let connection = self.connection.ok_or_else(denied)?;
        let owner = Owner {
            connection,
            socket: self.export_socket.clone(),
            desktop: self.trusted_device_request,
            epoch: self.realtime_export_epoch(connection, input.is_some(), plugins)?,
            plugins,
        };
        if !owner.current(self.desktop_connection, owner.epoch) {
            return Err(denied());
        }
        let devices = &self.state.devices;
        let capture = if let Some(track) = input {
            if !self.recording_allowed() || !owner.input_allowed(devices, self.input_owner) {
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
            binding: audio
                .export_binding(rate, capture)
                .map_err(invalid)?
                .with_outputs(devices),
            owner,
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
        let owner = &reservation.owner;
        let epoch = self
            .realtime_export_epoch(
                owner.connection,
                job.realtime_input.is_some(),
                owner.plugins,
            )
            .map_err(|(_, error)| error)?;
        if !owner.current(self.desktop_connection, epoch) {
            return Err("The realtime export connection or participant grant changed.".into());
        }
        let devices = &self.state.devices;
        if devices.monitoring != job.realtime_input.is_some() {
            return Err("Input monitoring changed during realtime export.".into());
        }
        if let Some(track) = &job.realtime_input {
            if !owner.input_allowed(devices, self.input_owner)
                || devices.armed_track.as_ref() != Some(track)
                || self
                    .capture
                    .as_ref()
                    .is_none_or(|c| c.failed() || !reservation.binding.matches_input(c))
            {
                return Err("Realtime export lost its input or recording permission.".into());
            }
        }
        Ok(())
    }

    pub(super) fn check_export_source(&self, job: &ExportJob) -> Result<(), String> {
        if !self
            .export
            .snapshots
            .get(&job.revision)
            .is_some_and(|text| {
                text.as_ref() == self.doc.source.as_str()
                    && self.output_base().to_string_lossy() == job.project.as_str()
            })
        {
            return Err("The realtime export project changed.".into());
        }
        self.verify_source().map_err(|(_, message)| message)
    }

    pub(super) fn publish_realtime_export(
        &self,
        job: &ExportJob,
        control: Control,
        progress: &Progress,
        publication: Publication,
    ) -> Result<(), String> {
        // No grant update, cancellation or plan edit can run between the
        // session's decision and publication. Encoding and sync ran off-thread.
        self.check_export_source(job)?;
        self.validate_export(job, &control.reservation)?;
        if job.realtime_input.is_some()
            && self.capture.as_ref().is_none_or(|c| !c.export_available())
        {
            return Err("The monitored input is no longer authorized.".into());
        }
        let temp = publication.checked_file()?;
        control.reservation.owner.claim(progress)?;
        temp.persist_noclobber(&job.path)
            .map_err(|e| e.error.to_string())?;
        Ok(())
    }

    fn release_stale_reservations(&mut self) {
        if !self.export.realtime_pending() {
            return;
        }
        // A long offline job may still be ahead of these outputs. Do not
        // retain device ownership for a disconnected or revoked submitter.
        let mut changed = false;
        for i in 0..self.state.exports.len() {
            let job = &self.state.exports[i];
            if job.state == crate::model::ExportState::Queued
                && let Some(Some(reservation)) = self.export.realtime.get(&job.id)
                && let Err(error) = self.validate_export(job, reservation)
            {
                let job = &mut self.state.exports[i];
                job.state = crate::model::ExportState::Failed;
                job.error = Some(error);
                self.automation.export_event(job);
                if self.export.active.is_none() {
                    self.state.export = Some(super::summary(job));
                }
                changed = true;
            }
        }
        if changed {
            self.release_snapshots();
            if self.export.waiting.is_some() {
                self.start_next_export();
            }
        }
    }

    pub(super) fn poll_realtime_export(&mut self) {
        self.release_stale_reservations();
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
        if check.is_err() {
            // Stop this attempt even during approval, before Port::install.
            // Other queued outputs can belong to a different connection.
            worker.progress.cancel();
        }
        let Ok(request) = control.requests.try_recv() else {
            return;
        };
        let cancelled = worker.progress.cancelled();
        let verified = check.and_then(|()| {
            if cancelled {
                return Err("Export cancelled.".into());
            }
            self.check_export_source(job)?;
            self.validate_export(job, &control.reservation)
        });
        let result = verified.and_then(|()| {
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
    ) -> Result<Publication, String> {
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

    fn owner(socket: &std::sync::Arc<()>, desktop: bool) -> Owner {
        Owner {
            connection: 7,
            socket: std::sync::Arc::downgrade(socket),
            desktop,
            epoch: desktop.then_some(4),
            plugins: false,
        }
    }

    #[test]
    fn realtime_export_disconnect_before_cleanup_and_reconnect_deny_publication() {
        let socket = std::sync::Arc::new(());
        let first = owner(&socket, false);
        let pending = first.clone();
        assert!(first.current(None, None));
        assert_eq!(std::sync::Arc::strong_count(&socket), 1);
        drop(socket);
        // Disconnect has not reached the control queue. A fresh connection
        // with the same numeric ID cannot keep the previous attempt alive.
        let socket = std::sync::Arc::new(());
        let new = owner(&socket, false);
        assert!(new.current(None, None));
        assert!(!pending.current(None, None));
        assert!(pending.claim(&Progress::default()).is_err());
        let cancelled = Progress::default();
        assert!(cancelled.cancel());
        assert!(new.claim(&cancelled).is_err());
        let allowed = Progress::default();
        new.claim(&allowed).unwrap();
        assert!(new.claim(&allowed).is_err());
        assert!(!allowed.cancel());
    }

    #[test]
    fn realtime_export_without_input_still_requires_original_desktop_and_epoch() {
        let socket = std::sync::Arc::new(());
        let original = owner(&socket, true);
        assert!(original.current(Some(7), Some(4)));
        for (desktop, epoch) in [
            (None, Some(4)),
            (Some(9), Some(4)),
            (Some(7), None),
            (Some(7), Some(6)),
        ] {
            assert!(!original.current(desktop, epoch));
        }
        assert!(!owner(&socket, false).current(None, Some(4)));
        drop(socket);
        assert!(!original.current(Some(7), Some(4)));
    }

    #[test]
    fn realtime_export_monitor_requires_current_permissions_and_owner() {
        let socket = std::sync::Arc::new(());
        let cli = owner(&socket, false);
        let mut devices = DeviceStatus::default();
        for input in [true, false] {
            for recording in [true, false] {
                devices.input_allowed = input;
                devices.recording_allowed = recording;
                assert_eq!(cli.input_allowed(&devices, Some(7)), input && recording);
                assert!(!cli.input_allowed(&devices, None));
                assert!(!cli.input_allowed(&devices, Some(8)));
            }
        }
        let verified = owner(&socket, true);
        assert!(verified.input_allowed(&devices, Some(7)));
        assert!(!verified.input_allowed(&devices, Some(8)));
    }

    #[test]
    fn realtime_export_origin_retry_and_ara_are_checked_before_admission() {
        let mut queue = Queue::default();
        queue.realtime.insert(9, None);
        assert!(!queue.realtime_pending());
        let queue_request = serde_json::from_value(
            json!({"op":"queue_exports","revision":1,"realtime":true,"outputs":[{"path":"a.wav"}]}),
        )
        .unwrap();
        let retry = |job| Command::RetryExport {
            job,
            path: None,
            priority: None,
        };
        for request in [queue_request, retry(9)] {
            for origin in ["gui", "cli"] {
                assert!(queue.check_realtime_origin(&request, origin, false).is_ok());
                assert_eq!(
                    queue
                        .check_realtime_origin(&request, origin, true)
                        .unwrap_err()
                        .0,
                    "denied"
                );
            }
            for origin in ["mcp", "client", "script"] {
                assert_eq!(
                    queue
                        .check_realtime_origin(&request, origin, false)
                        .unwrap_err()
                        .0,
                    "denied"
                );
            }
        }
        assert!(queue.check_realtime_origin(&retry(8), "mcp", true).is_ok());
        assert!(!queue.realtime_request(&Command::CancelExport { job: 9 }));
        assert!(check_route(false).is_ok());
        assert_eq!(check_route(true).unwrap_err().0, "invalid");
        assert_eq!(queue.next, 0);
    }

    fn fixture() -> (tempfile::TempDir, Session, impl FnMut(usize)) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("silent.velto");
        fs::write(&path, SOURCE).unwrap();
        let mut s = Session::open(path, dir.path().join("settings.json"));
        let (mut audio, callback) = Audio::realtime_test_output();
        let socket = std::sync::Arc::new(());
        s.connection = Some(7);
        s.export_socket = std::sync::Arc::downgrade(&socket);
        s.state.beat = 0.25;
        s.state.playing = true;
        s.state.looping = true;
        audio.update(s.project().unwrap(), &s.state).unwrap();
        s.state.devices.output = audio.stream_info();
        s.audio = Some(audio);
        let mut callback = callback;
        (dir, s, move |n| {
            let _connection = &socket;
            callback(n);
        })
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
        let (_dir, mut s, _callback) = fixture();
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

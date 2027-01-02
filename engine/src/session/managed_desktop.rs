//! Session-owner decisions shared by explicit close and idle reclamation.
//! Only the authenticated management path may request a desktop.
use super::Session;

#[derive(Clone, Copy, PartialEq)]
enum Check {
    Exit,
    Idle,
    LastClient,
    Discard,
}

impl Session {
    pub(crate) fn managed_show(&mut self, port: u16) -> Result<(), String> {
        self.show_desktop(|session| session.launch_desktop(port))
            .map(|_| ())
            .map_err(|e| format!("Could not show the desktop: {e}"))
    }

    pub(crate) fn managed_busy(&self) -> Option<String> {
        self.managed_work_busy().or_else(|| {
            self.managed_desktop_open()
                .then(|| "Close the desktop first so that unsaved drafts can be reviewed.".into())
        })
    }

    /// Periodic backups delay exit but must not restart the idle timer.
    pub(crate) fn managed_idle_blocked(&self) -> bool {
        self.managed_desktop_open() || self.managed_work_blocker(Check::Idle).is_some()
    }

    /// Only this path can ask the hosts to verify their state and shut down.
    pub(super) fn managed_release_blocked(&self) -> bool {
        // Catalog jobs can outlive the desktop. Wait for the engine to join
        // the worker before rechecking the remaining work and host state.
        self.managed_desktop_open() || self.discovery.busy() || self.last_client_blocker().is_some()
    }

    /// Sleep can keep the desktop attached. Inspect control-thread state only.
    /// Never prompt, capture a snapshot, or cancel a worker during this check.
    pub(crate) fn managed_work_busy(&self) -> Option<String> {
        self.managed_work_blocker(Check::Exit).map(str::to_owned)
    }

    /// Replacing a checkout does not tear down the catalog or idle MIDI ports.
    /// Protect actual notes, recordings and work that can still touch the draft.
    pub(super) fn draft_discard_blocker(&self) -> Option<&'static str> {
        self.managed_work_blocker(Check::Discard)
    }

    pub(super) fn last_client_blocker(&self) -> Option<&'static str> {
        self.managed_work_blocker(Check::LastClient)
    }

    fn managed_work_blocker(&self, check: Check) -> Option<&'static str> {
        if let Some(reason) = self.ara.blocker() {
            return Some(reason);
        }
        let reason = if self.take.is_some() || self.state.devices.recording.is_some() {
            "Finish or cancel the audio recording first."
        } else if self.recordings.is_recording() {
            "Finish or cancel the MIDI recording first."
        } else if self.state.exports.iter().any(|job| !job.state.finished()) {
            "An export is pending. Wait for completion or cancel the export."
        } else if self.automation.has_running_tasks() {
            "A script task is running. Wait for completion or cancel the task."
        } else if check != Check::Idle && self.backups.busy() {
            "Wait for the automatic backup to finish."
        } else if matches!(check, Check::Exit | Check::Idle) && self.discovery.busy() {
            "Wait for plugin discovery or scanning to finish."
        } else if self.editor_request_pending()
            || match check {
                Check::LastClient => self.hosts.idle_release_busy(),
                _ => self.hosts.busy(),
            }
        {
            "Wait for the pending plugin host or editor request to finish."
        } else if check != Check::LastClient && self.hosts.has_live_groups() {
            // Native editors can change state without notifying the host.
            "Running plugins may have unsaved changes. Save their state and stop the hosts first."
        } else if self.state.playing {
            "Stop playback first."
        } else if self.capture.is_some() {
            "Disarm audio input first."
        } else if self.has_timed_midi()
            || self.pending_midi.has_notes()
            || self.audio.as_ref().is_some_and(|a| a.live.has_notes())
            || (check == Check::LastClient && self.ports.has_output_notes())
        {
            "Wait for scheduled MIDI notes or release live notes first."
        } else if check == Check::LastClient && self.ports.has_pending_input() {
            "Wait for pending MIDI input to be processed."
        } else if matches!(check, Check::Exit | Check::Idle) && self.ports.has_connections() {
            "Disconnect active MIDI ports first."
        } else {
            return None;
        };
        Some(reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ExportState, keyboard::editor::DesktopReply};
    use serde_json::json;

    fn fixture() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("managed.velto");
        std::fs::write(
            &path,
            "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\n\
             track keys \"Keys\"\n  clip first 1:1 start\nend\n\npattern start 1\nend\nfinish\n",
        )
        .unwrap();
        let session = Session::open(path, dir.path().join("settings.json"));
        assert_eq!(session.doc.error, None);
        assert_eq!(session.managed_busy(), None);
        (dir, session)
    }

    #[test]
    fn automatic_backup_blocks_exit_and_sleep_without_resetting_idle_time() {
        use std::time::{Duration, Instant};

        let (_dir, mut s) = fixture();
        let now = Instant::now();
        assert!(!s.managed_idle_blocked());
        // The scheduler keeps the worker until the next poll, even if it finishes early.
        s.poll_backups(now);
        assert!(s.managed_work_busy().unwrap().contains("automatic backup"));
        assert_eq!(s.managed_busy(), s.managed_work_busy());
        assert!(!s.managed_idle_blocked());
        assert!(s.managed_release_blocked());

        // A backup must not mask a later blocker in the work checks.
        s.pending_midi.reserve(1).unwrap();
        assert!(s.managed_idle_blocked());
        s.pending_midi.unreserve();
        assert!(!s.managed_idle_blocked());

        while s.backups.busy() {
            assert!(now.elapsed() < Duration::from_secs(20), "Backup timed out");
            std::thread::sleep(Duration::from_millis(5));
            s.poll_backups(now);
        }
        assert_eq!(s.backups.error, None);
        assert_eq!(s.managed_busy(), None);
        assert!(!s.managed_idle_blocked());
        assert!(!s.managed_release_blocked());
    }

    #[test]
    fn managed_show_keeps_the_existing_pipe_and_its_challenge() {
        let (_dir, mut s) = fixture();
        let revision = s.doc.revision;
        assert!(!s.managed_desktop_open());
        let mut pipe = None;
        let opened = s
            .show_desktop(|session| {
                pipe = Some(session.simulated_desktop());
                Ok(())
            })
            .unwrap();
        assert!(opened);
        let pipe = pipe.unwrap();
        assert!(s.managed_desktop_open());
        assert!(s.managed_idle_blocked());
        assert!(s.managed_busy().unwrap().contains("desktop"));
        assert_eq!(s.managed_work_busy(), None);
        assert!(!s.show_desktop(|_| panic!("duplicate desktop")).unwrap());
        assert!(!s.desktop_matches(91));
        pipe.send(Ok(DesktopReply::Connected(91))).unwrap();
        s.poll_editor_bindings();
        assert!(!s.show_desktop(|_| panic!("duplicate desktop")).unwrap());
        assert!(s.desktop_matches(91));
        assert!(!s.desktop_matches(92));
        pipe.send(Err(())).unwrap();
        s.poll_editor_bindings();
        assert!(!s.desktop_matches(91));
        assert!(!s.managed_desktop_open());
        assert!(!s.managed_idle_blocked());
        assert_eq!(s.managed_busy(), None);
        assert_eq!(s.doc.revision, revision);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn managed_desktop_does_not_bypass_manual_reopen_checks() {
        let (_dir, mut s) = fixture();
        let _pipe = s.simulated_desktop();
        let key = crate::identity::path_key(&s.path);
        let mut other = key;
        other[0] ^= 1;
        assert!(s.reopen_desktop(41739, &other, None).is_err());
        assert!(s.reopen_desktop(41739, &key, Some("changed")).is_err());
        assert!(s.managed_desktop_open());
    }

    #[test]
    fn managed_busy_protects_midi_takes_across_connections() {
        let (_dir, mut s) = fixture();
        let request = json!({
            "action":"start", "project_id":s.project().unwrap().id,
            "revision":s.doc.revision, "beat":0, "time_us":100,
            "targets":[{"track":"keys","clip_uid":"keys:first"}]
        });
        for id in [1, 2] {
            s.connection = Some(id);
            s.midi_recording(serde_json::from_value(request.clone()).unwrap())
                .unwrap();
        }
        s.connection = None;
        for id in [1, 2] {
            assert!(s.managed_busy().unwrap().contains("MIDI recording"));
            s.disconnect(id);
        }
        assert_eq!(s.managed_busy(), None);
        assert!(s.audio.is_none());
    }

    #[test]
    fn managed_busy_counts_reserved_notes_even_with_a_desktop() {
        let (_dir, mut s) = fixture();
        let _pipe = s.simulated_desktop();
        s.pending_midi.reserve(1).unwrap();
        assert!(s.managed_work_busy().unwrap().contains("MIDI notes"));
        assert_eq!(s.managed_busy(), s.managed_work_busy());
        s.pending_midi.unreserve();
        assert_eq!(s.managed_work_busy(), None);
        assert!(s.managed_busy().unwrap().contains("desktop"));
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn managed_busy_preserves_unsaved_plugin_state_until_the_host_stops() {
        let (_dir, mut s) = fixture();
        // The test worker uses only in-memory metadata and a simulated frame.
        s.hosts.silent_frame(&s.path);
        assert!(!s.hosts.busy());
        assert!(s.managed_busy().unwrap().contains("unsaved changes"));
        assert!(s.managed_idle_blocked());
        assert!(
            s.draft_discard_blocker()
                .unwrap()
                .contains("unsaved changes")
        );
        assert!(!s.managed_release_blocked());
        // A live group must never hide blockers later in the same check.
        s.pending_midi.reserve(1).unwrap();
        assert!(s.managed_release_blocked());
        s.pending_midi.unreserve();
        s.hosts.clear();
        assert_eq!(s.managed_busy(), None);
    }

    #[test]
    fn managed_busy_protects_pending_work_and_ignores_finished_exports() {
        use ExportState::*;
        let (_dir, mut s) = fixture();
        s.state.devices.recording = Some(
            serde_json::from_value(json!({
                "take_id":"1", "revision":1, "track":"keys", "start":0, "end":1,
                "beat":1, "sample_rate":48000, "frames":1, "waiting":false, "ready":true
            }))
            .unwrap(),
        );
        assert!(s.managed_busy().unwrap().contains("audio recording"));
        s.state.devices.recording = None;
        s.state.playing = true;
        assert!(s.managed_busy().unwrap().contains("playback"));
        s.state.playing = false;
        let job = |id, state| {
            serde_json::from_value(json!({
                "id":id, "attempt":1, "state":state, "priority":0, "project":"managed.velto",
                "revision":1, "through_master":true, "master_gain":0, "start":0, "end":1,
                "sample_rate":48000, "format":"wav", "bit_depth":16, "tail_frames":0,
                "first_frame":0, "frames":1, "written":0, "path":"mix.wav"
            }))
            .unwrap()
        };
        for state in [Queued, Running, Cancelling, Completed, Failed, Cancelled] {
            s.state.exports = vec![job(1, Completed), job(2, state)];
            let reason = s.managed_busy();
            assert_eq!(s.draft_discard_blocker().is_none(), state.finished());
            if state.finished() {
                assert_eq!(reason, None);
            } else {
                assert!(reason.unwrap().contains("export"));
            }
        }
        assert!(s.audio.is_none());
    }
}

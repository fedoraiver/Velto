//! Local preferences never grant access. Only set_audio_input can arm a source.
use super::{Outcome, Session, Value, invalid, json};
use crate::{audio::devices::Direction, model::devices::AudioSettings};

#[cfg(test)]
#[path = "devices/tests.rs"]
mod tests;

const INPUT_DISCONNECTED: &str = "Audio input disconnected. Restore the device and arm again.";

impl Session {
    pub(super) fn release_desktop_devices(&mut self) {
        if let Some(owner) = self.desktop_connection {
            self.forget_client_context(owner);
            self.drop_participant(owner);
            self.separation.clear();
            self.retrospective.disconnect(owner);
            self.desktop_connection = None;
            if self.input_owner == Some(owner) && !self.state.devices.recording_allowed {
                self.disarm();
            }
            self.close_desktop_ports();
        }
    }

    pub(super) fn recording_allowed(&self) -> bool {
        (self.state.devices.recording_allowed || self.trusted_device_request)
            && (self.managed.is_none()
                || self
                    .connection
                    .is_some_and(|id| self.desktop_audio_access(id).1))
    }

    pub(super) fn recheck_audio_owner(&mut self) {
        // The caller changing the grant may be a different manager. Only
        // the original, still-bound desktop can keep this input and take.
        let Some(owner) = self.input_owner else {
            return;
        };
        if self.managed.is_none() {
            return;
        }
        match self.desktop_audio_access(owner) {
            (false, _) => self.disarm(),
            (true, false) => self.abort_take("Recording permission was revoked."),
            (true, true) => {}
        }
    }

    pub(crate) fn allow_audio_input(&mut self, allowed: bool) {
        if !allowed {
            self.disarm();
        }
        self.state.devices.input_allowed = allowed;
    }

    pub(super) fn list_audio_devices(&mut self) -> Outcome<Value> {
        // Only direct, verified device requests may load drivers. The desktop
        // plugin grant is scoped to a different set of commands.
        #[cfg(all(target_os = "windows", feature = "asio"))]
        if self.trusted_device_request
            && self.connection.is_some()
            && self.connection == self.desktop_connection
            && self.audio.is_none()
            && self.capture.is_none()
            && self.realtime.can_auto_connect()
        {
            return self.realtime.enumerate(|| {
                self.provider
                    .refresh()
                    .map(|list| json!(list))
                    .map_err(|e| ("audio", e))
            });
        }
        let list = self.provider.list().map_err(|e| ("audio", e))?;
        Ok(json!(list))
    }

    fn check_input_access(&self) -> Outcome<()> {
        if self.state.devices.input_allowed || self.trusted_device_request {
            return Ok(());
        }
        Err((
            "denied",
            "Audio input requires the verified desktop or local startup approval.".into(),
        ))
    }

    pub(super) fn configure_audio(&mut self, settings: AudioSettings) -> Outcome<Value> {
        settings.validate().map_err(invalid)?;
        // Applying any changed preference releases both streams, including a private input.
        if self.capture.is_some() && settings != self.state.devices.settings {
            self.check_input_access()?;
        }
        if settings != self.state.devices.settings && self.recording_active() {
            return Err((
                "busy",
                "Finish recording before changing audio devices.".into(),
            ));
        }
        // A settings write may retain assignments for other projects, but
        // cannot create a new send for a project we cannot identify here.
        let current = &self.state.devices.settings;
        for bus in &settings.bus_outputs {
            if self
                .doc
                .project
                .as_ref()
                .is_none_or(|p| p.id != bus.project_id)
                && (settings.output != current.output || !current.bus_outputs.contains(bus))
            {
                return Err(invalid("Assign physical outputs in their owning project."));
            }
        }
        if let Some(project) = &self.doc.project {
            settings
                .validate_project_outputs(project)
                .map_err(invalid)?;
        }
        // Resetting to the system defaults must also work on a disconnected host.
        if settings != AudioSettings::default() {
            let list = self.provider.list().map_err(|e| ("audio", e))?;
            if settings.output.is_some()
                || !settings.output_channels.is_empty()
                || settings.sample_rate.is_some()
                || settings.buffer_frames.is_some()
            {
                let selected =
                    settings.for_project(self.doc.project.as_ref().map(|p| p.id.as_str()));
                Direction::Output
                    .select(&list, &selected)
                    .map_err(|e| ("audio", e))?;
            }
            if settings.input.is_some() {
                Direction::Input
                    .select(&list, &settings)
                    .map_err(|e| ("audio", e))?;
            }
        }
        self.settings
            .configure_audio(settings)
            .map_err(|e| ("settings", e))?;
        self.replace_audio_settings();
        Ok(json!({"settings":self.state.devices.settings}))
    }

    pub(super) fn apply_audio_settings(&mut self) {
        // A different engine may share the settings file. A watcher update
        // cannot revoke a live stream or move a recording to another device.
        if !self.realtime_active() {
            self.replace_audio_settings();
        }
    }

    fn replace_audio_settings(&mut self) {
        let current = &self.state.devices.settings;
        if self
            .settings
            .audio()
            .map_or_else(|| *current == AudioSettings::default(), |s| s == current)
        {
            return;
        }
        self.close_devices();
        self.state.devices.settings = self.settings.audio().cloned().unwrap_or_default();
        if let Some(rate) = self.state.devices.settings.sample_rate {
            self.hosts.reconcile_rate(rate);
        }
        self.state.devices.input_error = None;
        self.state.audio_error = None;
    }

    pub(super) fn close_devices(&mut self) {
        // An output plan can fail before the next driver poll. Preserve the
        // take while its capture feed and last stream report are still live.
        self.interrupt_take("Audio output stopped during recording.");
        self.recordings.lost_transport();
        self.disarm();
        self.stop_timed();
        if let Some(audio) = self.audio.take() {
            audio.finish_levels(&mut self.state.levels);
        }
        self.state.devices.output = None;
        self.state.devices.active_bus_outputs.clear();
        self.state.playing = false;
        self.state.peaks = [0.; 2];
        self.state.track_peaks.clear();
        self.state.modulation.clear();
    }

    pub(super) fn disarm(&mut self) {
        self.abort_take("Audio input was released during recording.");
        if let Some(audio) = self.audio.as_mut() {
            if self.state.devices.monitoring {
                audio.realtime_export.invalidate();
            }
            audio.monitor.write(None);
        }
        self.capture = None;
        self.input_owner = None;
        self.state.devices.owns_input = false;
        self.automation.release_input();
        let state = &mut self.state.devices;
        state.input = None;
        state.armed_track = None;
        state.monitoring_shared = false;
        state.monitoring = false;
        state.monitor_drops = 0;
        state.monitor_misses = 0;
    }

    pub(super) fn poll_devices(&mut self) {
        // A duplex driver can fail both streams in the same poll. Record both
        // errors before closing output also releases the input.
        let input_failed = self.capture.as_ref().is_some_and(|input| input.failed());
        if input_failed {
            self.state.devices.input_error = Some(INPUT_DISCONNECTED.into());
        }
        if let Some(output) = &self.audio {
            if output.failed() {
                self.close_devices();
                self.state.audio_error =
                    Some("Audio output disconnected. Restore the device and retry.".into());
                return;
            }
            output.report_output(&mut self.state.devices);
        }
        if let Some(input) = &mut self.capture {
            if input_failed {
                self.interrupt_take("Audio input disconnected during recording.");
                self.disarm();
                return;
            }
            input.report(&mut self.state.devices);
        }
        self.poll_take();
    }

    pub(super) fn set_audio_input(
        &mut self,
        armed: bool,
        input: Option<String>,
        track: Option<String>,
        monitor: Option<bool>,
        channels: Option<Vec<u16>>,
        client: &str,
    ) -> Outcome<Value> {
        // A disarm after a disconnect also clears the input diagnostic.
        self.check_input_access()?;
        if !armed {
            if input.is_some() || track.is_some() || monitor == Some(true) || channels.is_some() {
                return Err(invalid(
                    "Disarm with armed=false and no input, channels, track or monitoring.",
                ));
            }
            self.disarm();
            self.state.devices.input_error = None;
        } else {
            let state = &self.state.devices;
            if input.is_none() || input != state.settings.input {
                return Err(invalid("Supply the currently selected audio input ID."));
            }
            if channels
                .as_deref()
                .is_some_and(|route| route != state.settings.input_route())
            {
                return Err(invalid(
                    "The selected input channels changed. Refresh and arm again.",
                ));
            }
            let track = track
                .filter(|id| {
                    self.doc
                        .project
                        .as_ref()
                        .is_some_and(|p| p.tracks.iter().any(|t| t.id == *id))
                })
                .ok_or_else(|| invalid("Supply an existing input track ID."))?;
            if state.armed_track.as_ref().is_some_and(|id| *id != track) {
                return Err((
                    "busy",
                    "Disarm the current track before arming another.".into(),
                ));
            }
            let opening = self.capture.is_none();
            // Sharing follows the startup grants, independent of the desktop's right to record.
            let shared = state.input_allowed && !state.recording_allowed;
            if !opening && !shared && self.input_owner != self.connection {
                return Err(("busy", "Disarm the input before changing its owner.".into()));
            }
            let monitoring = monitor.unwrap_or(state.monitoring);
            if let Err(error) = self.arm(&track, monitoring) {
                if opening {
                    self.disarm();
                }
                return Err(error);
            }
            if opening && (client == "gui" || self.recording_allowed()) {
                self.input_owner = self.connection;
            }
            // Only starting another take clears a previous recovery notice.
            self.state.devices.armed_track = Some(track);
            self.state.devices.monitoring_shared = shared;
            self.state.devices.monitoring = monitoring;
            self.poll_devices();
            if self.capture.is_none() {
                return Err((
                    "audio",
                    self.state
                        .devices
                        .input_error
                        .clone()
                        .or_else(|| self.state.audio_error.clone())
                        .unwrap_or_else(|| "Audio input unavailable.".into()),
                ));
            }
        }
        let state = &self.state.devices;
        Ok(json!({
            "armed_track":state.armed_track,
            "monitoring":state.monitoring,
            "source":state.input.as_ref().map(|info| info.physical_route()),
        }))
    }

    fn open_selected_input(&mut self) -> Outcome<()> {
        self.realtime.acquire()?;
        let state = &mut self.state.devices;
        let mut input = self
            .provider
            .input(&state.settings)
            .map_err(|e| ("audio", e))?;
        input.report(state);
        if input.failed()
            || state.input.as_ref().is_none_or(|info| {
                Direction::Input
                    .verify_opened(info, &state.settings, None)
                    .is_err()
            })
        {
            return Err(("audio", INPUT_DISCONNECTED.into()));
        }
        self.capture = Some(input);
        Ok(())
    }

    fn arm(&mut self, track: &str, monitor: bool) -> Outcome<()> {
        if self.capture.is_none() {
            self.open_selected_input().inspect_err(|(_, message)| {
                self.state.devices.input_error = Some(message.clone());
            })?;
        }
        // An exclusive output failure is already reported in audio_error.
        self.state.devices.input_error = None;
        if monitor != self.state.devices.monitoring {
            let opening_output = self.audio.is_none();
            if monitor {
                self.ensure_input()?;
            }
            let input = self.capture.as_mut().unwrap();
            let output = self.audio.as_mut().unwrap();
            if monitor {
                if output.sample_rate() != input.sample_rate() {
                    if opening_output {
                        self.release_idle_output();
                    }
                    let message = "Monitoring requires matching sample rates. Select a rate supported by both devices.";
                    self.state.devices.input_error = Some(message.into());
                    return Err(invalid(message));
                }
                output.realtime_export.invalidate();
                output.monitor.write(Some(input.monitor(track)));
            } else {
                output.realtime_export.invalidate();
                output.monitor.write(None);
                input.stop_monitor();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod channel_tests {
    use super::*;
    use crate::{
        audio::{Audio, capture::Capture, devices::Provider},
        model::devices::{BusOutput, DeviceList, StreamInfo},
        reload::Watcher,
        settings::SettingsStore,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    };

    struct InputOnly(Arc<AtomicUsize>);

    impl Provider for InputOnly {
        fn list(&self) -> Result<DeviceList, String> {
            unreachable!("Arming must not refresh the device catalog.")
        }

        fn output(&self, _: &AudioSettings) -> Result<Audio, String> {
            unreachable!("A rejected input must not reach the monitor.")
        }

        fn input(&self, settings: &AudioSettings) -> Result<Capture, String> {
            let mut route = settings.input_route().to_vec();
            if self.0.fetch_add(1, Relaxed) == 0 {
                route.reverse();
            }
            Ok(Capture::simulated(StreamInfo {
                id: "usb".into(),
                name: "Studio".into(),
                sample_rate: 48000,
                sample_format: "f32".into(),
                channels: 4,
                route,
                requested_frames: None,
                callback_frames: None,
                buffer_frames: None,
                timestamp_latency_ns: None,
                xruns: 0,
            }))
        }
    }

    fn silent_session() -> (tempfile::TempDir, Session, Arc<AtomicUsize>) {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::empty(
            dir.path().join("silent.velto"),
            SettingsStore::passive(dir.path().join("settings.json")),
            Watcher::passive(),
        );
        session.doc.project = Some(crate::format::parse_with_id(
            "velto 1 id song\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\nend\nfinish",
            "temporary",
        ).unwrap());
        let opens = Arc::<AtomicUsize>::default();
        session.provider = Box::new(InputOnly(opens.clone()));
        session.state.devices.settings = AudioSettings {
            input: Some("usb".into()),
            input_channels: vec![4, 1],
            ..Default::default()
        };
        (dir, session, opens)
    }

    #[test]
    fn physical_input_checks_permission_and_expected_channels_before_open_and_again_after() {
        let (_dir, mut session, opens) = silent_session();
        let settings = session.state.devices.settings.clone();
        let arm = |s: &mut Session, channels, monitor| {
            s.set_audio_input(
                true,
                Some("usb".into()),
                Some("keys".into()),
                Some(monitor),
                channels,
                "cli",
            )
        };
        assert_eq!(
            arm(&mut session, Some(vec![4, 1]), false).unwrap_err().0,
            "denied"
        );
        session.allow_audio_input(true);
        assert_eq!(
            arm(&mut session, Some(vec![1, 4]), true).unwrap_err().0,
            "invalid"
        );
        assert_eq!(opens.load(Relaxed), 0);
        assert_eq!(
            arm(&mut session, Some(vec![4, 1]), true).unwrap_err().0,
            "audio"
        );
        assert!(session.capture.is_none() && session.state.devices.input.is_none());
        assert_eq!(session.state.devices.settings, settings);
        session.poll_devices();
        assert_eq!(opens.load(Relaxed), 1);
        let result = arm(&mut session, None, false).unwrap();
        assert_eq!(result["source"], json!({"device":"usb","channels":[4,1]}));
        assert_eq!(opens.load(Relaxed), 2);
        session.allow_audio_input(false);
        assert!(session.capture.is_none() && !session.state.devices.monitoring);
    }

    #[test]
    fn physical_duplex_loss_clears_active_routes_and_requires_authorized_rearm() {
        let (_dir, mut session, opens) = silent_session();
        let revision = session.doc.revision;
        session.connection = Some(7);
        session.allow_audio_input(true);
        let arm = |s: &mut Session| {
            s.set_audio_input(
                true,
                Some("usb".into()),
                Some("keys".into()),
                Some(false),
                Some(vec![4, 1]),
                "gui",
            )
        };
        // The first opening reports the selected pair in reverse order.
        assert_eq!(arm(&mut session).unwrap_err().0, "audio");
        arm(&mut session).unwrap();
        assert_eq!(session.input_owner, Some(7));
        let state = &mut session.state.devices;
        state.settings.output = Some("usb".into());
        state.settings.bus_outputs.push(BusOutput {
            project_id: "song".into(),
            track: "keys".into(),
            channels: vec![4, 3],
        });
        let settings = state.settings.clone();
        let mut output = state.input.clone().unwrap();
        output.route = vec![1, 2];
        state.output = Some(output.clone());
        state.active_bus_outputs = settings.bus_outputs.clone();
        session.audio = Some(Audio::simulated_output(output));
        session.capture.as_ref().unwrap().simulate_disconnect();
        session.audio.as_ref().unwrap().simulate_disconnect();
        session.poll_devices();
        let state = &session.state.devices;
        assert!(state.input_error.is_some() && session.state.audio_error.is_some());
        assert!(state.input.is_none() && state.output.is_none());
        assert!(state.active_bus_outputs.is_empty() && state.armed_track.is_none());
        assert!(session.capture.is_none() && session.audio.is_none());
        assert!(session.input_owner.is_none() && !state.monitoring);
        assert_eq!(state.settings, settings);
        session.poll_devices();
        assert_eq!(opens.load(Relaxed), 2);
        session.allow_audio_input(false);
        assert_eq!(arm(&mut session).unwrap_err().0, "denied");
        session.allow_audio_input(true);
        session.poll_devices();
        assert_eq!(opens.load(Relaxed), 2);
        assert_eq!(
            arm(&mut session).unwrap()["source"]["channels"],
            json!([4, 1])
        );
        assert_eq!(opens.load(Relaxed), 3);
        assert!(session.audio.is_none() && session.state.devices.active_bus_outputs.is_empty());
        assert_eq!(session.state.devices.settings, settings);
        assert_eq!(session.doc.revision, revision);
        assert!(session.undo.is_empty() && session.redo.is_empty());
    }
}

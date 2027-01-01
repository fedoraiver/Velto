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
        // Resetting to the system defaults must also work on a disconnected host.
        if settings != AudioSettings::default() {
            let list = self.provider.list().map_err(|e| ("audio", e))?;
            if settings.output.is_some()
                || !settings.output_channels.is_empty()
                || settings.sample_rate.is_some()
                || settings.buffer_frames.is_some()
            {
                Direction::Output
                    .select(&list, &settings)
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
        self.audio = None;
        self.state.devices.output = None;
        self.state.playing = false;
        self.state.peaks = [0.; 2];
        self.state.track_peaks.clear();
        self.state.modulation.clear();
    }

    pub(super) fn disarm(&mut self) {
        self.abort_take("Audio input was released during recording.");
        if let Some(audio) = self.audio.as_mut() {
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
            self.state.devices.output = output.stream_info();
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
        client: &str,
    ) -> Outcome<Value> {
        // A disarm after a disconnect also clears the input diagnostic.
        self.check_input_access()?;
        if !armed {
            if input.is_some() || track.is_some() || monitor == Some(true) {
                return Err(invalid(
                    "Disarm with armed=false and no input, track or monitoring.",
                ));
            }
            self.disarm();
            self.state.devices.input_error = None;
        } else {
            let state = &self.state.devices;
            if input.is_none() || input != state.settings.input {
                return Err(invalid("Supply the currently selected audio input ID."));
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
        Ok(
            json!({"armed_track":self.state.devices.armed_track,"monitoring":self.state.devices.monitoring}),
        )
    }

    fn open_selected_input(&mut self) -> Outcome<()> {
        self.realtime.acquire()?;
        let state = &mut self.state.devices;
        let mut input = self
            .provider
            .input(&state.settings)
            .map_err(|e| ("audio", e))?;
        input.report(state);
        if input.failed() || state.input.as_ref().map(|i| &i.id) != state.settings.input.as_ref() {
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
                output.monitor.write(Some(input.monitor(track)));
            } else {
                output.monitor.write(None);
                input.stop_monitor();
            }
        }
        Ok(())
    }
}

//! Only successful input on an explicitly armed connection reaches its take.
#[cfg(test)]
#[path = "midi_input/connections.rs"]
mod connections;
#[cfg(test)]
#[path = "midi_input/midi_chain.rs"]
mod midi_chain_tests;
#[path = "midi_input/registry.rs"]
pub(super) mod registry;
#[cfg(test)]
#[path = "midi_input/tests.rs"]
mod tests;
use super::{Outcome, Session, Value, invalid, json, midi_ports::DRIVER};
#[cfg(test)]
use crate::audio::Audio;
use crate::model::live::{MidiAction, MidiInput};

// Port callbacks share validation and delivery with client commands. Only a
// client needs the resolved message serialized into a command reply.
pub(super) enum Routed {
    Started(MidiInput, bool),
    Released(usize),
}

fn started(input: &MidiInput, repeated: bool) -> Value {
    let mut reply = json!(input);
    reply.as_object_mut().unwrap().retain(|key, value| {
        !value.is_null()
            && !matches!(key.as_str(), "window" | "source")
            && !(key == "action" && input.action == MidiAction::NoteOn)
    });
    reply["repeated"] = json!(repeated);
    reply
}

impl Session {
    pub(super) fn live_input(&mut self) -> &mut crate::audio::live::Input {
        self.audio
            .as_mut()
            .map_or(&mut self.pending_midi, |audio| &mut audio.live)
    }

    // Internal sound only. Physical outputs keep their original owners and
    // still receive the matching key-up through the ordinary input path.
    pub(super) fn silence_live(&mut self, track: Option<&str>) {
        self.forget_active_timed(track);
        self.live_input().silence(track);
    }

    pub(super) fn ensure_input(&mut self) -> Outcome<()> {
        self.ensure_live_output(true)
    }

    pub(super) fn ensure_live_output(&mut self, reconcile_hosts: bool) -> Outcome<()> {
        if self.audio.is_none() {
            let epoch = self.ara_epoch();
            let project = self
                .doc
                .project
                .as_ref()
                .ok_or_else(|| invalid("Fix the source before using this project."))?;
            self.realtime.acquire()?;
            let opened = self
                .provider
                .open_output(&self.state.devices.settings, project)
                .and_then(|mut audio| {
                    // Editor activity may only use the existing generation.
                    // Let prepare reject a rate mismatch without retiring it.
                    if reconcile_hosts {
                        self.hosts.reconcile_rate(audio.sample_rate());
                    }
                    let ara = self
                        .ara
                        .worker(project, &self.media, audio.sample_rate(), epoch);
                    let warning = audio.update_hosted(
                        project,
                        &self.state,
                        &self.hosts,
                        &mut self.media,
                        ara,
                    )?;
                    audio.report_published_plan(&mut self.state, warning);
                    Ok(audio)
                });
            self.audio = Some(opened.map_err(|message| {
                self.state.audio_error = Some(message.clone());
                ("audio", message)
            })?);
            self.audio
                .as_mut()
                .unwrap()
                .live
                .attach(&mut self.pending_midi);
        }
        Ok(())
    }
    pub(crate) fn disconnect(&mut self, connection: u64) {
        self.drop_participant(connection);
        self.forget_client_context(connection);
        if self.desktop_connection == Some(connection) {
            self.release_desktop_devices();
        }
        if self.input_owner == Some(connection) {
            self.disarm();
        }
        self.retrospective.disconnect(connection);
        self.recordings.disconnect(connection);
        self.automation.forget_windows(connection);
        self.live_input()
            .release(|h| h.connection == connection && !h.input.source.starts_with('\0'));
        let _ = self.ports.release(|owner, _| owner == connection);
        self.release_idle_realtime();
    }

    pub(super) fn midi_input(&mut self, input: MidiInput) -> Outcome<Value> {
        let connection = self
            .connection
            .ok_or_else(|| invalid("Live input requires a connection."))?;
        let routed = self.route_midi(connection, input, self.trusted_device_request)?;
        Ok(match routed {
            Routed::Started(input, repeated) => started(&input, repeated),
            Routed::Released(released) => json!({"released":released}),
        })
    }

    fn lift_midi(&mut self, connection: u64, input: &MidiInput) -> Outcome<usize> {
        let released = self.live_input().lift(connection, input);
        let external = self.ports.release(|owner, m| {
            owner == connection
                && m.held()
                && m.source == input.source
                && m.window == input.window
                && m.trigger_id == input.trigger_id
        })?;
        Ok(released + external)
    }

    pub(super) fn route_midi(
        &mut self,
        connection: u64,
        mut input: MidiInput,
        desktop: bool,
    ) -> Outcome<Routed> {
        input.validate().map_err(invalid)?;
        let now = self.midi_time_us();
        if input.action == MidiAction::Panic {
            let matches = |owner: u64, m: &MidiInput| {
                owner == connection
                    && m.source == input.source
                    && (input.window.is_none() || input.window == m.window)
            };
            let released = self
                .live_input()
                .release(|h| matches(h.connection, &h.input))
                + self.ports.release(matches)?;
            self.recordings.input(connection, &input, now);
            return Ok(Routed::Released(released));
        }
        if input.action == MidiAction::NoteOff {
            let released = self.lift_midi(connection, &input)?;
            self.recordings.input(connection, &input, now);
            return Ok(Routed::Released(released));
        }
        let continuous = connection == DRIVER
            && matches!(input.action, MidiAction::PitchBend | MidiAction::Aftertouch);
        if !continuous
            && let Some(original) = self
                .ports
                .repeated(connection, &input)
                .or_else(|| self.live_input().repeated(connection, &input))
        {
            return Ok(Routed::Started(original, true));
        }

        let ids = input
            .targets
            .as_deref_mut()
            .unwrap_or(input.target.as_mut_slice());
        let targets = self.resolve_targets(ids, desktop)?;
        let outputs: Vec<_> = ids
            .iter()
            .filter(|id| id.starts_with("midi:"))
            .cloned()
            .collect();
        for id in &outputs {
            self.ports.check_output(id, connection, &input, desktop)?;
        }
        if !targets.is_empty() && input.action.is_note() {
            self.ensure_input()?;
        }
        if !targets.is_empty() {
            self.live_input()
                .press(connection, &input, &targets)
                .map_err(|message| ("busy", message.to_owned()))?;
        }
        if let Err(e) = self.ports.send(connection, &input, &outputs) {
            if input.held() {
                let _ = self.lift_midi(connection, &input);
            }
            return Err(e);
        }
        self.recordings.input(connection, &input, now);
        Ok(Routed::Started(input, false))
    }

    pub(super) fn resolve_targets(
        &self,
        ids: &mut [String],
        desktop: bool,
    ) -> Outcome<Vec<(String, crate::model::Sound)>> {
        let mut tracks = vec![];
        for target in ids {
            if target.starts_with("midi:") {
                self.ports.output_ready(target, desktop)?;
                continue;
            }
            if target == "selected_track" {
                *target = self
                    .state
                    .track
                    .clone()
                    .ok_or_else(|| invalid("No selected track."))?;
            }
            if tracks.iter().any(|(id, _)| id == target) {
                return Err(invalid("Multiple targets resolve to the same track."));
            }
            let sound = self
                .project()?
                .tracks
                .iter()
                .find(|t| t.id == *target)
                .ok_or_else(|| invalid("Unknown track."))?
                .sound;
            tracks.push((target.clone(), sound));
        }
        Ok(tracks)
    }
}

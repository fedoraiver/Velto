//! Live performance is scoped to the transport connection and never saved.
#[cfg(test)]
#[path = "midi_input/connections.rs"]
mod connections;
#[path = "midi_input/registry.rs"]
pub(super) mod registry;
#[cfg(test)]
#[path = "midi_input/tests.rs"]
mod tests;
use super::{Outcome, Session, Value, invalid, json};
#[cfg(test)]
use crate::audio::Audio;
use crate::model::live::{MidiAction, MidiInput};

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
    fn live_input(&mut self) -> &mut crate::audio::live::Input {
        self.audio
            .as_mut()
            .map_or(&mut self.pending_midi, |audio| &mut audio.live)
    }

    pub(super) fn ensure_input(&mut self) -> Outcome<()> {
        if self.audio.is_none() {
            let project = self.project()?;
            let opened =
                self.provider
                    .output(&self.state.devices.settings)
                    .and_then(|mut audio| {
                        audio.update(project, &self.state)?;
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
            self.state.audio_error = None;
            self.state.devices.output = self.audio.as_ref().and_then(|audio| audio.stream_info());
        }
        Ok(())
    }
    pub(crate) fn disconnect(&mut self, connection: u64) {
        if self.input_owner == Some(connection) {
            self.disarm();
        }
        self.automation.forget_windows(connection);
        self.live_input()
            .release(|h| h.connection == connection && !h.input.source.starts_with('\0'));
    }

    pub(super) fn midi_input(&mut self, mut input: MidiInput) -> Outcome<Value> {
        let connection = self
            .connection
            .ok_or_else(|| invalid("Live input requires a connection."))?;
        input.validate().map_err(invalid)?;
        if input.action == MidiAction::Panic {
            let released = self.live_input().release(|h| {
                h.connection == connection
                    && h.input.source == input.source
                    && (input.window.is_none() || input.window == h.input.window)
            });
            return Ok(json!({"released":released}));
        }
        if input.action == MidiAction::NoteOff {
            let released = self.live_input().lift(connection, &input);
            return Ok(json!({"released":released}));
        }
        if let Some(original) = self.live_input().repeated(connection, &input) {
            return Ok(started(&original, true));
        }

        let project = self.project()?;
        let mut targets = vec![];
        for target in input
            .target
            .iter_mut()
            .chain(input.targets.iter_mut().flatten())
        {
            if target == "selected_track" {
                *target = self
                    .state
                    .track
                    .clone()
                    .ok_or_else(|| invalid("No selected track."))?;
            }
            if targets.iter().any(|(id, _)| id == target) {
                return Err(invalid("Multiple targets resolve to the same track."));
            }
            let sound = project
                .tracks
                .iter()
                .find(|t| t.id == *target)
                .ok_or_else(|| invalid("Unknown track."))?
                .sound;
            targets.push((target.clone(), sound));
        }
        if input.action.is_note() {
            self.ensure_input()?;
        }
        self.live_input()
            .press(connection, &input, &targets)
            .map_err(|message| ("busy", message.to_owned()))?;
        Ok(started(&input, false))
    }
}

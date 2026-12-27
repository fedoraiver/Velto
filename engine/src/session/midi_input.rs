//! Live performance is scoped to the transport connection and never saved.
#[cfg(test)]
#[path = "midi_input/connections.rs"]
mod connections;
#[cfg(test)]
#[path = "midi_input/tests.rs"]
mod tests;
use super::{Outcome, Session, Value, invalid, json};
use crate::{
    api::{MidiAction, MidiInput},
    audio::{
        Audio,
        live::{Held, Trigger},
    },
};

fn identifier(name: &str, value: &str) -> Outcome<()> {
    if value.trim().is_empty() || value.len() > 128 || value.chars().any(char::is_control) {
        return Err(invalid(format!(
            "Expected a nonblank {name} of at most 128 bytes without control characters."
        )));
    }
    Ok(())
}

fn started(held: &Held, repeated: bool) -> Value {
    json!({"trigger_id":held.trigger.id,"target":held.track,"channel":held.channel,
           "note":held.note,"velocity":held.velocity,"repeated":repeated})
}

impl Session {
    pub(super) fn ensure_input(&mut self) -> Outcome<()> {
        if self.audio.is_none() {
            let project = self.project()?;
            let opened = Audio::new().and_then(|mut audio| {
                audio.update(project, &self.state)?;
                Ok(audio)
            });
            self.audio = Some(opened.map_err(|message| {
                self.state.audio_error = Some(message.clone());
                ("audio", message)
            })?);
            self.state.audio_error = None;
        }
        Ok(())
    }

    pub(crate) fn disconnect(&mut self, connection: u64) {
        self.automation.forget_windows(connection);
        if let Some(audio) = &mut self.audio {
            audio.live.release(|h| {
                h.trigger.connection == connection && !h.trigger.source.starts_with('\0')
            });
        }
    }

    pub(super) fn midi_input(&mut self, input: MidiInput) -> Outcome<Value> {
        let connection = self
            .connection
            .ok_or_else(|| invalid("Live input requires a connection."))?;
        let MidiInput {
            action,
            source,
            window,
            trigger_id,
            target,
            note,
            velocity,
            channel,
        } = input;
        identifier("source", &source)?;
        if let Some(name) = &window {
            identifier("window", name)?;
        }
        let has_note =
            target.is_some() || note.is_some() || velocity.is_some() || channel.is_some();
        if action == MidiAction::Panic {
            if has_note || trigger_id.is_some() {
                return Err(invalid("Panic takes only source and an optional window."));
            }
            let released = self.audio.as_mut().map_or(0, |a| {
                a.live.release(|h| {
                    h.trigger.connection == connection
                        && h.trigger.source == source
                        && window.as_ref().is_none_or(|w| *w == h.trigger.window)
                })
            });
            return Ok(json!({"released":released}));
        }
        let window = window.ok_or_else(|| invalid("Expected window."))?;
        let id = trigger_id.ok_or_else(|| invalid("Expected trigger_id."))?;
        identifier("trigger_id", &id)?;
        let trigger = Trigger {
            connection,
            source,
            window,
            id,
        };
        if action == MidiAction::NoteOff {
            if has_note {
                return Err(invalid(
                    "Note off takes only source, window and trigger_id.",
                ));
            }
            let released = self
                .audio
                .as_mut()
                .map_or(0, |a| a.live.release(|h| h.trigger == trigger));
            return Ok(json!({"released":released}));
        }

        let note = note
            .filter(|n| *n <= 127)
            .ok_or_else(|| invalid("Expected note 0 to 127."))?;
        let velocity = velocity
            .filter(|v| (1..=127).contains(v))
            .ok_or_else(|| invalid("Expected velocity 1 to 127."))?;
        let channel = channel
            .filter(|c| (1..=16).contains(c))
            .ok_or_else(|| invalid("Expected channel 1 to 16."))?;
        let target = target.ok_or_else(|| invalid("Expected target."))?;
        if let Some(held) = self.audio.as_ref().and_then(|a| a.live.held(&trigger)) {
            return Ok(started(held, true));
        }
        let track = if target == "selected_track" {
            self.state
                .track
                .clone()
                .ok_or_else(|| invalid("No selected track."))?
        } else {
            target
        };
        let project = self.project()?;
        let sound = project
            .tracks
            .iter()
            .find(|t| t.id == track)
            .ok_or_else(|| invalid("Unknown track."))?
            .sound;
        self.ensure_input()?;
        let held = Held {
            trigger,
            track,
            channel,
            note,
            velocity,
        };
        let held = self
            .audio
            .as_mut()
            .unwrap()
            .live
            .press(held, sound)
            .map_err(|message| ("busy", message.to_owned()))?;
        Ok(started(held, false))
    }
}

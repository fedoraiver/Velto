//! Shared live-input wire format. The server supplies connection identity.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod recording;
pub use recording::{MidiRecording, Overlap, RecordingAction, RecordingTarget};

pub const MAX_VOICES: usize = 64;
/// Live audition messages share the input connection but never enter a take.
pub const AUDITION_SOURCE: &str = "velto.audition";

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MidiAction {
    NoteOn,
    NoteOff,
    Panic,
    Chord,
    Cc,
    ProgramChange,
    PitchBend,
    Aftertouch,
    Sustain,
}

impl MidiAction {
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Self::NoteOn => &["note", "velocity"],
            Self::Chord => &["notes", "velocity"],
            Self::Cc => &["controller", "value", "release_value"],
            Self::ProgramChange => &["program"],
            Self::PitchBend | Self::Aftertouch => &["value"],
            Self::Sustain | Self::NoteOff | Self::Panic => &[],
        }
    }

    pub fn is_note(self) -> bool {
        matches!(self, Self::NoteOn | Self::Chord)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MidiInput {
    pub action: MidiAction,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Monotonic input microseconds. Use the clock supplied at recording start, or omit for the engine clock."
    )]
    pub time_us: Option<u64>,
    #[schemars(
        description = "Input source scoped to this connection. Use velto.audition to exclude previews from live takes."
    )]
    pub source: String,
    #[schemars(description = "Window ID. Omit only for source-wide panic.")]
    pub window: Option<String>,
    #[schemars(description = "Unique string per press, reused for its release.")]
    pub trigger_id: Option<String>,
    #[schemars(
        description = "selected_track, a track ID or a connected, locally approved MIDI output ID."
    )]
    pub target: Option<String>,
    #[schemars(
        description = "Distinct tracks and connected, locally approved MIDI outputs, resolved at press time.",
        length(min = 1, max = 64)
    )]
    pub targets: Option<Vec<String>>,
    #[schemars(range(min = 0, max = 127))]
    pub note: Option<u8>,
    #[schemars(
        description = "Distinct MIDI notes from 0 to 127, one trigger for the entire chord.",
        length(min = 1, max = 64)
    )]
    pub notes: Option<Vec<u8>>,
    #[schemars(range(min = 1, max = 127))]
    pub velocity: Option<u8>,
    #[schemars(range(min = 1, max = 16))]
    pub channel: Option<u8>,
    #[schemars(range(min = 0, max = 127))]
    pub controller: Option<u8>,
    #[schemars(description = "CC and channel aftertouch use 0 to 127. Pitch bend uses -8192 to 8191 with center 0.", range(min = -8192, max = 8191))]
    pub value: Option<i16>,
    #[schemars(
        description = "Optional CC value sent on release.",
        range(min = 0, max = 127)
    )]
    pub release_value: Option<u8>,
    #[schemars(range(min = 0, max = 127))]
    pub program: Option<u8>,
}

fn identifier(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 128 && !text.chars().any(char::is_control)
}

pub fn valid_targets(targets: &[String]) -> bool {
    (1..=MAX_VOICES).contains(&targets.len())
        && targets
            .iter()
            .enumerate()
            .all(|(i, id)| identifier(id) && !targets[..i].contains(id))
}

impl MidiInput {
    pub fn held(&self) -> bool {
        match self.action {
            MidiAction::Cc => self.release_value.is_some(),
            MidiAction::ProgramChange | MidiAction::Panic | MidiAction::NoteOff => false,
            _ => true,
        }
    }

    pub fn pitches(&self) -> &[u8] {
        self.notes.as_deref().unwrap_or(self.note.as_slice())
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        use MidiAction::*;
        if !identifier(&self.source) || self.window.as_deref().is_some_and(|w| !identifier(w)) {
            return Err(
                "Expected nonblank source and window IDs of at most 128 bytes without control characters.",
            );
        }
        for (field, present) in [
            ("note", self.note.is_some()),
            ("notes", self.notes.is_some()),
            ("velocity", self.velocity.is_some()),
            ("controller", self.controller.is_some()),
            ("program", self.program.is_some()),
            ("value", self.value.is_some()),
            ("release_value", self.release_value.is_some()),
        ] {
            if present && !self.action.fields().contains(&field) {
                return Err("Unexpected field for this MIDI action.");
            }
        }
        if matches!(self.action, NoteOff | Panic)
            && (self.target.is_some() || self.targets.is_some() || self.channel.is_some())
        {
            return Err("A release uses the original channel and targets.");
        }
        if self.action == Panic {
            return self
                .trigger_id
                .is_none()
                .then_some(())
                .ok_or("Panic takes only source and an optional window.");
        }
        if self.window.is_none() || !self.trigger_id.as_deref().is_some_and(identifier) {
            return Err(
                "Expected window and a nonblank trigger_id of at most 128 bytes without control characters.",
            );
        }
        if self.action == NoteOff {
            return Ok(());
        }
        if !matches!(self.channel, Some(1..=16)) {
            return Err("Expected channel 1 to 16.");
        }
        let targets = match (&self.target, &self.targets) {
            (Some(target), None) => std::slice::from_ref(target),
            (None, Some(targets)) => targets.as_slice(),
            _ => return Err("Specify exactly one of target or targets."),
        };
        if !valid_targets(targets) {
            return Err("Expected 1 to 64 distinct track IDs, selected_track or MIDI output IDs.");
        }
        if self.action.is_note() {
            if !matches!(self.velocity, Some(1..=127)) {
                return Err("Expected velocity 1 to 127.");
            }
            let pitches = self.pitches();
            if pitches.is_empty()
                || pitches.len() * targets.len() > MAX_VOICES
                || pitches
                    .iter()
                    .enumerate()
                    .any(|(i, n)| *n > 127 || pitches[..i].contains(n))
            {
                return Err(
                    "Expected distinct notes from 0 to 127 and at most 64 voices across all targets.",
                );
            }
        }
        match self.action {
            Cc if !matches!(self.controller, Some(0..=127))
                || self.release_value.is_some_and(|v| v > 127) =>
            {
                Err("Expected controller and optional release_value from 0 to 127.")
            }
            Cc | Aftertouch if !matches!(self.value, Some(0..=127)) => {
                Err("Expected value from 0 to 127.")
            }
            PitchBend if !matches!(self.value, Some(-8192..=8191)) => {
                Err("Expected pitch bend value from -8192 to 8191.")
            }
            ProgramChange if !matches!(self.program, Some(0..=127)) => {
                Err("Expected program from 0 to 127.")
            }
            _ => Ok(()),
        }
    }
}

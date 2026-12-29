//! A portable group of displayed note occurrences, independent of project IDs.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MAX_NOTES: usize = 8192;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteClipboard {
    #[schemars(range(min = 1, max = 1))]
    pub version: u8,
    #[schemars(length(min = 1, max = MAX_NOTES))]
    pub notes: Vec<ClipboardNote>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClipboardNote {
    /// Beats from the earliest selected onset.
    #[schemars(range(min = 0))]
    pub offset: f64,
    /// Duration in beats.
    #[schemars(extend("exclusiveMinimum" = 0))]
    pub length: f64,
    #[schemars(range(max = 127))]
    pub midi: u8,
    #[schemars(range(min = 1, max = 127))]
    pub velocity: u8,
}

impl NoteClipboard {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != 1 {
            return Err("Unsupported note clipboard version.");
        }
        if !(1..=MAX_NOTES).contains(&self.notes.len()) {
            return Err("Use 1 to 8192 notes per clipboard.");
        }
        if !self.notes.iter().any(|n| n.offset == 0.)
            || self.notes.iter().any(|n| {
                !n.offset.is_finite()
                    || n.offset < 0.
                    || !n.length.is_finite()
                    || n.length <= 0.
                    || n.midi > 127
                    || !(1..=127).contains(&n.velocity)
            })
        {
            return Err(
                "Expected offsets starting at zero, positive lengths, MIDI pitches 0 to 127 and velocities 1 to 127.",
            );
        }
        Ok(())
    }
}

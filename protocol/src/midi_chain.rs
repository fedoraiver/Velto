//! Ordered, one-to-one processing on a source track before voice admission.
//! The inspector's example and the engine use the same integer arithmetic.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MAX_PROCESSORS: usize = 16;
pub const CONTROLLERS: [u8; 3] = [1, 7, 11];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Processor {
    #[schemars(description = "Stable project identifier unique within this track.")]
    pub id: String,
    #[serde(default)]
    pub bypassed: bool,
    pub operation: Operation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    /// Shift each pitch and clamp to MIDI keys 0 through 127.
    Transpose {
        #[schemars(range(min = -127, max = 127))]
        semitones: i16,
    },
    /// Scale attack velocity, round, then add the offset and clamp to 1 through 127.
    Velocity {
        #[schemars(range(max = 200))]
        percent: u16,
        #[schemars(range(min = -127, max = 127))]
        offset: i16,
    },
    /// Scale modulation (1), volume (7) or expression (11). Keep the channel and controller.
    ScaleCc {
        #[schemars(description = "Choose CC 1, 7 or 11.")]
        controller: u8,
        #[schemars(range(max = 200))]
        percent: u16,
    },
}

pub fn validate(processors: &[Processor]) -> Result<(), String> {
    if processors.len() > MAX_PROCESSORS {
        return Err(format!(
            "A track can have at most {MAX_PROCESSORS} MIDI processors."
        ));
    }
    for (i, p) in processors.iter().enumerate() {
        if !crate::identifier(&p.id) {
            return Err("Invalid MIDI processor ID.".into());
        }
        if processors[..i].iter().any(|other| other.id == p.id) {
            return Err(format!("Duplicate MIDI processor ID '{}'.", p.id));
        }
        match p.operation {
            Operation::Transpose { semitones } if !(-127..=127).contains(&semitones) => {
                return Err("MIDI transposition must be between -127 and 127 semitones.".into());
            }
            Operation::Velocity { offset, .. } if !(-127..=127).contains(&offset) => {
                return Err("MIDI velocity offset must be between -127 and 127.".into());
            }
            Operation::ScaleCc { controller, .. } if !CONTROLLERS.contains(&controller) => {
                return Err("Choose MIDI controller 1, 7 or 11.".into());
            }
            Operation::Velocity { percent, .. } | Operation::ScaleCc { percent, .. }
                if percent > 200 =>
            {
                return Err("MIDI scaling must be between 0 and 200 percent.".into());
            }
            _ => {}
        }
    }
    Ok(())
}

fn scale(value: u8, percent: u16) -> i32 {
    (i32::from(value) * i32::from(percent) + 50) / 100
}

/// Apply once after resolving clip transposition and occurrence velocity.
/// An existing zero is a release or a silent onset, never a new attack.
pub fn note(processors: &[Processor], mut pitch: u8, mut velocity: u8) -> (u8, u8) {
    if velocity == 0 {
        return (pitch, velocity);
    }
    for p in processors.iter().filter(|p| !p.bypassed) {
        match p.operation {
            Operation::Transpose { semitones } => {
                pitch = (i32::from(pitch) + i32::from(semitones)).clamp(0, 127) as u8;
            }
            Operation::Velocity { percent, offset } => {
                velocity = (scale(velocity, percent) + i32::from(offset)).clamp(1, 127) as u8;
            }
            Operation::ScaleCc { .. } => {}
        }
    }
    (pitch, velocity)
}

pub fn cc(processors: &[Processor], number: u8, mut value: u8) -> u8 {
    if CONTROLLERS.contains(&number) {
        for p in processors {
            if !p.bypassed
                && let Operation::ScaleCc {
                    controller,
                    percent,
                } = p.operation
                && controller == number
            {
                value = scale(value, percent).min(127) as u8;
            }
        }
    }
    value
}

#[cfg(test)]
mod tests;

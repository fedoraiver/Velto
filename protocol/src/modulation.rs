//! A modulation patch has its own node and cable IDs. Destinations use the
//! same addresses and native units as parameter discovery and project writes.
mod parameters;
mod plan;
pub use plan::{FEEDBACK, Level, Plan, Step, Target};

use crate::{Project, parameters::Parameter};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MAX_NODES: usize = 16;
pub const MAX_CONNECTIONS: usize = 48;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Modulation {
    pub nodes: Vec<Node>,
    pub connections: Vec<Connection>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    Lfo {
        waveform: Waveform,
        rate_hz: f32,
        /// Starting phase in cycles, from zero to one.
        phase: f32,
        amplitude: f32,
    },
    Envelope {
        track: String,
        tap: Tap,
        attack_ms: f32,
        release_ms: f32,
        /// Linear input gain before peak detection.
        sensitivity: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Waveform {
    Sine,
    Triangle,
    Saw,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tap {
    Pre,
    Post,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    pub id: String,
    pub source: String,
    pub target: String,
    /// Nonnegative modulation amount in the target parameter's own units.
    pub depth: f32,
    pub inverted: bool,
    pub bypass: bool,
}

impl Connection {
    pub fn amount(&self) -> f32 {
        if self.bypass {
            0.
        } else if self.inverted {
            -self.depth
        } else {
            self.depth
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Rate,
    Amplitude,
    Sensitivity,
}

impl Input {
    pub fn key(self) -> &'static str {
        match self {
            Self::Rate => "rate_hz",
            Self::Amplitude => "amplitude",
            Self::Sensitivity => "sensitivity",
        }
    }

    pub fn address(self, node: &str) -> String {
        format!("modulator:{node}:{}", self.key())
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Rate => (0.01, 40.),
            Self::Amplitude => (0., 1.),
            Self::Sensitivity => (0., 16.),
        }
    }

    pub fn bound(self, value: f32) -> f32 {
        let (min, max) = self.range();
        value.clamp(min, max)
    }

    pub fn base(self, source: &Source) -> Option<f32> {
        match (self, source) {
            (Self::Rate, Source::Lfo { rate_hz, .. }) => Some(*rate_hz),
            (Self::Amplitude, Source::Lfo { amplitude, .. }) => Some(*amplitude),
            (Self::Sensitivity, Source::Envelope { sensitivity, .. }) => Some(*sensitivity),
            _ => None,
        }
    }
}

impl Source {
    pub fn inputs(&self) -> &'static [Input] {
        match self {
            Self::Lfo { .. } => &[Input::Rate, Input::Amplitude],
            Self::Envelope { .. } => &[Input::Sensitivity],
        }
    }
}

impl Modulation {
    /// Global parameter edits may change values but cannot rewire the patch.
    pub fn same_topology(&self, other: &Self) -> bool {
        self.nodes.len() == other.nodes.len()
            && self.nodes.iter().zip(&other.nodes).all(|(a, b)| {
                a.id == b.id
                    && match (&a.source, &b.source) {
                        (Source::Lfo { .. }, Source::Lfo { .. }) => true,
                        (Source::Envelope { track: a, .. }, Source::Envelope { track: b, .. }) => {
                            a == b
                        }
                        _ => false,
                    }
            })
            && self.connections.len() == other.connections.len()
            && self
                .connections
                .iter()
                .zip(&other.connections)
                .all(|(a, b)| a.id == b.id && a.source == b.source && a.target == b.target)
    }

    pub fn resolve(&self, project: &Project, address: &str) -> Option<Target> {
        if let Some((track, param)) = Parameter::resolve(project, address) {
            param.range()?;
            let index = project.tracks.iter().position(|t| t.id == track.id)?;
            return Some(Target::Track(index, param));
        }
        let (id, key) = address.strip_prefix("modulator:")?.split_once(':')?;
        let index = self.nodes.iter().position(|n| n.id == id)?;
        self.nodes[index]
            .source
            .inputs()
            .iter()
            .find(|input| input.key() == key)
            .map(|&input| Target::Node(index, input))
    }
}

#[cfg(test)]
mod tests;

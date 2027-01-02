//! Parameter addresses depend on project IDs, never display names or positions.
use crate::{BeatRange, Project, Track};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    pub id: String,
    pub x: f64,
    pub y: f64,
}

/// One operation on a structured, offline parameter. Positions are zero-based
/// in the resulting order. Point coordinates are normalized to [0, 1].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum ParameterChange {
    InsertPoint { point: CurvePoint },
    MovePoint { point: CurvePoint },
    RemovePoint { id: String },
    MoveItem { id: String, position: usize },
}

impl ParameterChange {
    pub const VERSION: u32 = 1;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ParameterValue {
    Integer(i64),
    Number(f64),
    Switch(bool),
    Text(String),
    Points(Vec<CurvePoint>),
    Order(Vec<String>),
    Envelope(Vec<crate::media::EnvelopePoint>),
    Warp(Vec<crate::media::WarpPoint>),
}

impl ParameterValue {
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Integer(i) => Some(*i as f64),
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// A scalar can arrive as either JSON number representation.
    pub fn equivalent(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Integer(i), Self::Number(n)) | (Self::Number(n), Self::Integer(i)) => {
                *i as f64 == *n
            }
            _ => self == other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Track,
    Modulation,
    Vca,
    Vst3,
    Clap,
    Vst2,
    Auv2,
    Auv3,
    VendorApi,
    MidiCc,
    Macro,
    PluginState,
    PresetFile,
    Window,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[serde(rename = "number", alias = "scalar")]
    Scalar,
    Integer,
    Boolean,
    Enum,
    String,
    Curve,
    Array,
}

/// The effective capabilities of one field on a particular instance.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Definition {
    #[serde(alias = "id")]
    pub key: String,
    pub provider: Provider,
    pub source: Value,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub unit: Option<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Native units per increment, counted from min (or zero without bounds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default)]
    pub choices: Vec<String>,
    pub readable: bool,
    pub writable: bool,
    pub automatable: bool,
    pub realtime: bool,
    pub undoable: bool,
}

impl Definition {
    pub const VERSION: u32 = 1;
    pub const MAX_POINTS: usize = 256;
    pub const MAX_ITEMS: usize = 256;
    pub const MAX_BYTES: usize = 1024;

    /// Snap a gesture in native units. Clients still have to check the range.
    pub fn snap(&self, n: f64) -> f64 {
        let Some(step) = self.step else { return n };
        let base = self.min.unwrap_or_default();
        base + ((n - base) / step).round() * step
    }

    pub fn accepts(&self, value: &ParameterValue) -> bool {
        let valid_id = |id: &str| {
            !id.is_empty()
                && id.len() <= 96
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        let in_range = |n: f64| {
            n.is_finite()
                && self.min.is_none_or(|min| min <= n)
                && self.max.is_none_or(|max| n <= max)
                && self.step.is_none_or(|step| {
                    step.is_finite()
                        && step > 0.
                        && (n - self.snap(n)).abs()
                            <= (8. * f64::EPSILON * n.abs().max(step)).min(step * 1e-6)
                })
        };
        match (self.kind, value) {
            (Kind::Scalar, v) => v.number().is_some_and(in_range),
            (Kind::Integer, ParameterValue::Integer(i)) => in_range(*i as f64),
            (Kind::Boolean, ParameterValue::Switch(_)) => true,
            (Kind::Enum, ParameterValue::Text(s)) => self.choices.contains(s),
            (Kind::String, ParameterValue::Text(s)) => s.len() <= Self::MAX_BYTES,
            (Kind::Curve, ParameterValue::Points(points)) => {
                let mut ids = std::collections::HashSet::new();
                (2..=Self::MAX_POINTS).contains(&points.len())
                    && points[0].x == 0.0
                    && points.last().unwrap().x == 1.0
                    && points.windows(2).all(|pair| pair[0].x < pair[1].x)
                    && points
                        .iter()
                        .all(|p| (0.0..=1.0).contains(&p.y) && valid_id(&p.id) && ids.insert(&p.id))
            }
            (Kind::Array, ParameterValue::Order(order)) => {
                let mut ids = std::collections::HashSet::new();
                (1..=Self::MAX_ITEMS).contains(&order.len())
                    && order.iter().all(|id| valid_id(id) && ids.insert(id))
            }
            _ => false,
        }
    }

    pub fn describe(&self, address: String, value: Option<Value>) -> Value {
        let mut row = json!(self);
        row["version"] = json!(Self::VERSION);
        row["address"] = json!(address);
        if self.readable
            && let Some(value) = value
        {
            row["value"] = value;
        }
        match self.kind {
            Kind::String => row["max_bytes"] = json!(Self::MAX_BYTES),
            Kind::Curve => {
                row["constraints"] = json!({"min_points":2,"max_points":Self::MAX_POINTS,
                "x":[0,1],"y":[0,1],"strictly_increasing":true,"endpoints_required":true,"unique_ids":true})
            }
            Kind::Array => {
                row["constraints"] = json!({"min_items":1,"max_items":Self::MAX_ITEMS,
                    "unique_ids":true,"permutation_only":true})
            }
            _ => {}
        }
        row
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Parameter {
    Gain,
    Pan,
    Mute,
    Solo,
}

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    #[default]
    Linear,
    Hold,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub parameter: Parameter,
    pub id: String,
    pub beat: f64,
    pub value: f64,
    /// Shape of the segment from this point to the next.
    pub curve: Curve,
}

impl Parameter {
    pub const ALL: [Self; 4] = [Self::Gain, Self::Pan, Self::Mute, Self::Solo];

    pub fn key(self) -> &'static str {
        match self {
            Self::Gain => "gain",
            Self::Pan => "pan",
            Self::Mute => "mute",
            Self::Solo => "solo",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    pub fn address(self, track: &str) -> String {
        format!("track:{track}:{}", self.key())
    }

    pub fn resolve<'a>(project: &'a Project, address: &str) -> Option<(&'a Track, Self)> {
        let (id, key) = address.strip_prefix("track:")?.split_once(':')?;
        Some((
            project.tracks.iter().find(|t| t.id == id)?,
            Self::from_key(key)?,
        ))
    }

    pub fn range(self) -> Option<std::ops::RangeInclusive<f64>> {
        match self {
            Self::Gain => Some(-90.0..=12.0),
            Self::Pan => Some(-1.0..=1.0),
            Self::Mute | Self::Solo => None,
        }
    }

    pub fn value(self, track: &Track) -> Value {
        match self {
            Self::Gain => json!(track.gain_db),
            Self::Pan => json!(track.pan),
            Self::Mute => json!(track.mute),
            Self::Solo => json!(track.solo),
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Gain => "dB",
            Self::Pan => "normalized",
            _ => "boolean",
        }
    }

    pub fn definition(self) -> Definition {
        let unit = self.unit();
        let range = self.range();
        Definition {
            key: self.key().into(),
            provider: Provider::Track,
            source: json!(self.key()),
            kind: if range.is_some() {
                Kind::Scalar
            } else {
                Kind::Boolean
            },
            unit: Some(unit.into()),
            min: range.as_ref().map(|r| *r.start()),
            max: range.as_ref().map(|r| *r.end()),
            step: None,
            choices: vec![],
            readable: true,
            writable: true,
            automatable: range.is_some(),
            realtime: false,
            undoable: true,
        }
    }

    pub fn describe(self, track: &Track) -> Value {
        let mut row = self
            .definition()
            .describe(self.address(&track.id), Some(self.value(track)));
        row["track"] = json!(track.id);
        row
    }

    /// The parser sorts by parameter and beat, independent of source line order.
    pub fn points(self, track: &Track) -> &[Point] {
        let points = &track.automation;
        let start = points.partition_point(|p| p.parameter < self);
        let end = points.partition_point(|p| p.parameter <= self);
        &points[start..end]
    }

    /// Evaluate in project beats on the control thread. Leave the base value intact.
    pub fn at_project(self, project: &Project, track: &Track, beat: f64) -> Value {
        project
            .curves
            .at(&self.address(&track.id), beat)
            .map_or_else(|| self.at(track, beat), Value::from)
    }

    /// Legacy track points and base value, without shared instances.
    pub fn at(self, track: &Track, beat: f64) -> Value {
        self.point_at(track, beat)
            .map_or_else(|| self.value(track), Value::from)
    }

    /// Numeric automation without serialization. The base applies before the first point.
    pub fn point_at(self, track: &Track, beat: f64) -> Option<f64> {
        let points = self.points(track);
        let i = points.partition_point(|p| p.beat < beat || BeatRange::same_beat(p.beat, beat));
        let a = &points[i.checked_sub(1)?];
        if a.curve == Curve::Linear
            && let Some(b) = points.get(i)
        {
            let t = ((beat - a.beat) / (b.beat - a.beat)).clamp(0., 1.);
            return Some(a.value + (b.value - a.value) * t);
        }
        Some(a.value)
    }
}

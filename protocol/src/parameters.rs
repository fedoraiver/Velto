//! Project mixer parameters. Addresses never depend on a display name or track order.
use crate::{BeatRange, Project, Track};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Parameter {
    Gain,
    Pan,
    Mute,
    Solo,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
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

    pub fn describe(self, track: &Track) -> Value {
        let unit = self.unit();
        let range = self.range();
        json!({"address":self.address(&track.id),"track":track.id,"key":self.key(),
            "unit":unit,"type":if range.is_some() {"number"} else {"boolean"},
            "min":range.as_ref().map(|r|r.start()),"max":range.as_ref().map(|r|r.end()),
            "value":self.value(track),"writable":true,"automatable":range.is_some()})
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

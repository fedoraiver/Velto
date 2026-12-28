//! Inert project references. Only an explicit engine operation checks file metadata.
use crate::{BeatRange, Project, parameters::Curve};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod parameters;
pub use parameters::ClipParameter;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub path: String,
    /// Optional declared bound, independent of the file's current availability.
    pub duration_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<u64>,
    pub line: usize,
}

impl Source {
    pub fn seconds(&self, frames: u64) -> Result<f64, String> {
        let rate = self
            .sample_rate
            .ok_or("Frame edits require a declared source sample rate.")?;
        if self.frames.is_none_or(|limit| frames > limit) || rate == 0 {
            return Err("Frame outside the declared source.".into());
        }
        Ok(frames as f64 / f64::from(rate))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FadeShape {
    #[default]
    Linear,
    EqualPower,
    SCurve,
}

impl FadeShape {
    pub const ALL: [Self; 3] = [Self::Linear, Self::EqualPower, Self::SCurve];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EnvelopePoint {
    pub id: String,
    /// Seconds from the placement start. Trims retain points outside the visible window.
    pub seconds: f64,
    pub gain_db: f64,
    #[serde(default)]
    pub curve: Curve,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegionEdits {
    pub gain_db: f64,
    pub fade_in_seconds: f64,
    pub fade_out_seconds: f64,
    pub fade_in_shape: FadeShape,
    pub fade_out_shape: FadeShape,
    pub reverse: bool,
    pub envelope: Vec<EnvelopePoint>,
    /// Opaque, single-token project options for extensions.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, String>,
}

impl RegionEdits {
    pub fn validate(&self) -> Result<(), String> {
        if !(-90.0..=12.0).contains(&self.gain_db) {
            return Err("Clip gain must be between -90 and 12 dB.".into());
        }
        if [self.fade_in_seconds, self.fade_out_seconds]
            .into_iter()
            .any(|n| !n.is_finite() || n < 0.)
        {
            return Err("Fade lengths must be nonnegative seconds.".into());
        }
        let mut ids = std::collections::HashSet::new();
        let mut previous = None;
        for p in &self.envelope {
            if !crate::identifier(&p.id) || !ids.insert(&p.id) {
                return Err("Use distinct envelope point IDs within the clip.".into());
            }
            if !p.seconds.is_finite()
                || !(-90.0..=12.0).contains(&p.gain_db)
                || previous.is_some_and(|s| p.seconds <= s || BeatRange::same_beat(s, p.seconds))
            {
                return Err("Use increasing envelope times and gains from -90 to 12 dB.".into());
            }
            previous = Some(p.seconds);
        }
        Ok(())
    }

    /// Local points have the same base, hold and linear semantics as track points.
    pub fn gain_at(&self, seconds: f64) -> f64 {
        let i = self
            .envelope
            .partition_point(|p| p.seconds < seconds || BeatRange::same_beat(p.seconds, seconds));
        if i == 0 {
            return self.gain_db;
        }
        let a = &self.envelope[i - 1];
        if a.curve == Curve::Linear
            && let Some(b) = self.envelope.get(i)
        {
            let t = ((seconds - a.seconds) / (b.seconds - a.seconds)).clamp(0., 1.);
            return a.gain_db + (b.gain_db - a.gain_db) * t;
        }
        a.gain_db
    }
}

/// Half-open source interval at native speed, independent of project tempo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub source: String,
    pub offset_seconds: f64,
    pub duration_seconds: f64,
    #[serde(flatten)]
    pub edits: RegionEdits,
}

pub(super) fn no_pattern(line: &usize) -> bool {
    *line == 0
}

impl Region {
    /// Round the two absolute endpoints independently so neighboring cuts share one boundary.
    pub fn frame_range(&self, source: &Source) -> Option<std::ops::Range<u64>> {
        let rate = f64::from(source.sample_rate?);
        let first = (self.offset_seconds * rate).round() as u64;
        let end = ((self.offset_seconds + self.duration_seconds) * rate).round() as u64;
        (self.source == source.id && first < end && end <= source.frames?).then_some(first..end)
    }

    pub fn within(&self, source: &Source) -> bool {
        let end = self.offset_seconds + self.duration_seconds;
        self.source == source.id
            && self.offset_seconds >= 0.
            && end.is_finite()
            && end > self.offset_seconds
            && (source.frames.is_none() || self.frame_range(source).is_some())
            && source
                .duration_seconds
                .is_none_or(|limit| end <= limit || BeatRange::same_beat(end, limit))
    }

    /// Recompute the beat span after a move or time map change. Never stretch the source.
    pub fn range(&self, project: &Project, start: f64) -> Option<BeatRange> {
        let limit = project.beats();
        let seconds = project.seconds_at(start) + self.duration_seconds;
        let last = project.seconds_at(limit);
        if !seconds.is_finite() || seconds > last && !BeatRange::same_beat(seconds, last) {
            return None;
        }
        let end = if BeatRange::same_beat(seconds, last) {
            limit
        } else {
            project.beat_at_seconds(seconds)
        };
        let range = BeatRange { start, end };
        range.within(limit).then_some(range)
    }

    /// Intersect with a project range, preserving the exact original source boundaries.
    pub fn excerpt(&self, project: &Project, start: f64, range: BeatRange) -> Option<Self> {
        let span = self.range(project, start)?;
        if !range.overlaps(start, span.end - start) {
            return None;
        }
        self.trimmed(
            project,
            start,
            BeatRange {
                start: range.start.max(start),
                end: range.end.min(span.end),
            },
        )
    }

    /// Move either edge on the project time map. The caller checks the resulting
    /// interval against the full source, never against the last visible window.
    pub fn trimmed(&self, project: &Project, start: f64, range: BeatRange) -> Option<Self> {
        let span = self.range(project, start)?;
        if !range.within(project.beats()) {
            return None;
        }
        let position = |beat: f64| {
            if BeatRange::same_beat(beat, start) {
                0.
            } else if BeatRange::same_beat(beat, span.end) {
                self.duration_seconds
            } else {
                project.seconds_at(beat) - project.seconds_at(start)
            }
        };
        let from = position(range.start);
        let to = position(range.end);
        let offset = self.offset_seconds
            + if self.edits.reverse {
                self.duration_seconds - to
            } else {
                from
            };
        let mut edits = self.edits.clone();
        for point in &mut edits.envelope {
            point.seconds -= from;
        }
        (to > from).then(|| Self {
            source: self.source.clone(),
            offset_seconds: if BeatRange::same_beat(offset, 0.) {
                0.
            } else {
                offset
            },
            duration_seconds: to - from,
            edits,
        })
    }
}

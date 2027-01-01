//! Inert project references. Only an explicit engine operation checks file metadata.
use crate::{BeatRange, Project, parameters::Curve};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod ara;
mod parameters;
mod peaks;
mod transients;
mod warp;
pub use ara::{AraBinding, AraPlayback};
pub use parameters::ClipParameter;
pub use peaks::{PeakPage, PeakQuery};
pub use transients::{TransientMarker, TransientPage, TransientQuery};
pub use warp::WarpPoint;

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegionEdits {
    pub gain_db: f64,
    pub fade_in_seconds: f64,
    pub fade_out_seconds: f64,
    pub fade_in_shape: FadeShape,
    pub fade_out_shape: FadeShape,
    pub reverse: bool,
    pub muted: bool,
    pub pitch_semitones: f64,
    /// Output duration divided by the length of the source interval.
    pub stretch_ratio: f64,
    pub warp: Vec<WarpPoint>,
    pub envelope: Vec<EnvelopePoint>,
    /// The clip UID identifies playback. This binding owns its editable modification.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ara: Option<AraBinding>,
    /// Opaque, single-token project options for extensions.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extensions: BTreeMap<String, String>,
}

impl Default for RegionEdits {
    fn default() -> Self {
        Self {
            gain_db: 0.,
            fade_in_seconds: 0.,
            fade_out_seconds: 0.,
            fade_in_shape: FadeShape::Linear,
            fade_out_shape: FadeShape::Linear,
            reverse: false,
            muted: false,
            pitch_semitones: 0.,
            stretch_ratio: 1.,
            warp: Vec::new(),
            envelope: Vec::new(),
            ara: None,
            extensions: BTreeMap::new(),
        }
    }
}

impl RegionEdits {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(ara) = &self.ara {
            ara.validate()?;
            self.validate_ara_mapping()?;
        }
        if !(-48.0..=48.0).contains(&self.pitch_semitones) {
            return Err("Clip pitch must be between -48 and 48 semitones.".into());
        }
        if !(Self::MIN_STRETCH..=Self::MAX_STRETCH).contains(&self.stretch_ratio) {
            return Err("Stretch ratio must be between 1/16 and 16.".into());
        }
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

/// Half-open native source interval. Placement duration is measured in output seconds.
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
    /// Convert an absolute frame boundary. A rounded cut maps back to its exact edge.
    pub fn seconds_at_frame(&self, source: &Source, frame: u64) -> Result<f64, String> {
        let range = self
            .frame_range(source)
            .ok_or("Expected a source with declared frames and sample rate.")?;
        if frame == range.start {
            Ok(self.offset_seconds)
        } else if frame == range.end {
            Ok(self.offset_seconds + self.duration_seconds)
        } else if range.contains(&frame) {
            source.seconds(frame)
        } else {
            Err("Source frame outside the media placement.".into())
        }
    }

    /// Round the two absolute endpoints independently so neighboring cuts share one boundary.
    pub fn frame_range(&self, source: &Source) -> Option<std::ops::Range<u64>> {
        if self.source != source.id {
            return None;
        }
        self.native_frames(source.sample_rate?, source.frames?)
    }

    fn native_frames(&self, sample_rate: u32, frames: u64) -> Option<std::ops::Range<u64>> {
        let rate = f64::from(sample_rate);
        let first = (self.offset_seconds * rate).round() as u64;
        let end = ((self.offset_seconds + self.duration_seconds) * rate).round() as u64;
        (first < end && end <= frames).then_some(first..end)
    }

    pub fn within(&self, source: &Source) -> bool {
        let end = self.offset_seconds + self.duration_seconds;
        self.source == source.id
            && self.offset_seconds >= 0.
            && end.is_finite()
            && end > self.offset_seconds
            && (source.frames.is_none() || self.frame_range(source).is_some())
            && self.edits.ara.as_ref().is_none_or(|ara| {
                source
                    .sample_rate
                    .is_none_or(|rate| rate == ara.sample_rate)
                    && source
                        .frames
                        .is_none_or(|frames| frames == ara.source_frames as u64)
                    && source.duration_seconds.is_none_or(|seconds| {
                        (seconds * f64::from(ara.sample_rate)).round() <= ara.source_frames as f64
                    })
            })
            && source
                .duration_seconds
                .is_none_or(|limit| end <= limit || BeatRange::same_beat(end, limit))
    }

    /// Recompute the beat span after a move or time map change, preserving output seconds.
    pub fn range(&self, project: &Project, start: f64) -> Option<BeatRange> {
        let limit = project.beats();
        let seconds = project.seconds_at(start) + self.output_seconds();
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
                self.output_seconds()
            } else {
                let elapsed = project.seconds_at(beat) - project.seconds_at(start);
                // Beat to seconds round trips at a landmark must not create a tiny
                // extra segment when the landmark lands on the new edge.
                let i = self.edits.warp.partition_point(|p| p.seconds < elapsed);
                self.edits.warp[i.saturating_sub(1)..]
                    .iter()
                    .take(2)
                    .find(|p| {
                        BeatRange::same_beat(
                            project.seconds_at(start) + p.seconds,
                            project.seconds_at(beat),
                        )
                    })
                    .map_or(elapsed, |p| p.seconds)
            }
        };
        let from = position(range.start);
        let to = position(range.end);
        let first = self.source_distance(from);
        let last = self.source_distance(to);
        let offset = self.absolute_source(if self.edits.reverse { last } else { first });
        let mut edits = self.edits.clone();
        if !edits.warp.is_empty() {
            // Retain hidden anchors so extending an edge restores the original map.
            for point in &mut edits.warp {
                point.seconds -= from;
                point.source_seconds -= first;
            }
            edits.stretch_ratio = ((to - from) / (last - first))
                .clamp(RegionEdits::MIN_STRETCH, RegionEdits::MAX_STRETCH);
        }
        for point in &mut edits.envelope {
            point.seconds -= from;
        }
        if to <= from || last <= first {
            return None;
        }
        let mut result = Self {
            source: self.source.clone(),
            offset_seconds: if BeatRange::same_beat(offset, 0.) {
                0.
            } else {
                offset
            },
            duration_seconds: last - first,
            edits,
        };
        if !result.edits.warp.is_empty() {
            result.retain_edge(-from, -first);
            result.retain_edge(self.output_seconds() - from, self.duration_seconds - first);
        }
        Some(result)
    }
}

//! Inert project references. Only an explicit engine operation checks file metadata.
use crate::{BeatRange, Project};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub path: String,
    /// Optional declared bound, independent of the file's current availability.
    pub duration_seconds: Option<f64>,
    pub line: usize,
}

/// Half-open source interval at native speed, independent of project tempo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    pub source: String,
    pub offset_seconds: f64,
    pub duration_seconds: f64,
}

pub(super) fn no_pattern(line: &usize) -> bool {
    *line == 0
}

impl Region {
    pub fn within(&self, source: &Source) -> bool {
        let end = self.offset_seconds + self.duration_seconds;
        self.source == source.id
            && self.offset_seconds >= 0.
            && end.is_finite()
            && end > self.offset_seconds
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
        let position = |beat: f64| {
            if beat <= start || BeatRange::same_beat(beat, start) {
                0.
            } else if beat >= span.end || BeatRange::same_beat(beat, span.end) {
                self.duration_seconds
            } else {
                project.seconds_at(beat) - project.seconds_at(start)
            }
        };
        let from = position(range.start);
        let to = position(range.end);
        (to > from).then(|| Self {
            source: self.source.clone(),
            offset_seconds: self.offset_seconds + from,
            duration_seconds: to - from,
        })
    }
}

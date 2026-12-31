//! A monotone piecewise-linear map between output and native source distances.
//! Both clocks run forward. Reverse is applied only at the absolute source boundary.
use super::{BeatRange, Region, RegionEdits};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WarpPoint {
    pub id: String,
    /// Output seconds relative to the placement start.
    pub seconds: f64,
    /// Native source seconds travelled from the playback start, even in reverse.
    pub source_seconds: f64,
}

impl RegionEdits {
    pub const MIN_STRETCH: f64 = 1. / 16.;
    pub const MAX_STRETCH: f64 = 16.;

    /// Stretch the existing map uniformly. Gain points and fades use output seconds.
    pub fn stretch(&mut self, ratio: f64) {
        if ratio != self.stretch_ratio {
            for p in &mut self.warp {
                p.seconds *= ratio / self.stretch_ratio;
            }
            self.stretch_ratio = ratio;
        }
    }
}

type Position = (f64, f64);

fn segment((a, b): Position, (x, y): Position) -> Result<(), String> {
    let ratio = (x - a) / (y - b);
    if x <= a || y <= b || BeatRange::same_beat(a, x) || BeatRange::same_beat(b, y) {
        return Err("Warp points must increase in both output and source seconds.".into());
    }
    if !ratio.is_finite()
        || (ratio < RegionEdits::MIN_STRETCH
            && !BeatRange::same_beat(ratio, RegionEdits::MIN_STRETCH))
        || (ratio > RegionEdits::MAX_STRETCH
            && !BeatRange::same_beat(ratio, RegionEdits::MAX_STRETCH))
    {
        return Err("Each warp segment must stretch by a factor between 1/16 and 16.".into());
    }
    Ok(())
}

impl Region {
    pub fn output_seconds(&self) -> f64 {
        self.duration_seconds * self.edits.stretch_ratio
    }

    /// Cutting past the outermost anchor can lose its incoming or outgoing slope.
    /// Materialize a former implicit boundary only if the new map would move it.
    pub(super) fn retain_edge(&mut self, seconds: f64, source_seconds: f64) {
        if BeatRange::same_beat(self.source_distance(seconds), source_seconds) {
            return;
        }
        let points = &mut self.edits.warp;
        let i = points.partition_point(|p| p.seconds < seconds);
        if points[i.saturating_sub(1)..]
            .iter()
            .take(2)
            .any(|p| BeatRange::same_beat(p.seconds, seconds))
        {
            return;
        }
        let ids: HashSet<_> = points.iter().map(|p| p.id.as_str()).collect();
        let id = (1..)
            .map(|n| format!("warp_edge{n}"))
            .find(|id| !ids.contains(id.as_str()))
            .unwrap();
        points.insert(
            i,
            WarpPoint {
                id,
                seconds,
                source_seconds,
            },
        );
    }

    pub fn validate(&self) -> Result<(), String> {
        self.edits.validate()?;
        if self.edits.ara.is_some() {
            self.ara_frames()?;
        }
        let end = (self.output_seconds(), self.duration_seconds);
        if !end.0.is_finite() || end.0 <= 0. {
            return Err("Expected a positive finite media duration.".into());
        }
        let mut ids = HashSet::new();
        let mut previous = None;
        for p in &self.edits.warp {
            if !crate::identifier(&p.id) || !ids.insert(&p.id) {
                return Err("Use distinct warp point IDs within the clip.".into());
            }
            let point = (p.seconds, p.source_seconds);
            if !point.0.is_finite() || !point.1.is_finite() {
                return Err("Use finite warp coordinates.".into());
            }
            if let Some(last) = previous {
                segment(last, point)?;
            }
            // A cut can put an existing point exactly on either implicit endpoint.
            for edge in [(0., 0.), end] {
                if BeatRange::same_beat(point.0, edge.0) && BeatRange::same_beat(point.1, edge.1) {
                    continue;
                }
                if point.0 < edge.0 {
                    segment(point, edge)?;
                } else {
                    segment(edge, point)?;
                }
            }
            previous = Some(point);
        }
        Ok(())
    }

    /// Absolute native source seconds at an output position relative to the clip start.
    pub fn source_at(&self, seconds: f64) -> f64 {
        self.absolute_source(self.source_distance(seconds))
    }

    /// Invert source_at, including source offset and playback direction.
    pub fn local_at(&self, source_seconds: f64) -> f64 {
        let distance = self.distance_from_source(source_seconds);
        if self.edits.warp.is_empty() {
            return distance * self.edits.stretch_ratio;
        }
        self.interpolate(
            distance,
            (self.duration_seconds, self.output_seconds()),
            |p| (p.source_seconds, p.seconds),
        )
    }

    pub fn distance_from_source(&self, absolute: f64) -> f64 {
        // Subtracting a large offset from a short interval can lose precision.
        // Both rounded frame boundaries must invert to the exact placement edges.
        if absolute == self.offset_seconds {
            return if self.edits.reverse {
                self.duration_seconds
            } else {
                0.
            };
        }
        if absolute == self.offset_seconds + self.duration_seconds {
            return if self.edits.reverse {
                0.
            } else {
                self.duration_seconds
            };
        }
        if self.edits.reverse {
            self.offset_seconds + self.duration_seconds - absolute
        } else {
            absolute - self.offset_seconds
        }
    }

    pub(super) fn absolute_source(&self, distance: f64) -> f64 {
        self.offset_seconds
            + if self.edits.reverse {
                self.duration_seconds - distance
            } else {
                distance
            }
    }

    pub(super) fn source_distance(&self, seconds: f64) -> f64 {
        if seconds == self.output_seconds() {
            return self.duration_seconds;
        }
        if self.edits.warp.is_empty() {
            return seconds / self.edits.stretch_ratio;
        }
        self.interpolate(
            seconds,
            (self.output_seconds(), self.duration_seconds),
            |p| (p.seconds, p.source_seconds),
        )
    }

    fn interpolate(
        &self,
        x: f64,
        end: Position,
        coordinates: impl Fn(&WarpPoint) -> Position,
    ) -> f64 {
        if x == 0. {
            return 0.;
        }
        if x == end.0 {
            return end.1;
        }
        let points = &self.edits.warp;
        let i = points.partition_point(|p| coordinates(p).0 < x);
        let origin = (0., 0.);
        let (a, b) = if (0. ..=end.0).contains(&x) {
            // The common path needs one binary search and no allocations.
            let left = points[..i].last().map(&coordinates).filter(|p| p.0 > 0.);
            let right = points[i..]
                .first()
                .map(&coordinates)
                .filter(|p| p.0 < end.0);
            (left.unwrap_or(origin), right.unwrap_or(end))
        } else {
            // Pulling an edge back can traverse hidden points. Beyond the outermost
            // point continue the slope of the final segment in that direction.
            let mut nearby = [origin; 6];
            nearby[1] = end;
            let mut n = 2;
            for p in &points[i.saturating_sub(2)..(i + 2).min(points.len())] {
                let point = coordinates(p);
                if !BeatRange::same_beat(point.0, 0.) && !BeatRange::same_beat(point.0, end.0) {
                    nearby[n] = point;
                    n += 1;
                }
            }
            let knots = &mut nearby[..n];
            knots.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            let j = knots.partition_point(|p| p.0 < x).clamp(1, n - 1);
            (knots[j - 1], knots[j])
        };
        if x == b.0 {
            return b.1;
        }
        a.1 + (x - a.0) * ((b.1 - a.1) / (b.0 - a.0))
    }
}

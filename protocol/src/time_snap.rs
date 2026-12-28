//! Time edits use beats. Only magnetic snapping depends on the view scale.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapMode {
    #[default]
    Grid,
    Relative,
    Magnetic,
    Continuous,
}

impl SnapMode {
    pub const ALL: [Self; 4] = [Self::Grid, Self::Relative, Self::Magnetic, Self::Continuous];

    pub fn effective(self, bypass: bool) -> Self {
        if bypass { Self::Continuous } else { self }
    }
}

/// A view's time grid. The origin is zero for local coordinates, or the
/// placement start for a project-time lane embedded in a local piano roll.
#[derive(Debug, Clone, Copy)]
pub struct TimeSnap {
    pub mode: SnapMode,
    pub step: f64,
    pub origin: f64,
    pub points_per_beat: f64,
}

impl TimeSnap {
    pub const MAGNET_POINTS: f64 = 6.;

    /// Preserve an existing edge's offset in Relative mode. New positions
    /// without a reference use the ruler's origin.
    pub fn at(self, beat: f64, reference: Option<f64>) -> f64 {
        if self.mode == SnapMode::Continuous || self.step <= 0. {
            return beat;
        }
        let origin = if self.mode == SnapMode::Relative {
            reference.unwrap_or(self.origin)
        } else {
            self.origin
        };
        let target = origin + ((beat - origin) / self.step).round() * self.step;
        self.magnet(beat, target)
    }

    /// Also applies to custom curve anchors. Limit the attraction to a
    /// quarter cell so a zoomed-out view still has a free region.
    pub fn magnet(self, beat: f64, target: f64) -> f64 {
        let distance = (beat - target).abs();
        if self.mode == SnapMode::Magnetic
            && (distance > self.step * 0.25
                || distance * self.points_per_beat > Self::MAGNET_POINTS)
        {
            beat
        } else {
            target
        }
    }

    /// Draw from the containing cell on a fixed grid. A click supplies a
    /// default duration, never a lower bound for a freehand drag.
    pub fn draw(self, a: f64, b: f64, limit: f64, click_length: f64) -> (f64, f64) {
        let first = a.min(b);
        let fixed = matches!(self.mode, SnapMode::Grid | SnapMode::Relative) && self.step > 0.;
        let start = if fixed {
            self.origin + ((first - self.origin) / self.step).floor() * self.step
        } else {
            self.at(first, None)
        };
        // Keep the endpoints distinguishable by BeatRange::same_beat.
        let minimum = Self::minimum_span(limit);
        let start = if start >= limit && fixed {
            self.origin + (((limit - self.origin) / self.step).ceil() - 1.) * self.step
        } else {
            start
        }
        .clamp(0., (limit - minimum).max(0.));
        let length = if a == b {
            click_length
        } else {
            self.at(a.max(b), Some(start)) - start
        };
        let minimum = if fixed { self.step } else { minimum };
        (start, length.max(minimum).min(limit - start))
    }

    pub fn minimum_span(limit: f64) -> f64 {
        (16. * f64::EPSILON * limit.max(1.)).min(limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(mode: SnapMode) -> TimeSnap {
        TimeSnap {
            mode,
            step: 0.25,
            origin: 0.,
            points_per_beat: 128.,
        }
    }

    #[test]
    fn existing_edges_preserve_only_the_relative_offset() {
        let reference = Some(1.08);
        assert_eq!(grid(SnapMode::Grid).at(1.32, reference), 1.25);
        assert_eq!(grid(SnapMode::Relative).at(1.32, reference), 1.33);
        assert_eq!(grid(SnapMode::Relative).at(1.32, None), 1.25);
        assert_eq!(grid(SnapMode::Continuous).at(1.32, reference), 1.32);
        let mut local = grid(SnapMode::Grid);
        local.origin = 4.08;
        assert_eq!(local.at(4.32, None), 4.33);
    }

    #[test]
    fn magnetic_distance_tracks_zoom_and_leaves_a_free_region() {
        let mut snap = grid(SnapMode::Magnetic);
        assert_eq!(snap.at(1.04, None), 1.);
        assert_eq!(snap.at(1.05, None), 1.05);
        snap.points_per_beat = 40.;
        assert_eq!(snap.at(1.05, None), 1.);
        assert_eq!(snap.at(1.1, None), 1.1);
    }

    #[test]
    fn draw_uses_both_endpoints_and_clamps_only_to_available_time() {
        let snap = grid(SnapMode::Grid);
        assert_eq!(snap.draw(2.1, 2.95, 4., 1.), (2., 1.));
        assert_eq!(snap.draw(3.8, 3.8, 3.85, 4.), (3.75, 3.85 - 3.75));
        for mode in SnapMode::ALL {
            let free = grid(mode.effective(true));
            let expected = (3.92, 3.96 - 3.92);
            assert_eq!(free.draw(3.92, 3.96, 4., 4.), expected);
            assert_eq!(free.draw(3.96, 3.92, 4., 0.25), expected);
            assert_eq!(free.draw(0., 0.0001, 4., 1.), (0., 0.0001));
            let (start, duration) = free.draw(4., 4., 4., 1.);
            assert!(start < 4. && duration > 0. && start + duration <= 4.);
        }
    }

    #[test]
    fn mode_and_bypass_are_discoverable_in_conditions() {
        let view =
            serde_json::json!({"snap_mode":SnapMode::Relative, "snap":true, "snap_bypassed":false});
        let rule = "snap_mode == relative && snap && !snap_bypassed";
        crate::conditions::validate(rule).unwrap();
        assert!(crate::conditions::evaluate(rule, &view).unwrap());
    }
}

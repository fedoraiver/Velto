//! Project views use absolute beats, including the piano roll and its curves.
//! A standalone preview can also supply a fixed meter with a local origin.
use crate::theme::{CanvasStyle, GridDetail};
use velto_protocol::{BeatRange, Project, time_map::Grouping};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tick {
    Bar(u32),
    Group,
    Accent,
    Beat,
    Division,
}

impl Tick {
    pub fn alpha(self) -> f32 {
        match self {
            Self::Bar(_) => 0.36,
            Self::Group => 0.30,
            Self::Accent => 0.32,
            Self::Beat => 0.22,
            Self::Division => 0.10,
        }
    }
}

pub enum Meter<'a> {
    Project(&'a Project),
    Pattern { origin: f64, beats: f64 },
}

impl Meter<'_> {
    /// Visit visible marks in time order. Keep bar labels even when the grid
    /// is hidden, and never enumerate tiny subdivisions that cannot be seen.
    pub fn ticks(
        &self,
        visible: BeatRange,
        width: f32,
        division: f64,
        style: &CanvasStyle,
        mut visit: impl FnMut(f64, Tick),
    ) {
        if width <= 0. || visible.start >= visible.end {
            return;
        }
        let scale = f64::from(width) / (visible.end - visible.start);
        let spacing = f64::from(style.min_spacing);
        let step = if style.grid == GridDetail::Full
            && division > 0.
            && division < 1.
            && scale * division >= spacing
        {
            division
        } else {
            1.
        };
        let mut bar = match self {
            Self::Project(p) => p.bar_position(visible.start).0,
            Self::Pattern { origin, beats } => ((visible.start - origin) / beats) as u32 + 1,
        };
        let start = |bar: u32| match self {
            Self::Project(p) => p.bar_start(bar),
            Self::Pattern { origin, beats } => origin + beats * f64::from(bar - 1),
        };
        while start(bar) < visible.end {
            let beat = start(bar);
            let length = start(bar + 1) - beat;
            if length <= 0. {
                break;
            }
            let stride = ((spacing / (length * scale)).ceil() as u32)
                .max(1)
                .next_power_of_two();
            let change = matches!(self, Self::Project(p)
                if p.time_map.meters.binary_search_by_key(&bar, |m| m.bar).is_ok());
            if beat >= visible.start && ((bar - 1).is_multiple_of(stride) || change) {
                visit(beat, Tick::Bar(bar));
            }
            if matches!(style.grid, GridDetail::Full | GridDetail::Beats) && scale >= spacing {
                let grouping = match self {
                    Self::Project(p) => Some(p.grouping_at(beat)),
                    Self::Pattern { .. } => None,
                };
                let first = ((visible.start - beat) / step).ceil().max(1.) as usize;
                let last = ((visible.end - beat).min(length) / step).ceil() as usize;
                for i in first..last {
                    let offset = i as f64 * step;
                    let tick = if (offset - offset.round()).abs() < 1e-6 {
                        let index = offset.round() as u32;
                        match grouping {
                            Some(g) if Grouping::starts(g.accent_lengths(), index) => Tick::Accent,
                            Some(g) if Grouping::starts(&g.groups, index) => Tick::Group,
                            _ => Tick::Beat,
                        }
                    } else {
                        Tick::Division
                    };
                    visit(beat + offset, tick);
                }
            }
            let next = bar + stride - (bar - 1) % stride;
            bar = match self {
                Self::Project(p) => {
                    let meters = &p.time_map.meters;
                    meters
                        .get(meters.partition_point(|m| m.bar <= bar))
                        .map_or(next, |m| next.min(m.bar))
                }
                Self::Pattern { .. } => next,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_meter_marks_grid_and_independent_accents_across_a_change() {
        let mut p = crate::arrangement::tests::document().0.project.unwrap();
        p.push_grouped_meter(
            "bridge".into(),
            2,
            (7, 8),
            Grouping {
                groups: vec![2, 2, 3],
                accents: vec![3, 2, 2],
            },
        )
        .unwrap();
        let mut marks = Vec::new();
        Meter::Project(&p).ticks(
            BeatRange {
                start: 3.25,
                end: 11.25,
            },
            640.,
            1.,
            &CanvasStyle::default(),
            |beat, tick| marks.push((beat, tick)),
        );
        assert_eq!(
            marks,
            [
                (4., Tick::Bar(2)),
                (5., Tick::Beat),
                (6., Tick::Group),
                (7., Tick::Accent),
                (8., Tick::Group),
                (9., Tick::Accent),
                (10., Tick::Beat),
                (11., Tick::Bar(3))
            ]
        );
    }

    #[test]
    fn grids_respect_meter_changes_local_origins_and_visible_density() {
        let mut project = crate::arrangement::tests::document().0.project.unwrap();
        project.push_meter("odd".into(), 2, (3, 4)).unwrap();
        let visible = BeatRange {
            start: 3.25,
            end: 8.25,
        };
        let ticks = |meter: Meter<'_>, grid, width| {
            let mut out = vec![];
            let style = CanvasStyle {
                grid,
                ..Default::default()
            };
            meter.ticks(visible, width, 0.25, &style, |x, k| out.push((x, k)));
            out
        };
        let bars = vec![(4., Tick::Bar(2)), (7., Tick::Bar(3))];
        for mode in [GridDetail::Bars, GridDetail::Off] {
            assert_eq!(ticks(Meter::Project(&project), mode, 800.), bars);
        }
        let pattern = Meter::Pattern {
            origin: 3.25,
            beats: 4.,
        };
        assert_eq!(
            ticks(pattern, GridDetail::Bars, 800.),
            [(3.25, Tick::Bar(1)), (7.25, Tick::Bar(2))]
        );
        let full = ticks(Meter::Project(&project), GridDetail::Full, 800.);
        assert_eq!(full.len(), 20);
        assert_eq!(full[0], (3.25, Tick::Division));
        assert_eq!(full[7], (5., Tick::Beat));
        let sparse = ticks(Meter::Project(&project), GridDetail::Full, 70.);
        assert_eq!(
            sparse,
            ticks(Meter::Project(&project), GridDetail::Beats, 800.)
        );
        let mut count = 0;
        Meter::Project(&project).ticks(
            BeatRange {
                start: 0.,
                end: 131072.,
            },
            320.,
            1e-12,
            &CanvasStyle::default(),
            |_, _| count += 1,
        );
        assert!(count <= 48);
    }
}

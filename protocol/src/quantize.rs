//! Pure previews over project beats and native values. The caller supplies a
//! resolved project snapshot and owns permissions, persistent IDs and edits.
use crate::{BeatRange, Project};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_POINTS: usize = 100_000;
pub const MAX_ANCHORS: usize = 2 * MAX_POINTS;
pub const MAX_GROOVE: usize = 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Point {
    /// Unique opaque source identity, at most 128 UTF-8 bytes.
    #[schemars(length(min = 1, max = 128))]
    pub id: String,
    /// Zero-based project beat, including the project end.
    #[schemars(range(min = 0))]
    pub x: f64,
    /// Target-native value, for example dB or signed pitch bend.
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Merge {
    #[default]
    Last,
    Average,
    Minimum,
    Maximum,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Conflict {
    /// In source order, after moving X and before merging or changing Y.
    pub candidates: Vec<Point>,
    /// The last candidate owns the result for every merge policy.
    pub kept_id: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    #[default]
    Linear,
    Hold,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    pub points: Vec<Point>,
    pub conflicts: Vec<Conflict>,
    /// New sample IDs, disjoint from all input IDs. Allocate persistent IDs on commit.
    pub generated_ids: Vec<String>,
    /// None keeps the outgoing shape of each surviving source point.
    pub interpolation: Option<Interpolation>,
}

/// Move existing points. Omit either axis to leave it disabled.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Quantize {
    #[schemars(length(max = MAX_POINTS))]
    pub points: Vec<Point>,
    pub x: Option<X>,
    pub y: Option<Y>,
    #[serde(default)]
    pub merge: Merge,
}

/// Sample the source on a uniform grid inside its endpoints, retaining both.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Resample {
    #[schemars(length(max = MAX_POINTS))]
    pub points: Vec<Point>,
    pub interval: Interval,
    /// Grid origin in the interval's coordinate system.
    #[serde(default)]
    pub offset: f64,
    /// How to read the source between points and connect the resulting samples.
    #[serde(default)]
    pub interpolation: Interpolation,
    #[serde(default)]
    pub merge: Merge,
}

/// Hold each value until the next point without adding grid samples.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Staircase {
    #[schemars(length(max = MAX_POINTS))]
    pub points: Vec<Point>,
    #[serde(default)]
    pub merge: Merge,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    #[default]
    Straight,
    Triplet,
    Dotted,
}

/// Note grids use quarter notes, milliseconds use elapsed project time,
/// and beats follow the active meter denominator.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Interval {
    Note {
        /// Power of two from 1 (whole) through 1024.
        #[schemars(range(min = 1, max = 1024))]
        denominator: u16,
        #[serde(default)]
        modifier: Modifier,
    },
    Milliseconds {
        #[schemars(extend("exclusiveMinimum" = 0))]
        step: f64,
    },
    Beats {
        #[schemars(extend("exclusiveMinimum" = 0))]
        step: f64,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Feel {
    #[default]
    Straight,
    /// Shift odd ticks by this fraction of a step, strictly between -1 and 1.
    Swing {
        #[schemars(extend("exclusiveMinimum" = -1, "exclusiveMaximum" = 1))]
        amount: f64,
    },
    /// Repeating signed fractions of a step. Ticks must stay strictly ordered.
    Groove {
        #[schemars(length(min = 1, max = MAX_GROOVE))]
        offsets: Vec<f64>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Grid {
    Regular {
        interval: Interval,
        #[serde(default)]
        feel: Feel,
    },
    /// Caller-supplied note starts, note ends, markers or any combination.
    Anchors {
        #[schemars(length(min = 1, max = MAX_ANCHORS))]
        beats: Vec<f64>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    #[default]
    Nearest,
    Earlier,
    Later,
}

fn full_strength() -> f64 {
    1.
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct X {
    pub grid: Grid,
    #[serde(default = "full_strength")]
    #[schemars(range(min = 0, max = 1))]
    pub strength: f64,
    /// Shift all targets in quarter notes, milliseconds or project beats (also anchors).
    #[serde(default)]
    pub offset: f64,
    /// Maximum snap distance before applying strength, in the same units as offset.
    #[schemars(range(min = 0))]
    pub threshold: Option<f64>,
    #[serde(default)]
    pub direction: Direction,
    /// Pin the first and last X and prevent interior points from crossing or joining them.
    #[serde(default)]
    pub preserve_endpoints: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Y {
    pub grid: ValueGrid,
    #[serde(default = "full_strength")]
    #[schemars(range(min = 0, max = 1))]
    pub strength: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ValueGrid {
    /// Native steps starting at min, through the last step at or below max.
    Step {
        min: f64,
        max: f64,
        #[schemars(extend("exclusiveMinimum" = 0))]
        step: f64,
    },
    /// Equally spaced native values including both limits.
    Levels {
        min: f64,
        max: f64,
        #[schemars(range(min = 2, max = MAX_POINTS))]
        count: u32,
    },
    /// Explicit native snap targets in any order.
    Allowed {
        #[schemars(length(min = 1, max = MAX_POINTS))]
        values: Vec<f64>,
    },
    /// Signed MIDI values -8192..8191. Supply the available range on each side of zero.
    PitchBend {
        #[schemars(extend("exclusiveMinimum" = 0))]
        range_semitones: f64,
        #[schemars(extend("exclusiveMinimum" = 0))]
        step_semitones: f64,
    },
}

type Checked<T> = Result<T, &'static str>;

fn sorted_points(project: &Project, points: &[Point]) -> Checked<Vec<Point>> {
    if points.len() > MAX_POINTS {
        return Err("A preview accepts at most 100000 points.");
    }
    let mut ids = BTreeSet::new();
    let end = project.beats();
    for p in points {
        if p.id.len() > 128
            || p.id.trim().is_empty()
            || p.id.chars().any(char::is_control)
            || !ids.insert(&p.id)
        {
            return Err(
                "Use distinct, nonempty point IDs up to 128 bytes without control characters.",
            );
        }
        if !(0.0..=end).contains(&p.x) || !p.y.is_finite() {
            return Err("Use project beats within the project and finite native values.");
        }
    }
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x));
    Ok(sorted)
}

fn blend(a: f64, b: f64, t: f64) -> f64 {
    if t == 0. || a == b {
        a
    } else if t == 1. {
        b
    } else if a.is_sign_positive() == b.is_sign_positive() {
        a + (b - a) * t
    } else {
        a * (1. - t) + b * t
    }
}

fn resolve(points: Vec<Point>, merge: Merge, interpolation: Option<Interpolation>) -> Preview {
    let mut preview = Preview {
        points: Vec::with_capacity(points.len()),
        conflicts: Vec::new(),
        generated_ids: Vec::new(),
        interpolation,
    };
    let mut iter = points.into_iter().peekable();
    while let Some(first) = iter.next() {
        let x = first.x;
        let same = |p: &Point| BeatRange::same_beat(x, p.x);
        if !iter.peek().is_some_and(same) {
            preview.points.push(first);
            continue;
        }
        let mut candidates = vec![first];
        while let Some(next) = iter.next_if(same) {
            candidates.push(next);
        }
        let mut result = candidates.last().unwrap().clone();
        // The tolerance is not transitive. Keep the group's comparison beat
        // so its result cannot collide with the next group on a second pass.
        result.x = x;
        result.y = match merge {
            Merge::Last => result.y,
            Merge::Minimum => candidates.iter().map(|p| p.y).fold(result.y, f64::min),
            Merge::Maximum => candidates.iter().map(|p| p.y).fold(result.y, f64::max),
            Merge::Average => candidates
                .iter()
                .enumerate()
                .fold(0., |mean, (i, p)| blend(mean, p.y, 1. / (i + 1) as f64)),
        };
        preview.conflicts.push(Conflict {
            candidates,
            kept_id: result.id.clone(),
        });
        preview.points.push(result);
    }
    preview
}

impl Interval {
    fn position(self, project: &Project, beat: f64) -> f64 {
        match self {
            Self::Note { .. } => project.quarter_at(beat),
            Self::Milliseconds { .. } => project.seconds_at(beat) * 1000.,
            Self::Beats { .. } => beat,
        }
    }

    fn beat(self, project: &Project, position: f64) -> Checked<f64> {
        let beat = match self {
            Self::Note { .. } => project.beat_at_quarter(position),
            Self::Milliseconds { .. } => project.beat_at_seconds(position / 1000.),
            Self::Beats { .. } => position,
        };
        let end = project.beats();
        if BeatRange::same_beat(beat, end) {
            Ok(end)
        } else if (0.0..=end).contains(&beat) {
            Ok(beat)
        } else {
            Err("The time map cannot resolve this grid position.")
        }
    }

    fn step(self, project: &Project, offset: f64) -> Checked<f64> {
        let step = match self {
            Self::Note {
                denominator,
                modifier,
            } => {
                if !denominator.is_power_of_two() || denominator > 1024 {
                    return Err("Use a power-of-two note denominator from 1 through 1024.");
                }
                let factor = match modifier {
                    Modifier::Straight => 1.,
                    Modifier::Triplet => 2. / 3.,
                    Modifier::Dotted => 1.5,
                };
                4. * factor / f64::from(denominator)
            }
            Self::Milliseconds { step } | Self::Beats { step } => step,
        };
        let end = self.position(project, project.beats());
        if !offset.is_finite()
            || !step.is_finite()
            || step <= 0.
            || !end.is_finite()
            || (end + offset.abs()) / step > MAX_INDEX
        {
            return Err("Use a finite grid offset and a positive, resolvable interval.");
        }
        Ok(step)
    }
}

// Leave precision for fractional offsets and BeatRange's relative tolerance.
const MAX_INDEX: f64 = (1_u64 << 46) as f64;

impl Feel {
    fn shift(&self, index: i64) -> f64 {
        match self {
            Self::Straight => 0.,
            Self::Swing { amount } => {
                if index % 2 == 0 {
                    0.
                } else {
                    *amount
                }
            }
            Self::Groove { offsets } => offsets[index.rem_euclid(offsets.len() as i64) as usize],
        }
    }

    fn validate(&self) -> Checked<()> {
        let size = match self {
            Self::Straight => return Ok(()),
            Self::Swing { .. } => 2,
            Self::Groove { offsets } => offsets.len(),
        };
        if !(1..=MAX_GROOVE).contains(&size)
            || (0..size as i64).any(|i| {
                let shift = self.shift(i);
                !shift.is_finite() || shift.abs() >= 1. || shift >= 1. + self.shift(i + 1)
            })
        {
            return Err("Use 1 to 1024 ordered groove offsets strictly between -1 and 1.");
        }
        Ok(())
    }
}

enum Targets<'a> {
    Regular { step: f64, feel: &'a Feel },
    Anchors(Vec<f64>),
}

impl X {
    fn prepare(&self, project: &Project) -> Checked<(Interval, Targets<'_>)> {
        if !(0.0..=1.).contains(&self.strength)
            || !self.offset.is_finite()
            || self.threshold.is_some_and(|t| !t.is_finite() || t < 0.)
        {
            return Err(
                "Use strength from 0 to 1, a finite offset and a nonnegative finite threshold.",
            );
        }
        match &self.grid {
            Grid::Regular { interval, feel } => {
                feel.validate()?;
                let step = interval.step(project, self.offset)?;
                Ok((*interval, Targets::Regular { step, feel }))
            }
            Grid::Anchors { beats } => {
                let end = project.beats();
                if !(1..=MAX_ANCHORS).contains(&beats.len())
                    || beats.iter().any(|x| !(0.0..=end).contains(x))
                {
                    return Err("Supply 1 to 200000 anchor beats within the project.");
                }
                let mut sorted: Vec<_> = beats
                    .iter()
                    .map(|x| x + self.offset)
                    .filter(|x| (0.0..=end).contains(x))
                    .collect();
                sorted.sort_by(f64::total_cmp);
                Ok((Interval::Beats { step: 1. }, Targets::Anchors(sorted)))
            }
        }
    }

    fn apply(
        &self,
        project: &Project,
        points: &mut [Point],
        bounds: Option<BeatRange>,
        snap: Option<crate::time_snap::TimeSnap>,
    ) -> Checked<()> {
        let (interval, targets) = self.prepare(project)?;
        if self.strength == 0. || points.is_empty() {
            return Ok(());
        }
        let start = points[0].x;
        let last = points[points.len() - 1].x;
        let end = interval.position(project, project.beats());
        for p in points.iter_mut() {
            if bounds.is_some_and(|r| BeatRange::same_beat(r.start, p.x)) {
                continue;
            }
            let at = interval.position(project, p.x);
            let eligible = |t: &f64| {
                (0.0..=end).contains(t)
                    && (BeatRange::same_beat(*t, at)
                        || match self.direction {
                            Direction::Nearest => true,
                            Direction::Earlier => *t < at,
                            Direction::Later => *t > at,
                        })
            };
            let target = match &targets {
                Targets::Regular { step, feel } => {
                    // Each tick moves by less than a step. Five candidates cover
                    // both neighbours, independent of project length or density.
                    let base = ((at - self.offset) / step).floor() as i64;
                    closest(
                        at,
                        (base - 2..=base + 2)
                            .map(|i| (i as f64 + feel.shift(i)) * step + self.offset)
                            .filter(eligible),
                    )
                }
                Targets::Anchors(beats) => closest(at, neighbors(beats, at).filter(eligible)),
            };
            let Some(target) = target else { continue };
            if BeatRange::same_beat(target, at)
                || self
                    .threshold
                    .is_some_and(|limit| (target - at).abs() > limit)
            {
                continue;
            }
            if let Some(snap) = snap.filter(|s| s.mode == crate::time_snap::SnapMode::Magnetic)
                && snap.magnet(p.x, interval.beat(project, target)?) == p.x
            {
                continue;
            }
            let beat = interval.beat(project, blend(at, target, self.strength))?;
            let interior = |x| {
                x > start
                    && x < last
                    && !BeatRange::same_beat(x, start)
                    && !BeatRange::same_beat(x, last)
            };
            if !self.preserve_endpoints || (interior(p.x) && interior(beat)) {
                p.x = bounds.map_or(beat, |r| beat.clamp(r.start, r.end));
            }
        }
        // Thresholds can leave a point in place while its neighbour moves past it.
        points.sort_by(|a, b| a.x.total_cmp(&b.x));
        Ok(())
    }
}

fn neighbors(values: &[f64], at: f64) -> impl Iterator<Item = f64> + '_ {
    let i = values.partition_point(|v| *v < at);
    values[i.saturating_sub(1)..(i + 1).min(values.len())]
        .iter()
        .copied()
}

fn closest(at: f64, targets: impl Iterator<Item = f64>) -> Option<f64> {
    targets.min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
}

impl Y {
    fn prepare(&self, points: &[Point]) -> Checked<ValueGrid> {
        if !(0.0..=1.).contains(&self.strength) {
            return Err("Use Y strength from 0 to 1.");
        }
        match self.grid {
            ValueGrid::Step { min, max, .. } | ValueGrid::Levels { min, max, .. } => {
                if min >= max
                    || !(max - min).is_finite()
                    || points.iter().any(|p| !(min..=max).contains(&p.y))
                {
                    return Err("Use increasing finite limits containing all native values.");
                }
                match self.grid {
                    ValueGrid::Step { step, .. }
                        if !step.is_finite()
                            || step <= 0.
                            || (max - min) / step > MAX_INDEX
                            || min + step == min =>
                    {
                        return Err("Use a positive, resolvable native step.");
                    }
                    ValueGrid::Levels { count, .. }
                        if !(2..=MAX_POINTS as u32).contains(&count)
                            || min + (max - min) / f64::from(count - 1) == min =>
                    {
                        return Err("Use 2 to 100000 distinct native levels.");
                    }
                    _ => {}
                }
            }
            ValueGrid::Allowed { ref values } => {
                if !(1..=MAX_POINTS).contains(&values.len())
                    || values.iter().any(|v| !v.is_finite())
                {
                    return Err("Supply 1 to 100000 finite native values.");
                }
                let mut values = values.clone();
                values.sort_by(f64::total_cmp);
                return Ok(ValueGrid::Allowed { values });
            }
            ValueGrid::PitchBend {
                range_semitones: range,
                step_semitones: step,
            } => {
                if !range.is_finite()
                    || range <= 0.
                    || !step.is_finite()
                    || step <= 0.
                    || range / step > MAX_INDEX
                    || points
                        .iter()
                        .any(|p| !(-8192.0..=8191.).contains(&p.y) || p.y.fract() != 0.)
                {
                    return Err(
                        "Supply a positive bend range and step and signed integers from -8192 to 8191.",
                    );
                }
            }
        }
        Ok(self.grid.clone())
    }
}

impl ValueGrid {
    fn snap(&self, value: f64, strength: f64) -> f64 {
        if strength == 0. {
            return value;
        }
        let target = match *self {
            Self::Step { min, max, step } => {
                let index = ((value - min) / step).floor();
                let low = min + index * step;
                let high = min + (index + 1.) * step;
                if (high <= max || BeatRange::same_beat(high, max)) && high - value < value - low {
                    high.min(max)
                } else {
                    low.min(max)
                }
            }
            Self::Levels { min, max, count } => {
                let last = f64::from(count - 1);
                let index = ((value - min) / (max - min) * last - 0.5).ceil();
                blend(min, max, index / last)
            }
            Self::Allowed { ref values } => closest(value, neighbors(values, value)).unwrap(),
            Self::PitchBend {
                range_semitones: range,
                step_semitones: step,
            } => {
                // MIDI has one more negative code. Work in the provided bend
                // range before returning to native units and rounding once.
                let full = if value < 0. { 8192. } else { 8191. };
                let steps = range / step;
                let steps = if (steps - steps.round()).abs() <= steps * f64::EPSILON {
                    steps.round()
                } else {
                    steps
                };
                let index = (value.abs() / full * steps).round().min(steps.floor());
                let target = if index == 0. {
                    0.
                } else {
                    value.signum() * (index / steps) * full
                };
                return blend(value, target, strength).round();
            }
        };
        blend(value, target, strength)
    }
}

impl Quantize {
    /// Preview the chosen axes from the original points on every invocation.
    pub fn preview(&self, project: &Project) -> Checked<Preview> {
        self.preview_with_bounds(project, None, None)
    }

    /// Keep the source origin fixed and clamp moved times to the instance
    /// before resolving collisions and applying the native value grid.
    pub fn preview_in(&self, project: &Project, bounds: BeatRange) -> Checked<Preview> {
        self.preview_live(project, bounds, None)
    }

    /// Gate custom X targets in screen space before applying strength and
    /// merging collisions, including grids measured in milliseconds.
    pub fn preview_live(
        &self,
        project: &Project,
        bounds: BeatRange,
        snap: Option<crate::time_snap::TimeSnap>,
    ) -> Checked<Preview> {
        if !bounds.within(project.beats())
            || self
                .points
                .iter()
                .any(|p| !(bounds.start..=bounds.end).contains(&p.x))
        {
            return Err("Use an instance within the project and points inside its endpoints.");
        }
        self.preview_with_bounds(project, Some(bounds), snap)
    }

    fn preview_with_bounds(
        &self,
        project: &Project,
        bounds: Option<BeatRange>,
        snap: Option<crate::time_snap::TimeSnap>,
    ) -> Checked<Preview> {
        let mut points = sorted_points(project, &self.points)?;
        if let Some(x) = &self.x {
            x.apply(project, &mut points, bounds, snap)?;
        }
        let grid = self.y.as_ref().map(|y| y.prepare(&points)).transpose()?;
        let mut preview = resolve(points, self.merge, None);
        if let (Some(grid), Some(y)) = (grid, &self.y) {
            for p in &mut preview.points {
                p.y = grid.snap(p.y, y.strength);
            }
        }
        Ok(preview)
    }
}

impl Staircase {
    pub fn preview(&self, project: &Project) -> Checked<Preview> {
        Ok(resolve(
            sorted_points(project, &self.points)?,
            self.merge,
            Some(Interpolation::Hold),
        ))
    }
}

impl Resample {
    pub fn preview(&self, project: &Project) -> Checked<Preview> {
        let step = self.interval.step(project, self.offset)?;
        let mut preview = resolve(
            sorted_points(project, &self.points)?,
            self.merge,
            Some(self.interpolation),
        );
        if preview.points.len() < 2 {
            return Ok(preview);
        }
        let source = std::mem::take(&mut preview.points);
        let first = &source[0];
        let last = source.last().unwrap();
        let index = |p: &Point| (self.interval.position(project, p.x) - self.offset) / step;
        let start = index(first).floor() as i64;
        let end = index(last).ceil() as i64;
        const LIMIT: &str = "Resampling would exceed 100000 points. Use a wider interval.";
        if end - start > MAX_POINTS as i64 + 1 {
            return Err(LIMIT);
        }

        let ids: BTreeSet<_> = self.points.iter().map(|p| p.id.as_str()).collect();
        let mut right = 1;
        preview.points.push(first.clone());
        for i in start + 1..end {
            // Evaluate each tick from its absolute index to avoid cumulative drift.
            let position = i as f64 * step + self.offset;
            let x = self.interval.beat(project, position)?;
            if BeatRange::same_beat(x, first.x) || BeatRange::same_beat(x, last.x) {
                continue;
            }
            if preview.points.len() >= MAX_POINTS - 1 {
                return Err(LIMIT);
            }
            while right < source.len()
                && source[right].x < x
                && !BeatRange::same_beat(source[right].x, x)
            {
                right += 1;
            }
            let Some(b) = source.get(right) else {
                return Err("Sample position is outside the source.");
            };
            let a = &source[right - 1];
            let point = if BeatRange::same_beat(b.x, x) {
                b.clone()
            } else {
                let y = match self.interpolation {
                    Interpolation::Linear => blend(a.y, b.y, (x - a.x) / (b.x - a.x)),
                    Interpolation::Hold => a.y,
                };
                let mut id = format!("sample_{:016x}", x.to_bits());
                let mut suffix = 0;
                while ids.contains(id.as_str()) {
                    suffix += 1;
                    id = format!("sample_{:016x}_{suffix}", x.to_bits());
                }
                preview.generated_ids.push(id.clone());
                Point { id, x, y }
            };
            let previous = preview.points.last().unwrap().x;
            if point.x <= previous || BeatRange::same_beat(previous, point.x) || point.x >= last.x {
                return Err("Grid samples must have distinct, increasing project beats.");
            }
            preview.points.push(point);
        }
        preview.points.push(last.clone());
        Ok(preview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time_map::Curve;
    use serde_json::{Value, json};

    fn project() -> Project {
        serde_json::from_value(json!({
            "id":"p", "id_persisted":true, "title":"Preview",
            "tempo":120, "meter":[4,4], "bars":64, "sections":[], "tracks":[]
        }))
        .unwrap()
    }

    fn changing_meter() -> Project {
        let mut project = project();
        project.push_meter("compound".into(), 2, (6, 8)).unwrap();
        project.push_meter("short".into(), 3, (3, 16)).unwrap();
        project
            .push_tempo("rise".into(), 10., 180., Curve::Linear)
            .unwrap();
        project
    }

    fn point(id: &str, x: f64, y: f64) -> Point {
        Point {
            id: id.into(),
            x,
            y,
        }
    }

    fn regular(interval: Value) -> Value {
        json!({"grid":{"kind":"regular", "interval":interval}})
    }

    fn request(points: Vec<Point>, x: Value, y: Value) -> Quantize {
        Quantize {
            points,
            x: serde_json::from_value(x).unwrap(),
            y: serde_json::from_value(y).unwrap(),
            ..Default::default()
        }
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-10, "{a} != {b}");
    }

    #[test]
    fn wire_defaults_and_all_four_axis_combinations_preserve_source_identity() {
        let p = project();
        let mut input = json!({"points":[{"id":"p", "x":1.24, "y":-5.25}]});
        for (x, y) in [(false, false), (true, false), (false, true), (true, true)] {
            if x {
                input["x"] = regular(json!({"kind":"beats","step":0.5}));
            } else {
                input.as_object_mut().unwrap().remove("x");
            }
            if y {
                input["y"] = json!({"grid":{"kind":"step","min":-90,"max":12,"step":1}});
            }
            let q: Quantize = serde_json::from_value(input.clone()).unwrap();
            let result = q.preview(&p).unwrap();
            assert_eq!(
                result.points,
                [point(
                    "p",
                    if x { 1. } else { 1.24 },
                    if y { -5. } else { -5.25 }
                )]
            );
            assert_eq!(q.points, [point("p", 1.24, -5.25)]);
            assert!(result.interpolation.is_none() && result.generated_ids.is_empty());
            let wire = serde_json::to_value(&result).unwrap();
            assert_eq!(serde_json::from_value::<Preview>(wire).unwrap(), result);
        }
        input["x"]["typo"] = json!(true);
        assert!(serde_json::from_value::<Quantize>(input).is_err());
        let schema = serde_json::to_value(schemars::schema_for!(Quantize)).unwrap();
        assert_eq!(schema["properties"]["points"]["maxItems"], MAX_POINTS);
        assert_eq!(schema["additionalProperties"], false);
        for schema in [
            schemars::schema_for!(Resample),
            schemars::schema_for!(Staircase),
            schemars::schema_for!(Preview),
        ] {
            assert!(schema.get("properties").is_some());
        }
    }

    #[test]
    fn note_durations_follow_quarters_across_two_changes_of_denominator() {
        let p = changing_meter();
        let snap = |x, interval| {
            request(vec![point("a", x, 0.)], regular(interval), Value::Null)
                .preview(&p)
                .unwrap()
                .points[0]
                .x
        };
        let quarter = json!({"kind":"note","denominator":4});
        close(snap(3.6, quarter.clone()), 4.);
        close(snap(5.4, quarter.clone()), 6.);
        close(snap(12.5, quarter), 14.);
        close(snap(5.4, json!({"kind":"beats","step":1})), 5.);
        close(
            snap(
                5.4,
                json!({"kind":"note","denominator":8,"modifier":"dotted"}),
            ),
            5.,
        );
        close(
            snap(
                5.4,
                json!({"kind":"note","denominator":4,"modifier":"triplet"}),
            ),
            4. + 4. / 3.,
        );
        close(snap(3.5, json!({"kind":"beats","step":1})), 3.);
    }

    #[test]
    fn elapsed_time_grid_uses_the_ramp_for_threshold_offset_and_strength() {
        let p = changing_meter();
        let mut x = regular(json!({"kind":"milliseconds","step":500}));
        x["offset"] = json!(50);
        x["strength"] = json!(0.5);
        x["threshold"] = json!(110);
        let at = p.beat_at_seconds(2.15);
        let mut q = request(vec![point("a", at, 0.)], x, Value::Null);
        close(p.seconds_at(q.preview(&p).unwrap().points[0].x), 2.1);
        q.x.as_mut().unwrap().threshold = Some(90.);
        assert_eq!(q.preview(&p).unwrap().points, q.points);
    }

    #[test]
    fn swing_and_periodic_groove_shift_grid_ticks_without_accumulating_error() {
        let mut x = regular(json!({"kind":"beats","step":0.5}));
        x["grid"]["feel"] = json!({"kind":"swing","amount":1./3.});
        let q = request(vec![point("a", 0.59, 2.)], x.clone(), Value::Null);
        close(q.preview(&project()).unwrap().points[0].x, 2. / 3.);
        x["grid"]["feel"] = json!({"kind":"groove","offsets":[0,0.2,-0.1]});
        let q = request(
            vec![point("a", 0.59, 2.), point("b", 150.91, 0.)],
            x,
            Value::Null,
        );
        let result = q.preview(&project()).unwrap();
        close(result.points[0].x, 0.6);
        close(result.points[1].x, 150.95);
    }

    #[test]
    fn supplied_note_edges_and_markers_respect_direction_and_pinned_endpoints() {
        let x = json!({"grid":{"kind":"anchors","beats":[3,1,3,2]},"direction":"later"});
        let mut q = request(
            vec![
                point("a", 0.9, 0.),
                point("b", 1.1, 1.),
                point("c", 2.1, 2.),
                point("d", 2.9, 3.),
            ],
            x,
            Value::Null,
        );
        let p = project();
        let later = q.preview(&p).unwrap();
        assert_eq!(
            later.points,
            [point("a", 1., 0.), point("b", 2., 1.), point("d", 3., 3.)]
        );
        q.x.as_mut().unwrap().preserve_endpoints = true;
        let mut expected = q.points.clone();
        expected[1].x = 2.;
        assert_eq!(q.preview(&p).unwrap().points, expected);
        q.x.as_mut().unwrap().direction = Direction::Earlier;
        expected[1].x = 1.;
        expected[2].x = 2.;
        assert_eq!(q.preview(&p).unwrap().points, expected);
        q.x.as_mut().unwrap().offset = -0.1;
        assert_eq!(q.preview(&p).unwrap().points[1], q.points[1]);
    }

    #[test]
    fn native_levels_and_allowed_values_support_partial_strength() {
        let p = project();
        let snap = |y, grid, strength| {
            request(
                vec![point("v", 0., y)],
                Value::Null,
                json!({"grid":grid,"strength":strength}),
            )
            .preview(&p)
            .unwrap()
            .points[0]
                .y
        };
        let levels = json!({"kind":"levels","min":-1,"max":1,"count":5});
        close(snap(-0.25, levels.clone(), 1.), -0.5);
        close(snap(0.9, levels, 0.5), 0.95);
        let allowed = json!({"kind":"allowed","values":[4,-9,1]});
        close(snap(2.5, allowed.clone(), 1.), 1.);
        close(snap(7., allowed, 0.5), 5.5);
        close(
            snap(127., json!({"kind":"step","min":0,"max":127,"step":10}), 1.),
            120.,
        );
    }

    #[test]
    fn signed_bends_use_the_supplied_range_and_round_only_the_native_result() {
        let snap = |y, range, strength| {
            request(
                vec![point("bend", 0., y)],
                Value::Null,
                json!({"grid":{"kind":"pitch_bend","range_semitones":range,"step_semitones":1},
                    "strength":strength}),
            )
            .preview(&project())
            .unwrap()
            .points[0]
                .y
        };
        assert_eq!(snap(-8192., 2., 1.), -8192.);
        assert_eq!(snap(8191., 2., 1.), 8191.);
        assert_eq!(snap(-3000., 2., 1.), -4096.);
        assert_eq!(snap(-3000., 12., 1.), -2731.);
        assert_eq!(snap(3000., 2., 0.5), 3548.);
        assert_eq!(snap(0., 12., 1.), 0.);
        let fractional = ValueGrid::PitchBend {
            range_semitones: 0.3,
            step_semitones: 0.1,
        };
        assert_eq!(fractional.snap(8191., 1.), 8191.);
    }

    #[test]
    fn conflict_preview_keeps_the_last_identity_for_every_reducer_before_y_snaps() {
        let mut q = request(
            vec![
                point("b", 1.1, 10.),
                point("a", 0.9, 1.),
                point("c", 1.2, 4.),
            ],
            regular(json!({"kind":"beats","step":1})),
            Value::Null,
        );
        let p = project();
        for (merge, expected) in [
            (Merge::Last, 4.),
            (Merge::Minimum, 1.),
            (Merge::Maximum, 10.),
            (Merge::Average, 5.),
        ] {
            q.merge = merge;
            let result = q.preview(&p).unwrap();
            assert_eq!(result.points, [point("c", 1., expected)]);
            assert_eq!(
                result.conflicts,
                [Conflict {
                    candidates: vec![point("a", 1., 1.), point("b", 1., 10.), point("c", 1., 4.)],
                    kept_id: "c".into()
                }]
            );
        }
        q.y = Some(Y {
            grid: ValueGrid::Allowed {
                values: vec![0., 6.],
            },
            strength: 1.,
        });
        assert_eq!(q.preview(&p).unwrap().points, [point("c", 1., 6.)]);
    }

    #[test]
    fn tolerant_beat_groups_remain_distinct_on_a_second_preview() {
        let p = project();
        let gap = 6. * f64::EPSILON;
        let mut q = Quantize {
            points: vec![
                point("a", 1., 1.),
                point("b", 1. + gap, 2.),
                point("c", 1. + 2. * gap, 3.),
            ],
            ..Default::default()
        };
        let first = q.preview(&p).unwrap();
        assert_eq!(first.points, [point("b", 1., 2.), q.points[2].clone()]);
        q.points = first.points;
        let second = q.preview(&p).unwrap();
        assert!(second.conflicts.is_empty());
        assert_eq!(second.points, q.points);
    }

    #[test]
    fn resampling_reuses_existing_ids_and_marks_only_new_samples() {
        let p = project();
        let points = vec![
            point("a", 0.25, 0.5),
            point("sample_3ff0000000000000", 0.5, 1.),
            point("b", 2., 4.),
            point("c", 3.25, 6.5),
        ];
        let mut grid = Resample {
            points: points.clone(),
            interval: Interval::Beats { step: 1. },
            offset: 0.,
            interpolation: Interpolation::Linear,
            merge: Merge::Last,
        };
        let result = grid.preview(&p).unwrap();
        assert_eq!(
            result.generated_ids,
            ["sample_3ff0000000000000_1", "sample_4008000000000000"]
        );
        assert_eq!(
            result.points,
            [
                points[0].clone(),
                point(&result.generated_ids[0], 1., 2.),
                points[2].clone(),
                point(&result.generated_ids[1], 3., 6.),
                points[3].clone()
            ]
        );
        assert_eq!(result, grid.preview(&p).unwrap());
        grid.interpolation = Interpolation::Hold;
        let held = grid.preview(&p).unwrap();
        assert_eq!(held.points[1].y, 1.);
        assert_eq!(held.points[3].y, 4.);
        let stairs = Staircase {
            points: points.clone(),
            merge: Merge::Last,
        }
        .preview(&p)
        .unwrap();
        assert_eq!(stairs.points, points);
        assert_eq!(stairs.interpolation, Some(Interpolation::Hold));
        assert!(stairs.generated_ids.is_empty());
    }

    #[test]
    fn fixed_sampling_crosses_meter_changes_and_uses_absolute_time() {
        let p = changing_meter();
        let mut grid: Resample = serde_json::from_value(json!({
            "points":[{"id":"a","x":3,"y":3},{"id":"b","x":14,"y":14}],
            "interval":{"kind":"note","denominator":4}
        }))
        .unwrap();
        let result = grid.preview(&p).unwrap();
        assert_eq!(
            result.points.iter().map(|p| p.x).collect::<Vec<_>>(),
            [3., 4., 6., 8., 10., 14.]
        );
        grid.interval = Interval::Milliseconds { step: 100. };
        grid.offset = 25.;
        let result = grid.preview(&p).unwrap();
        let interior = &result.points[1..result.points.len() - 1];
        assert!(interior.len() > 10);
        for sample in interior {
            let tick = (p.seconds_at(sample.x) * 1000. - 25.) / 100.;
            close(tick, tick.round());
            close(sample.x, sample.y);
        }
    }

    #[test]
    fn invalid_ids_coordinates_ranges_grids_and_unresolvable_ticks_fail() {
        let p = project();
        for points in [
            vec![point("a", 1., 0.), point("a", 2., 1.)],
            vec![point(" ", 1., 0.)],
            vec![point(&"x".repeat(129), 1., 0.)],
            vec![point("x", f64::NAN, 0.)],
            vec![point("x", p.beats() + 1., 0.)],
            vec![point("x", 1., f64::INFINITY)],
        ] {
            assert!(
                request(points, Value::Null, Value::Null)
                    .preview(&p)
                    .is_err()
            );
        }
        for x in [
            regular(json!({"kind":"note","denominator":3})),
            regular(json!({"kind":"beats","step":0})),
            regular(json!({"kind":"milliseconds","step":1e-100})),
            json!({"grid":{"kind":"anchors","beats":[-1]}}),
            json!({"grid":{"kind":"anchors","beats":[]}}),
            json!({"grid":{"kind":"anchors","beats":[1]},"strength":1.1}),
            json!({"grid":{"kind":"anchors","beats":[1]},"threshold":-1}),
            json!({"grid":{"kind":"regular","interval":{"kind":"beats","step":1},
                "feel":{"kind":"groove","offsets":[0.8,-0.5]}}}),
        ] {
            assert!(request(vec![], x, Value::Null).preview(&p).is_err());
        }
        for grid in [
            json!({"kind":"levels","min":0,"max":1,"count":1}),
            json!({"kind":"step","min":1,"max":2,"step":0}),
            json!({"kind":"allowed","values":[]}),
            json!({"kind":"pitch_bend","range_semitones":0,"step_semitones":1}),
            json!({"kind":"pitch_bend","range_semitones":2,"step_semitones":1}),
        ] {
            assert!(
                request(vec![point("a", 1., 0.5)], Value::Null, json!({"grid":grid}))
                    .preview(&p)
                    .is_err()
            );
        }
        assert!(
            serde_json::from_value::<ValueGrid>(json!({"kind":"pitch_bend",
            "step_semitones":1}))
            .is_err()
        );
        assert!(
            Feel::Groove {
                offsets: vec![0.; MAX_GROOVE + 1]
            }
            .validate()
            .is_err()
        );
        assert!(Feel::Swing { amount: f64::NAN }.validate().is_err());
    }

    #[test]
    fn long_curves_are_deterministic_and_excess_input_or_output_fails_atomically() {
        let p = project();
        let points = (0..MAX_POINTS)
            .map(|i| point(&format!("p{i}"), i as f64 / 1000., i as f64))
            .collect();
        let mut q = request(
            points,
            regular(json!({"kind":"beats","step":0.00001})),
            Value::Null,
        );
        let preview = q.preview(&p).unwrap();
        assert_eq!(preview.points.len(), MAX_POINTS);
        assert!(preview.conflicts.is_empty());
        assert_eq!(preview, q.preview(&p).unwrap());
        q.points.push(point("extra", 100., 0.));
        assert!(q.preview(&p).is_err());
        let mut grid = Resample {
            points: vec![point("start", 0., 0.), point("end", 99.999, 1.)],
            interval: Interval::Beats { step: 0.001 },
            offset: 0.,
            interpolation: Interpolation::Linear,
            merge: Merge::Last,
        };
        assert_eq!(grid.preview(&p).unwrap().points.len(), MAX_POINTS);
        grid.points[1].x = 100.;
        assert!(grid.preview(&p).is_err());
        grid.interval = Interval::Beats { step: 1e-8 };
        assert!(grid.preview(&p).is_err());
    }
}

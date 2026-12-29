//! A project beat is one denominator unit of the active meter. Quarter notes
//! give tempo ramps a continuous coordinate even across denominator changes.
use crate::{BeatRange, Project};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimeMap {
    #[serde(default)]
    pub initial_grouping: Grouping,
    pub meters: Vec<MeterPoint>,
    pub tempos: Vec<TempoPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeterPoint {
    pub id: String,
    pub bar: u32,
    pub meter: (u32, u32),
    #[serde(flatten)]
    pub grouping: Grouping,
    pub beat: f64,
    pub quarter: f64,
}

/// Lengths in denominator beats. An empty accent override follows the grid.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grouping {
    pub groups: Vec<u8>,
    pub accents: Vec<u8>,
}

impl Grouping {
    pub fn parse_lengths(value: &str) -> Result<Vec<u8>, String> {
        if value.split('+').count() > 32 {
            return Err("Use at most 32 groups per bar.".into());
        }
        value
            .split('+')
            .map(|part| {
                part.trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|v| (1..=32).contains(v))
                    .ok_or_else(|| "Use positive group lengths such as 2+2+3.".into())
            })
            .collect()
    }

    pub fn lengths(values: &[u8]) -> String {
        values
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join("+")
    }

    pub fn validate(&self, numerator: u32) -> Result<(), String> {
        for lengths in [&self.groups, &self.accents] {
            if !lengths.is_empty()
                && (lengths.len() > 32
                    || lengths.contains(&0)
                    || lengths.iter().copied().map(u32::from).sum::<u32>() != numerator)
            {
                return Err(format!(
                    "Beat and accent groups must use positive lengths adding up to {numerator}."
                ));
            }
        }
        Ok(())
    }

    pub fn accent_lengths(&self) -> &[u8] {
        if self.accents.is_empty() {
            &self.groups
        } else {
            &self.accents
        }
    }

    /// The downbeat is always a boundary, including in an ungrouped meter.
    pub fn starts(lengths: &[u8], offset: u32) -> bool {
        let mut start = 0;
        for &length in lengths {
            if start >= offset {
                break;
            }
            start += u32::from(length);
        }
        start == offset
    }
}

impl std::fmt::Display for Grouping {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (name, lengths) in [("groups", &self.groups), ("accents", &self.accents)] {
            if !lengths.is_empty() {
                write!(f, " {name} {}", Self::lengths(lengths))?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Curve {
    Step,
    Linear,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TempoPoint {
    pub id: String,
    pub beat: f64,
    pub tempo: f64,
    /// Incoming curve from the preceding point, or the header at beat zero.
    pub curve: Curve,
    pub quarter: f64,
    pub seconds: f64,
}

/// A single tempo segment, anchored in absolute seconds and quarter notes.
/// Keep this numeric so a worker can use it without the rest of the project.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Ramp {
    quarter: f64,
    seconds: f64,
    tempo: f64,
    slope: f64,
}

impl Ramp {
    pub fn is_valid(&self) -> bool {
        self.quarter.is_finite()
            && self.quarter >= 0.
            && self.seconds.is_finite()
            && self.seconds >= 0.
            && (20. ..=400.).contains(&self.tempo)
            && self.slope.is_finite()
    }

    pub fn tempo_at_quarter(&self, quarter: f64) -> f64 {
        self.tempo + self.slope * (quarter - self.quarter)
    }

    /// For frames strictly inside the same tempo and meter segment. Snap
    /// whole denominator beats at their rounded onsets just like beat_at_frame.
    pub fn quarter_at_frame(&self, frame: u64, rate: f64, bar: f64, denominator: u32) -> f64 {
        let quarter = self.quarter_at(frame as f64 / rate);
        let unit = 4. / f64::from(denominator);
        let grid = bar + ((quarter - bar) / unit).round() * unit;
        // Only probe the forward integral within one frame at maximum BPM.
        // Most automation offsets are nowhere near a beat boundary.
        if grid >= self.quarter
            && (grid - quarter).abs() <= 400. / (60. * rate)
            && (self.seconds_at(grid) * rate).round() == frame as f64
        {
            grid
        } else {
            quarter
        }
    }

    // Integrate 60 / BPM over quarter notes. ln_1p and exp_m1 keep very
    // shallow ramps accurate without approximating them by a staircase.
    fn seconds_at(&self, quarter: f64) -> f64 {
        let distance = quarter - self.quarter;
        self.seconds
            + if self.slope == 0. {
                distance * (60. / self.tempo)
            } else {
                (distance * self.slope / self.tempo).ln_1p() * 60. / self.slope
            }
    }

    fn quarter_at(&self, seconds: f64) -> f64 {
        let elapsed = seconds - self.seconds;
        self.quarter
            + if self.slope == 0. {
                elapsed / (60. / self.tempo)
            } else {
                (elapsed * self.slope / 60.).exp_m1() * self.tempo / self.slope
            }
    }
}

impl Project {
    /// Append in bar order before resolving any tempo point or placement.
    pub fn push_meter(&mut self, id: String, bar: u32, meter: (u32, u32)) -> Result<(), String> {
        self.push_grouped_meter(id, bar, meter, Grouping::default())
    }

    pub fn push_grouped_meter(
        &mut self,
        id: String,
        bar: u32,
        meter: (u32, u32),
        grouping: Grouping,
    ) -> Result<(), String> {
        if !self.time_map.tempos.is_empty() {
            return Err("Resolve all meter changes before adding tempo points.".into());
        }
        if !(2..=self.bars).contains(&bar)
            || self.time_map.meters.last().is_some_and(|m| m.bar >= bar)
        {
            return Err("Use one meter change per bar, after bar 1 and within the project.".into());
        }
        if !(1..=32).contains(&meter.0) || !matches!(meter.1, 1 | 2 | 4 | 8 | 16) {
            return Err(
                "Use a numerator from 1 to 32 and a denominator of 1, 2, 4, 8 or 16.".into(),
            );
        }
        grouping.validate(meter.0)?;
        let beat = self.bar_start(bar);
        let quarter = self.quarter_at(beat);
        self.time_map.meters.push(MeterPoint {
            id,
            bar,
            meter,
            grouping,
            beat,
            quarter,
        });
        Ok(())
    }

    /// Append in beat order. Only the control thread builds the prefix sums.
    pub fn push_tempo(
        &mut self,
        id: String,
        beat: f64,
        tempo: f64,
        curve: Curve,
    ) -> Result<(), String> {
        let prev = self.time_map.tempos.last().map_or(0., |p| p.beat);
        if !(beat > prev && beat <= self.beats()) || BeatRange::same_beat(beat, prev) {
            return Err(
                "Use distinct tempo positions after beat zero through the project end.".into(),
            );
        }
        if !(20. ..=400.).contains(&tempo) {
            return Err("Tempo must be between 20 and 400 BPM.".into());
        }
        let quarter = self.quarter_at(beat);
        let mut point = TempoPoint {
            id,
            beat,
            tempo,
            curve,
            quarter,
            seconds: 0.,
        };
        let ramp = self.ramp(self.time_map.tempos.last(), Some(&point));
        point.seconds = ramp.seconds_at(quarter);
        if !point.seconds.is_finite() || point.seconds <= ramp.seconds {
            return Err("Tempo positions are too close to resolve.".into());
        }
        self.time_map.tempos.push(point);
        Ok(())
    }

    /// One-based bar to zero-based beat. Bar bars + 1 marks the project end.
    pub fn bar_start(&self, bar: u32) -> f64 {
        let points = &self.time_map.meters;
        let i = points.partition_point(|m| m.bar <= bar);
        let (first, beat, meter) = points[..i]
            .last()
            .map_or((1, 0., self.meter), |m| (m.bar, m.beat, m.meter));
        beat + f64::from(bar.saturating_sub(first)) * f64::from(meter.0)
    }

    fn meter_point(&self, beat: f64) -> Option<&MeterPoint> {
        let points = &self.time_map.meters;
        points[..points.partition_point(|m| m.beat <= beat)].last()
    }

    pub fn meter_at(&self, beat: f64) -> (u32, u32) {
        self.meter_point(beat).map_or(self.meter, |m| m.meter)
    }

    pub fn grouping_at(&self, beat: f64) -> &Grouping {
        self.meter_point(beat)
            .map_or(&self.time_map.initial_grouping, |m| &m.grouping)
    }

    /// Return one-based bar and beat within that bar.
    pub fn bar_position(&self, beat: f64) -> (u32, f64) {
        let (first, start, meter) = self
            .meter_point(beat)
            .map_or((1, 0., self.meter), |m| (m.bar, m.beat, m.meter));
        let offset = beat - start;
        let width = f64::from(meter.0);
        (first + (offset / width).floor() as u32, 1. + offset % width)
    }

    pub fn position_beat(&self, bar: u32, beat_in_bar: f64) -> Result<f64, String> {
        if bar == self.bars + 1 && beat_in_bar == 1. {
            return Ok(self.beats());
        }
        if !(1..=self.bars).contains(&bar) {
            return Err(format!("Bar number must be between 1 and {}.", self.bars));
        }
        let start = self.bar_start(bar);
        let limit = self.meter_at(start).0 + 1;
        let beat = start + (beat_in_bar - 1.);
        if !(1. ..f64::from(limit)).contains(&beat_in_bar) || beat >= self.bar_start(bar + 1) {
            return Err(format!(
                "Beat in bar {bar} must be at least 1 and less than {limit}."
            ));
        }
        Ok(beat)
    }

    pub fn quarter_at(&self, beat: f64) -> f64 {
        let (start, quarter, meter) = self
            .meter_point(beat)
            .map_or((0., 0., self.meter), |m| (m.beat, m.quarter, m.meter));
        quarter + (beat - start) * 4. / f64::from(meter.1)
    }

    pub fn beat_at_quarter(&self, quarter: f64) -> f64 {
        let points = &self.time_map.meters;
        let i = points.partition_point(|m| m.quarter <= quarter);
        if let Some(next) = points.get(i)
            && BeatRange::same_beat(quarter, next.quarter)
        {
            return next.beat;
        }
        let (start, offset, meter) = points[..i]
            .last()
            .map_or((0., 0., self.meter), |m| (m.beat, m.quarter, m.meter));
        start + (quarter - offset) * f64::from(meter.1) / 4.
    }

    fn ramp(&self, from: Option<&TempoPoint>, to: Option<&TempoPoint>) -> Ramp {
        let (quarter, seconds, tempo) =
            from.map_or((0., 0., self.tempo), |p| (p.quarter, p.seconds, p.tempo));
        let slope = match to {
            Some(p) if p.curve == Curve::Linear => (p.tempo - tempo) / (p.quarter - quarter),
            _ => 0.,
        };
        Ramp {
            quarter,
            seconds,
            tempo,
            slope,
        }
    }

    fn segment(&self, i: usize) -> Ramp {
        let points = &self.time_map.tempos;
        self.ramp(points[..i].last(), points.get(i))
    }

    /// Select the last tempo point already active at this rounded boundary.
    pub fn ramp_at_frame(&self, frame: u64, sample_rate: f64) -> Ramp {
        self.segment(self.tempos_through_frame(frame, sample_rate))
    }

    fn tempos_through_frame(&self, frame: u64, sample_rate: f64) -> usize {
        self.time_map
            .tempos
            .partition_point(|p| (p.seconds * sample_rate).round() as u64 <= frame)
    }

    pub fn tempo_at(&self, beat: f64) -> f64 {
        let ramp = self.segment(self.time_map.tempos.partition_point(|p| p.beat <= beat));
        ramp.tempo_at_quarter(self.quarter_at(beat))
    }

    pub fn seconds_at(&self, beat: f64) -> f64 {
        self.segment(self.time_map.tempos.partition_point(|p| p.beat <= beat))
            .seconds_at(self.quarter_at(beat))
    }

    pub fn beat_at_seconds(&self, seconds: f64) -> f64 {
        let ramp = self.segment(
            self.time_map
                .tempos
                .partition_point(|p| p.seconds <= seconds),
        );
        let beat = self.beat_at_quarter(ramp.quarter_at(seconds));
        if BeatRange::same_beat(beat, beat.round()) {
            beat.round()
        } else {
            beat
        }
    }

    /// Round each absolute boundary once. Never accumulate rounded intervals.
    pub fn frame_at(&self, beat: f64, sample_rate: f64) -> u64 {
        (self.seconds_at(beat) * sample_rate).round() as u64
    }

    pub fn beat_at_frame(&self, frame: u64, sample_rate: f64) -> f64 {
        if frame == 0 {
            return 0.;
        }
        if frame == self.frame_at(self.beats(), sample_rate) {
            return self.beats();
        }
        // A rounded onset can be a fraction of a sample before the exact
        // boundary. Report the new tempo/meter on the frame that starts it.
        let beat = self.beat_at_seconds(frame as f64 / sample_rate);
        let whole = beat.round();
        let on_grid = self.frame_at(whole, sample_rate) == frame;
        let points = &self.time_map.tempos;
        let tick = |p: &TempoPoint| (p.seconds * sample_rate).round() as u64;
        let next = self.tempos_through_frame(frame, sample_rate);
        if let Some(point) = points[..next].last()
            && tick(point) == frame
            && (!on_grid || point.beat > whole)
        {
            return point.beat;
        }
        if on_grid { whole } else { beat }
    }
}

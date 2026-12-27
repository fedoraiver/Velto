//! A project beat is one denominator unit of the active meter. Quarter notes
//! give tempo ramps a continuous coordinate even across denominator changes.
use crate::{BeatRange, Project};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TimeMap {
    pub meters: Vec<MeterPoint>,
    pub tempos: Vec<TempoPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeterPoint {
    pub id: String,
    pub bar: u32,
    pub meter: (u32, u32),
    pub beat: f64,
    pub quarter: f64,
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

struct Ramp {
    quarter: f64,
    seconds: f64,
    tempo: f64,
    slope: f64,
}

impl Ramp {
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
        let beat = self.bar_start(bar);
        let quarter = self.quarter_at(beat);
        self.time_map.meters.push(MeterPoint {
            id,
            bar,
            meter,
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

    pub fn tempo_at(&self, beat: f64) -> f64 {
        let ramp = self.segment(self.time_map.tempos.partition_point(|p| p.beat <= beat));
        ramp.tempo + ramp.slope * (self.quarter_at(beat) - ramp.quarter)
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
        let next = points.partition_point(|p| tick(p) <= frame);
        if let Some(point) = points[..next].last()
            && tick(point) == frame
            && (!on_grid || point.beat > whole)
        {
            return point.beat;
        }
        if on_grid { whole } else { beat }
    }
}

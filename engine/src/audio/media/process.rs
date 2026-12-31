//! Non-real-time placement processing. Shared curves are indexed by the
//! permanent clip UID, including after moving a clip to another track.
use super::{Stereo, storage::Reader};
use crate::model::{
    Clip, Project,
    curves::PreparedLane,
    media::{ClipParameter, FadeShape, Region, Source},
};
use std::collections::BTreeMap;

#[cfg(test)]
mod source_rate;

#[derive(Debug, PartialEq)]
enum Taps {
    Exact(usize),
    // Left index and the weight of its immediate successor.
    Between(usize, f64),
}

fn interpolate(a: f32, b: f32, weight: f64) -> f32 {
    (f64::from(a) * (1. - weight) + f64::from(b) * weight) as f32
}

impl Taps {
    fn read(self, reader: &mut Reader<'_>) -> Result<Stereo, String> {
        match self {
            Self::Exact(index) => reader.frame(index),
            Self::Between(left, weight) => {
                let a = reader.frame(left)?;
                let b = reader.frame(left + 1)?;
                Ok(std::array::from_fn(|i| interpolate(a[i], b[i], weight)))
            }
        }
    }
}

struct SourceClock {
    first: i64,
    last: i64,
    native: u64,
    rate: f64,
    scale: Option<u64>,
    start_phase: f64,
    end_phase: f64,
}

impl SourceClock {
    fn new(region: &Region, source: &Source, rate: f64) -> Result<Self, String> {
        let bounds = region
            .frame_range(source)
            .ok_or("Invalid media interval.")?;
        let native = source.sample_rate.unwrap();
        // Frame edits store frames / rate in seconds. Keep those edges exact,
        // but retain sub-frame edits relative to each rounded absolute edge.
        let residual = |seconds: f64, frames: u64| {
            if seconds == frames as f64 / f64::from(native) {
                0.
            } else {
                seconds.mul_add(f64::from(native), -(frames as f64))
            }
        };
        let start_phase = residual(region.offset_seconds, bounds.start);
        let end_phase = start_phase + residual(region.duration_seconds, bounds.end - bounds.start);
        // Leave stretch and Warp coordinates to the region's own time map.
        let scale = (region.edits.warp.is_empty()
            && region.edits.stretch_ratio == 1.
            && rate > 0.
            && rate == f64::from(rate as u32))
        .then(|| 2 * u64::from(rate as u32));
        Ok(Self {
            first: bounds.start as i64,
            last: (bounds.end - 1) as i64,
            native: u64::from(native),
            rate,
            scale,
            start_phase,
            end_phase,
        })
    }

    fn taps(&self, map: &Region, at: u64) -> Taps {
        let (base, phase) = if let Some(scale) = self.scale {
            // Split (at + 1/2) * native / rate before adding the cut offset.
            // Every page and export starts from the same clip-relative index.
            let center = at
                .saturating_mul(2 * self.native)
                .saturating_add(self.native);
            let whole = (center / scale).min((self.last - self.first + 1) as u64) as i64;
            let delta = ((center % scale) as f64 - self.rate) / scale as f64;
            if map.edits.reverse {
                (self.last - whole, self.end_phase - delta)
            } else {
                (self.first + whole, self.start_phase + delta)
            }
        } else {
            let center = ((at as f64 + 0.5) / self.rate).min(map.output_seconds());
            (0, map.source_at(center) * self.native as f64 - 0.5)
        };
        let shift = phase.floor();
        let left = base + shift as i64;
        if left < self.first {
            Taps::Exact(self.first as usize)
        } else if left >= self.last {
            Taps::Exact(self.last as usize)
        } else if phase == shift {
            Taps::Exact(left as usize)
        } else {
            Taps::Between(left as usize, phase - shift)
        }
    }
}

pub(super) struct Automation<'a> {
    project: &'a Project,
    lanes: BTreeMap<&'a str, PreparedLane<'a>>,
}

fn sample(lane: Option<&PreparedLane<'_>>, beat: f64) -> Option<f64> {
    lane?.at(beat)
}

fn fade(time: f64, length: f64, shape: FadeShape) -> f64 {
    if length <= 0. || time >= length {
        return 1.;
    }
    let x = (time / length).max(0.);
    match shape {
        FadeShape::Linear => x,
        FadeShape::EqualPower => (x * std::f64::consts::FRAC_PI_2).sin(),
        FadeShape::SCurve => x * x * (3. - 2. * x),
    }
}

fn shape(value: Option<f64>, default: FadeShape) -> FadeShape {
    value
        .and_then(|v| FadeShape::ALL.get(v as usize))
        .copied()
        .unwrap_or(default)
}

impl<'a> Automation<'a> {
    pub(super) fn new(project: &'a Project) -> Result<Self, String> {
        let mut lanes = project.curves.prepare_lanes()?;
        lanes.retain(|address, _| ClipParameter::parse(address).is_some());
        Ok(Self { project, lanes })
    }

    pub(super) fn mix(
        &self,
        clip: &Clip,
        region: &Region,
        reader: Option<&mut Reader<'_>>,
        rate: f64,
        offset: u64,
        out: &mut [Stereo],
        check: &impl Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        use ClipParameter::*;
        let lane = |parameter: ClipParameter| self.lanes.get(parameter.address(&clip.uid).as_str());
        let (gain, direction) = (lane(Gain), lane(Reverse));
        let (fade_in, fade_out) = (lane(FadeIn), lane(FadeOut));
        let (shape_in, shape_out) = (lane(FadeInShape), lane(FadeOutShape));
        let automated = [gain, direction, fade_in, fade_out, shape_in, shape_out]
            .iter()
            .any(|a| a.is_some());
        let start = self.project.seconds_at(clip.start);
        let duration = region.output_seconds();
        let beat_at = |t: f64| {
            if automated {
                self.project.beat_at_seconds(start + t.min(duration))
            } else {
                clip.start
            }
        };
        let edits = &region.edits;
        let base = 10f64.powf(edits.gain_db / 20.);
        // An ARA renderer supplies the samples. Prepare the identical gain
        // envelope on unity without reading or resampling the original.
        let mut source = match reader {
            Some(reader) => Some((
                SourceClock::new(region, &reader.source.native, rate)?,
                reader,
            )),
            None => None,
        };
        // Discrete direction changes select between two complete time maps.
        // Never reflect an already reversed absolute source coordinate.
        let alternate = direction.map(|_| {
            let mut flipped = region.clone();
            flipped.edits.reverse = !edits.reverse;
            flipped
        });
        for (i, frame) in out.iter_mut().enumerate() {
            if i % 4096 == 0 {
                check()?;
            }
            let at = offset + i as u64;
            let time = (at as f64 / rate).min(duration);
            let beat = beat_at(time);
            let map = match sample(direction, beat) {
                Some(value) if (value != 0.) != edits.reverse => alternate.as_ref().unwrap(),
                _ => region,
            };
            let input = match &mut source {
                Some((clock, reader)) => clock.taps(map, at).read(reader)?,
                None => [1.; 2],
            };
            let linear = match sample(gain, beat) {
                Some(db) => 10f64.powf(db / 20.),
                None if edits.envelope.is_empty() => base,
                None => 10f64.powf(edits.gain_at(time) / 20.),
            };
            let level = linear
                * fade(
                    time,
                    sample(fade_in, beat).unwrap_or(edits.fade_in_seconds),
                    shape(sample(shape_in, beat), edits.fade_in_shape),
                )
                * fade(
                    duration - time,
                    sample(fade_out, beat).unwrap_or(edits.fade_out_seconds),
                    shape(sample(shape_out, beat), edits.fade_out_shape),
                );
            for channel in 0..2 {
                frame[channel] += input[channel] * level as f32;
            }
        }
        Ok(())
    }
}

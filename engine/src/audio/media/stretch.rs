//! Waveform-similarity overlap-add on the plan builder or page producer.
//! The time map places grain centers. Only pitch controls the rate at which
//! each grain traverses its source, including during a pitch bend.
use super::{
    Stereo,
    process::{SourceClock, interpolate},
    storage::Reader,
};
use crate::model::{BeatRange, media::Region};
use std::ops::Range;

mod alignment;

#[cfg(test)]
mod tests;

pub(super) fn needed(region: &Region, pitch_lane: bool) -> bool {
    let edits = &region.edits;
    pitch_lane
        || edits.pitch_semitones != 0.
        || !BeatRange::same_beat(edits.stretch_ratio, 1.)
        || edits.warp.iter().any(|p| {
            p.seconds > 0.
                && p.seconds < region.output_seconds()
                && !BeatRange::same_beat(p.seconds, p.source_seconds)
        })
}

// Bound the alignment history reconstructed by a late seek or partial export.
// These boundaries are relative to the placement, independent of page sizes.
const RESET_HOPS: u64 = 16;

pub(super) struct Voice<'a> {
    clock: &'a SourceClock,
    region: &'a Region,
    hop: u64,
    length: u64,
    native_length: f64,
    span: Range<u64>,
    // Native distance at the end of the current overlap, including alignment.
    anchor: f64,
    phase: Vec<f64>,
    output: Vec<Stereo>,
    alignment: alignment::Search,
}

impl<'a> Voice<'a> {
    pub(super) fn new(clock: &'a SourceClock, region: &'a Region) -> Self {
        // A nominal 40 ms window with 50% overlap. Shorten grains for short
        // cuts. Scratch never scales with clip length.
        let seconds = 0.020_f64.min(region.duration_seconds * 0.5);
        let hop = (seconds * clock.rate).round().clamp(1., 4096.) as u64;
        Self {
            clock,
            region,
            hop,
            length: (region.output_seconds() * clock.rate).ceil().max(1.) as u64,
            native_length: region.duration_seconds * clock.native as f64,
            span: 0..0,
            anchor: 0.,
            phase: Vec::with_capacity(hop as usize),
            output: Vec::with_capacity(hop as usize),
            alignment: Default::default(),
        }
    }

    fn mapped(&self, frame: u64, pitch: &impl Fn(u64) -> f64) -> f64 {
        if frame == 0 {
            return 0.;
        }
        if frame == self.length {
            return self.native_length;
        }
        let time = frame as f64 / self.clock.rate;
        let warp = &self.region.edits.warp;
        let distance = if warp.is_empty() {
            time / self.region.edits.stretch_ratio
        } else {
            // A landmark may lie inside a frame. Carry its exact source
            // coordinate to the nearest grain boundary at the *pitch* rate.
            // Using the slope of the following Warp segment can skip an
            // impulse at the landmark when that segment is compressed.
            let i = warp.partition_point(|p| self.landmark_frame(p.seconds) <= frame);
            if let Some(p) = warp[..i].last()
                && self.landmark_frame(p.seconds) == frame
            {
                let sample = if p.seconds < time { frame - 1 } else { frame };
                let exact = p.source_seconds + (time - p.seconds) * pitch(sample);
                return (exact * self.clock.native as f64).clamp(0., self.native_length);
            }
            self.region
                .distance_from_source(self.region.source_at(time))
        };
        distance * self.clock.native as f64
    }

    fn landmark_frame(&self, seconds: f64) -> u64 {
        if seconds >= self.region.output_seconds() {
            self.length
        } else {
            (seconds * self.clock.rate).round() as u64
        }
    }

    /// Pin both clip edges and visible Warp landmarks. Hidden points after a
    /// trim and several landmarks rounding to one frame cannot create a hop.
    fn landmarks(&self, at: u64) -> (u64, u64) {
        let warp = &self.region.edits.warp;
        let i = warp.partition_point(|p| self.landmark_frame(p.seconds) <= at);
        let previous = warp[..i]
            .last()
            .map_or(0, |p| self.landmark_frame(p.seconds));
        let next = warp
            .get(i)
            .map_or(self.length, |p| self.landmark_frame(p.seconds));
        (previous, next)
    }

    pub(super) fn sample(
        &mut self,
        reader: &mut Reader<'_>,
        at: u64,
        pitch: &impl Fn(u64) -> f64,
        check: &impl Fn() -> Result<(), String>,
    ) -> Result<Stereo, String> {
        let at = at.min(self.length - 1);
        if !self.span.contains(&at) {
            let period = self.hop * RESET_HOPS;
            let (previous, next) = self.landmarks(at);
            let reset = (at / period * period).max(previous);
            if self.span.end <= reset || at < self.span.start {
                self.span = reset..reset;
                self.anchor = self.mapped(reset, pitch);
            }
            while self.span.end <= at {
                check()?;
                let start = self.span.end;
                // Shorten the grain for high transpositions. Use effective
                // pitch so a lane and an equivalent local edit agree.
                let width = (self.hop as f64 / pitch(start).max(1.).sqrt()).round() as u64;
                let boundary = (start / period + 1) * period;
                let end = (start + width.max(1)).min(boundary).min(next);
                let fixed = end == next || end == boundary;
                self.span = start..end;
                self.overlap(reader, pitch, fixed, at)?;
            }
        }
        Ok(self.output[(at - self.span.start) as usize])
    }

    fn overlap(
        &mut self,
        reader: &mut Reader<'_>,
        pitch: &impl Fn(u64) -> f64,
        fixed: bool,
        at: u64,
    ) -> Result<(), String> {
        let rate = self.clock.native as f64 / self.clock.rate;
        let original_time =
            self.region.edits.stretch_ratio == 1. && self.region.edits.warp.is_empty();
        let mut direct = false;
        let mut travel = 0.;
        self.phase.clear();
        for frame in self.span.clone() {
            let ratio = pitch(frame);
            if original_time {
                // Do not blend a pitch edit into the unedited frames just
                // before or after it, even when it ends partway into a hop.
                if frame == self.span.start {
                    direct = ratio == 1.;
                } else if direct != (ratio == 1.) {
                    self.span.end = frame;
                    break;
                }
            }
            let step = rate * ratio;
            self.phase.push(travel + 0.5 * step);
            travel += step;
        }

        let left = self.anchor;
        let mut right = self.mapped(self.span.end, pitch);
        let reverse = self.region.edits.reverse;
        let restore = original_time && pitch(self.span.end) == 1.;
        if !fixed && !direct && !restore && (right - left - travel).abs() > 1e-7 {
            right += self.alignment.shift(
                reader,
                self.clock,
                reverse,
                self.native_length,
                left,
                right,
                travel,
            )?;
        }
        self.anchor = right;
        if at >= self.span.end {
            return Ok(());
        }

        // Read each grain in order so two distant source positions cannot
        // evict each other from the paged reader at every output frame.
        self.output.clear();
        if direct {
            for frame in self.span.clone() {
                self.output
                    .push(self.clock.read(reader, self.region, frame)?);
            }
            return Ok(());
        }
        let read = |reader: &mut Reader<'_>, d: f64| {
            // Reflect the grain tails within the cut rather than sustaining a
            // single sample when an extreme stretch outlasts the source.
            let length = self.native_length;
            let d = if (0. ..=length).contains(&d) {
                d
            } else {
                length - (d.rem_euclid(2. * length) - length).abs()
            };
            self.clock.read_distance(reader, reverse, d)
        };
        for &phase in &self.phase {
            self.output.push(read(reader, left + phase)?);
        }
        for (i, (frame, &phase)) in self.output.iter_mut().zip(&self.phase).enumerate() {
            let other = read(reader, right - (travel - phase))?;
            let x = (i as f64 + 0.5) / self.phase.len() as f64;
            let weight = x * x * (3. - 2. * x);
            for channel in 0..2 {
                frame[channel] = interpolate(frame[channel], other[channel], weight);
            }
        }
        Ok(())
    }
}

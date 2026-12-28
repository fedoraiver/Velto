//! Control-thread placement processing. Shared curves are indexed by the
//! permanent clip UID, including after moving a clip to another track.
use super::{Loaded, Progress, Stereo};
use crate::model::{
    BeatRange, Clip, Project,
    curves::{CurveInstance, CurveSource},
    media::{ClipParameter, FadeShape, Region},
};
use std::{borrow::Cow, collections::HashMap};

type Lane<'a> = Vec<(&'a CurveInstance, Cow<'a, CurveSource>)>;

pub(super) struct Automation<'a> {
    project: &'a Project,
    lanes: HashMap<&'a str, Lane<'a>>,
}

fn sample(lane: Option<&Lane<'_>>, beat: f64) -> Option<f64> {
    let lane = lane?;
    let n = lane.partition_point(|(instance, _)| {
        instance.start <= beat || BeatRange::same_beat(instance.start, beat)
    });
    let (instance, source) = lane[..n].last()?;
    instance.at(source, beat)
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

fn check(progress: Option<&Progress>) -> Result<(), String> {
    if progress.is_some_and(Progress::cancelled) {
        return Err("Export cancelled.".into());
    }
    Ok(())
}

impl<'a> Automation<'a> {
    pub(super) fn new(project: &'a Project) -> Result<Self, String> {
        let mut lanes = HashMap::<&str, Lane>::new();
        let sources: HashMap<_, _> = project.curves.sources.iter().map(|s| (&s.id, s)).collect();
        for instance in &project.curves.instances {
            if ClipParameter::parse(&instance.target).is_some() {
                let source = *sources
                    .get(&instance.source)
                    .ok_or("Missing clip curve source.")?;
                lanes
                    .entry(&instance.target)
                    .or_default()
                    .push((instance, Cow::Borrowed(source)));
            }
        }
        for lane in lanes.values_mut() {
            lane.sort_by(|a, b| a.0.start.total_cmp(&b.0.start));
        }
        Ok(Self { project, lanes })
    }

    pub(super) fn mix(
        &self,
        clip: &Clip,
        region: &Region,
        loaded: &Loaded,
        rate: f64,
        offset: u64,
        out: &mut [Stereo],
        progress: Option<&Progress>,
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
        let native_rate = f64::from(loaded.native.sample_rate.unwrap());
        let bounds = region
            .frame_range(&loaded.native)
            .ok_or("Invalid media interval.")?;
        let source = &loaded.frames[bounds.start as usize..bounds.end as usize];
        // Discrete direction changes select between two complete time maps.
        // Never reflect an already reversed absolute source coordinate.
        let alternate = direction.map(|_| {
            let mut flipped = region.clone();
            flipped.edits.reverse = !edits.reverse;
            flipped
        });
        for (i, frame) in out.iter_mut().enumerate() {
            if i % 4096 == 0 {
                check(progress)?;
            }
            let at = offset + i as u64;
            let time = (at as f64 / rate).min(duration);
            let beat = beat_at(time);
            let map = match sample(direction, beat) {
                Some(value) if (value != 0.) != edits.reverse => alternate.as_ref().unwrap(),
                _ => region,
            };
            // Convert frame centers between sample rates. source_at already
            // includes offset and direction. Keep both taps inside the cut.
            let center = ((at as f64 + 0.5) / rate).min(duration);
            let position = (map.source_at(center) * native_rate - 0.5 - bounds.start as f64)
                .clamp(0., (source.len() - 1) as f64);
            let left = position as usize;
            let right = (left + 1).min(source.len() - 1);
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
                let a = source[left][channel];
                let b = source[right][channel];
                frame[channel] += (a + (b - a) * position.fract() as f32) * level as f32;
            }
        }
        Ok(())
    }
}

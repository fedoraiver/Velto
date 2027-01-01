//! One immutable linear gain lane per VCA, shared across member strips.
//! Use the strip's latency-compensated clock after its own automation and
//! modulation. Pre-fader sends and independent insert outputs skip this stage.
use crate::model::{Project, vca::Vca};
use std::{collections::HashMap, sync::Arc};

pub(super) struct Plan(Vec<Gain>);

#[derive(Clone)]
pub(super) struct Gain {
    base: f32,
    lane: Option<Arc<[Key]>>,
}

impl Default for Gain {
    fn default() -> Self {
        Self {
            base: 1.,
            lane: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Key {
    frame: u64,
    scale: f32,
}

fn linear(db: f64) -> f32 {
    10f64.powf(db / 20.) as f32
}

impl Plan {
    pub(super) fn compile(project: &Project, rate: f64) -> Result<Self, String> {
        if project.vcas.is_empty() {
            return Ok(Self(Vec::new()));
        }
        let mut indices: HashMap<_, _> = project
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id.as_str(), i))
            .collect();
        let mut gains = vec![Gain::default(); project.tracks.len()];
        let mut remaining = 2_000_000;
        for v in &project.vcas {
            if v.tracks.is_empty() {
                continue;
            }
            let base = v.offset_db(None).map_or(0., linear);
            let lane = if v.paused || v.mute || v.automation.is_empty() {
                None
            } else {
                Some(compile_lane(project, rate, v, &mut remaining)?)
            };
            let gain = Gain { base, lane };
            for id in &v.tracks {
                let index = indices
                    .remove(id.as_str())
                    .ok_or_else(|| format!("Unknown or repeated VCA member '{id}'."))?;
                gains[index] = gain.clone();
            }
        }
        Ok(Self(gains))
    }

    pub(super) fn for_track(&self, index: usize) -> Gain {
        self.0.get(index).cloned().unwrap_or_default()
    }
}

impl Gain {
    fn scale(&self, frame: Option<u64>) -> f32 {
        let (Some(frame), Some(keys)) = (frame, self.lane.as_deref()) else {
            return self.base;
        };
        let i = keys.partition_point(|key| key.frame <= frame);
        let Some(a) = keys[..i].last() else {
            return self.base;
        };
        let Some(b) = keys.get(i) else {
            return a.scale;
        };
        let t = (frame - a.frame) as f32 / (b.frame - a.frame) as f32;
        a.scale + (b.scale - a.scale) * t
    }

    /// Multiply both prepared coefficients by the same factor. Clamping the
    /// sum to the member fader range would collapse the balance near +12 dB.
    #[inline]
    pub(super) fn apply(&self, stereo: [f32; 2], frame: Option<u64>) -> [f32; 2] {
        match self.scale(frame) {
            0. => [0.; 2],
            1. => stereo,
            scale => stereo.map(|value| value * scale),
        }
    }
}

fn push(keys: &mut Vec<Key>, key: Key, remaining: &mut usize) -> Result<(), String> {
    *remaining = remaining
        .checked_sub(1)
        .ok_or("VCA automation exceeds the plan limit of 2,000,000 control points.")?;
    keys.push(key);
    Ok(())
}

fn compile_lane(
    project: &Project,
    rate: f64,
    v: &Vca,
    remaining: &mut usize,
) -> Result<Arc<[Key]>, String> {
    let first = v.automation[0].beat;
    let last = v.automation.last().unwrap().beat;
    let mut cuts: Vec<_> = v
        .automation
        .iter()
        .map(|p| p.beat)
        .chain(project.time_map.tempos.iter().map(|p| p.beat))
        .chain(project.time_map.meters.iter().map(|p| p.beat))
        .filter(|beat| (first..=last).contains(beat))
        .map(|beat| (project.frame_at(beat, rate), beat))
        .collect();
    // A rounded onset belongs to its exact beat. If two onsets round to
    // one frame, the later beat wins, just as on the track fader.
    cuts.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.total_cmp(&a.1)));
    cuts.dedup_by_key(|cut| cut.0);
    let at = |beat| linear(v.automated_db(beat).unwrap_or(v.gain_db));
    let sample = |frame| Key {
        frame,
        scale: at(project.beat_at_frame(frame, rate)),
    };
    let mut keys = Vec::new();
    for (i, &(frame, beat)) in cuts.iter().enumerate() {
        let a = Key {
            frame,
            scale: at(beat),
        };
        push(&mut keys, a, remaining)?;
        if let Some(&(next, _)) = cuts.get(i + 1)
            && next > frame + 1
        {
            // Never interpolate through a hold discontinuity.
            split(&mut keys, remaining, &sample, a, sample(next - 1))?;
        }
    }
    Ok(keys.into())
}

// Within a tempo segment, a linear dB ramp is curved in both seconds and
// amplitude. Resolve it here so the device only interpolates linear gains.
fn split(
    keys: &mut Vec<Key>,
    remaining: &mut usize,
    sample: &impl Fn(u64) -> Key,
    a: Key,
    b: Key,
) -> Result<(), String> {
    let width = b.frame - a.frame;
    // A tempo ramp can cancel the dB curvature just at the midpoint.
    if width > 1
        && a.scale != b.scale
        && (1..=3).any(|k| {
            let offset = (width * k / 4).max(1);
            let actual = sample(a.frame + offset).scale;
            let predicted = a.scale + (b.scale - a.scale) * (offset as f32 / width as f32);
            (predicted - actual).abs() > actual * 0.00005
        })
    {
        let mid = sample(a.frame + width / 2);
        split(keys, remaining, sample, a, mid)?;
        return split(keys, remaining, sample, mid, b);
    }
    push(keys, b, remaining)
}

#[cfg(test)]
mod tests;

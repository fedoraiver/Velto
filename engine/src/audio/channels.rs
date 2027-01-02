//! Resolve physical channels once, before a stream or playback plan is published.
use super::{
    BLOCK, Stereo,
    devices::Direction,
    graph::{Delay, Fade},
};
use crate::model::{
    Project, Routing,
    devices::{AudioSettings, BusOutput, StreamInfo},
};
use cpal::{FromSample, SizedSample};

#[cfg(test)]
mod tests;

/// Zero-based offsets in a single interleaved frame. The driver can expose
/// more channels than the selected mono source or ordered stereo pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(super) offsets: (usize, Option<usize>),
}

impl Layout {
    pub(crate) fn new(width: u16, route: &[u16]) -> Result<Self, String> {
        let (left, right) = match route {
            [mono] => (*mono, None),
            [left, right] if left != right => (*left, Some(*right)),
            _ => return Err("Expected one channel or two distinct channels.".into()),
        };
        if route.iter().any(|&channel| !(1..=width).contains(&channel)) {
            return Err("Physical channel unavailable on the opened stream.".into());
        }
        Ok(Self {
            offsets: (usize::from(left - 1), right.map(|r| usize::from(r - 1))),
        })
    }

    pub(crate) fn read<T: SizedSample>(self, frame: &[T]) -> [f32; 2]
    where
        f32: FromSample<T>,
    {
        let (left, right) = self.offsets;
        let mono = frame[left].to_sample::<f32>();
        [mono, right.map_or(mono, |r| frame[r].to_sample::<f32>())]
    }

    pub(crate) fn write<T: SizedSample + FromSample<f32>>(self, frame: &mut [T], pair: [f32; 2]) {
        write_frame(frame, self.offsets, pair);
    }
}

/// The caller clears the entire frame once, before writing any destinations.
pub(super) fn write_frame<T: SizedSample + FromSample<f32>>(
    frame: &mut [T],
    (left, right): (usize, Option<usize>),
    pair: Stereo,
) {
    let sample = |x: f32| T::from_sample(if x.is_finite() { x.clamp(-1., 1.) } else { 0. });
    if let Some(right) = right {
        frame[left] = sample(pair[0]);
        frame[right] = sample(pair[1]);
    } else {
        frame[left] = sample((pair[0] + pair[1]) * 0.5);
    }
}

struct BusSend {
    assignment: usize,
    slot: usize,
    layout: Layout,
    delay: Delay,
    fade: Fade,
    frames: [Stereo; BLOCK],
}

/// Sidechain-only strips can be running even when solo excludes their
/// audible path. Only tap strips that feed the current mix.
pub(super) fn alignment(routing: &Routing) -> Vec<Option<usize>> {
    routing
        .channels
        .iter()
        .zip(&routing.timing)
        .map(|(&audible, timing)| audible.then(|| routing.latency_frames - timing.output_latency))
        .collect()
}

/// Live post-fader sends. A single callback block can span priming, loop
/// boundaries and a drain. Never read a previous segment or an inactive strip.
#[derive(Default)]
pub(super) struct BusOutputs {
    sends: Vec<BusSend>,
    cursor: usize,
}

impl BusOutputs {
    pub(super) fn prepare(
        project: &Project,
        settings: &AudioSettings,
        info: &StreamInfo,
        alignment: &[Option<usize>],
        slot: impl Fn(usize) -> Option<usize>,
    ) -> Result<Self, String> {
        if settings.outputs_for(&project.id).next().is_none() {
            return Ok(Self::default());
        }
        settings.validate()?;
        settings.validate_project_outputs(project)?;
        Direction::Output.verify_opened(info, settings, Some(&project.id))?;
        let mut outputs = Self::default();
        for (assignment, bus) in settings.bus_outputs.iter().enumerate() {
            if bus.project_id != project.id {
                continue;
            }
            let index = project
                .tracks
                .iter()
                .position(|track| track.id == bus.track)
                .ok_or("Missing physical output track.")?;
            let Some(delay) = alignment[index] else {
                continue;
            };
            outputs.sends.push(BusSend {
                assignment,
                slot: slot(index).ok_or("Missing physical output strip.")?,
                layout: Layout::new(info.channels, &bus.channels)?,
                delay: Delay::new(delay),
                fade: Fade::default(),
                frames: [[0.; 2]; BLOCK],
            });
        }
        Ok(outputs)
    }

    /// Snapshot the prepared destinations on the control thread, before publication.
    pub(super) fn report(&self, settings: &AudioSettings) -> Vec<BusOutput> {
        self.sends
            .iter()
            .map(|send| settings.bus_outputs[send.assignment].clone())
            .collect()
    }

    pub(super) fn begin_block(&mut self) {
        self.cursor = 0;
    }

    pub(super) fn stop_sounds(&mut self, slot: Option<usize>, rate: f64) {
        for send in &mut self.sends {
            if slot.is_none_or(|slot| slot == send.slot) {
                send.delay.clear();
                send.fade.stop(rate);
            }
        }
    }

    pub(super) fn skip(&mut self, frames: usize) {
        self.capture(frames, |_| None);
    }

    pub(super) fn capture<'a>(
        &mut self,
        frames: usize,
        post: impl Fn(usize) -> Option<&'a [Stereo]>,
    ) {
        let start = self.cursor;
        self.cursor = (self.cursor + frames).min(BLOCK);
        for send in &mut self.sends {
            let target = &mut send.frames[start..self.cursor];
            if let Some(source) = post(send.slot) {
                target.copy_from_slice(&source[..target.len()]);
            } else {
                target.fill([0.; 2]);
            }
            send.delay.apply(target);
            for sample in target {
                *sample = send.fade.apply(*sample);
            }
        }
    }

    pub(super) fn write<T: SizedSample + FromSample<f32>>(
        &self,
        block: &mut [T],
        channels: usize,
        priming: usize,
    ) {
        let end = self.cursor.min(block.len() / channels);
        if priming >= end {
            return;
        }
        for send in &self.sends {
            let out = &mut block[priming * channels..end * channels];
            for (frame, &pair) in out
                .chunks_exact_mut(channels)
                .zip(&send.frames[priming..end])
            {
                send.layout.write(frame, pair);
            }
        }
    }
}

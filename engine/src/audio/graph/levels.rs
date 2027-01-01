//! Preview-only taps. Each published plan owns its own return path so late
//! callback and analysis results cannot be attributed to a replacement plan.
use super::{BLOCK, Channel, Delay, Graph, Project, Stereo};
use crate::{
    audio::Audio,
    model::levels::{Level, Levels},
};
use ringbuf::{HeapRb, traits::Split};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};
use triple_buffer::{Input, Output, triple_buffer};

mod analysis;
mod capture;
#[cfg(test)]
mod tests;

use analysis::{Analyzer, Worker};
use capture::Tap;

// One reset generation per strip. The worker packs the generation and the
// linear f32 result together, so no pre-reset interpolation can leak through.
#[derive(Default)]
struct Shared {
    reset: AtomicU32,
    true_peak: AtomicU64,
}

// Retirement follows the last report, including for a skipped publication.
// Completion follows the last interpolator flush on the analysis thread.
#[derive(Default)]
struct Lifetime {
    retired: AtomicBool,
    finished: AtomicBool,
}

#[derive(Clone, Copy, Default)]
struct Reading {
    epoch: u32,
    rms: Stereo,
    sample_peak: f32,
    clipped_frames: u64,
    incomplete: bool,
}

pub(super) struct Capture {
    lifetime: Arc<Lifetime>,
    taps: Vec<Tap>,
    reports: Input<Vec<Reading>>,
    frames: usize,
    collecting: bool,
}

pub(super) fn alignment(channels: &[Channel], latency: usize) -> Vec<Delay> {
    channels
        .iter()
        .map(|channel| {
            if channel.fader.is_some() {
                Delay::new(latency.saturating_sub(channel.latency))
            } else {
                Delay::default()
            }
        })
        .collect()
}

impl Graph {
    pub(super) fn capture_levels(&mut self, master: &[Stereo]) {
        let mut capture = self.levels.as_mut().filter(|c| c.collecting);
        if capture.is_none() && self.level_delays.is_empty() {
            return;
        }
        if let Some(c) = &mut capture {
            c.begin(master);
        }
        // Priming advances the per-strip delays but must never publish the
        // discarded master. An inactive source can still have delayed output.
        let mut aligned = [[0.; 2]; BLOCK];
        for (slot, channel) in self.nodes.channels.iter().enumerate() {
            let post = (channel.active && channel.fader.is_some())
                .then_some(&channel.post[..master.len()]);
            let frames = if let Some(delay) = self.level_delays.get_mut(slot)
                && !delay.frames.is_empty()
            {
                let part = &mut aligned[..master.len()];
                for (index, frame) in part.iter_mut().enumerate() {
                    *frame = delay.push(post.map_or([0.; 2], |p| p[index]));
                }
                Some(&*part)
            } else {
                post
            };
            if let (Some(c), Some(frames)) = (&mut capture, frames) {
                c.taps[channel.track + 1].copy(c.frames, frames);
            }
        }
        if let Some(c) = capture {
            c.frames += master.len();
        }
    }
}

impl Capture {
    // Slot zero is always the master. Track indices are local to this plan
    // and never leave the graph as identities.
    fn begin(&mut self, master: &[Stereo]) {
        if self.frames == 0 {
            for tap in &mut self.taps {
                tap.start();
            }
        }
        self.taps[0].copy(self.frames, master);
    }

    fn publish(&mut self, active: bool) {
        self.collecting = false;
        if self.frames == 0 {
            return;
        }
        for (tap, report) in self.taps.iter_mut().zip(self.reports.input_buffer_mut()) {
            *report = tap.publish(self.frames, active);
        }
        self.reports.publish();
        self.frames = 0;
    }
}

struct Strip {
    id: Option<String>,
    shared: Arc<Shared>,
    previous_count: u64,
    removed: bool,
}

impl Strip {
    fn refresh(&mut self, level: &mut Level, reading: Reading, active: Option<bool>) {
        if let Some(active) = active {
            level.rms = if active { reading.rms } else { [0.; 2] };
        }
        let epoch = self.shared.reset.load(Ordering::Acquire);
        if reading.epoch != epoch {
            return;
        }
        // Keep records through gain changes, seeks and reordering. Each new
        // plan reports its own cumulative total, even if snapshots were skipped.
        level.clipped_frames = level
            .clipped_frames
            .saturating_add(reading.clipped_frames.saturating_sub(self.previous_count));
        self.previous_count = reading.clipped_frames;
        level.sample_peak = level.sample_peak.max(reading.sample_peak);
        level.true_peak = level.true_peak.max(level.sample_peak);
        let peak = self.shared.true_peak.load(Ordering::Acquire);
        if (peak >> 32) as u32 == epoch {
            level.true_peak = level.true_peak.max(f32::from_bits(peak as u32));
        }
        level.true_peak_incomplete |= reading.incomplete;
    }
}

struct Receiver {
    project: String,
    strips: Vec<Strip>,
    reports: Output<Vec<Reading>>,
    remap: bool,
    lifetime: Arc<Lifetime>,
    analyzing: bool,
}

#[derive(Default)]
pub(in crate::audio) struct LevelMeters {
    current: Option<Receiver>,
    retired: Vec<Receiver>,
    worker: Option<Worker>,
}

impl Graph {
    /// Attach only to the device plan, after control-thread priming. Keep a
    /// single analysis worker across edits, independent of the strip count.
    pub(in crate::audio) fn attach_levels(
        &mut self,
        meters: &mut LevelMeters,
        project: &Project,
        rate: u32,
    ) {
        if meters.worker.is_none() {
            meters.worker = Worker::new();
        }
        let count = project.tracks.len() + 1;
        // Independent queues prevent a busy source from starving other
        // strips. At the 1024-track limit reserve four blocks per source.
        let capacity = (4096 / count).clamp(4, 32);
        let mut taps = Vec::with_capacity(count);
        let mut strips = Vec::with_capacity(count);
        let mut analyzers = Vec::with_capacity(count);
        for id in std::iter::once(None).chain(project.tracks.iter().map(|t| Some(t.id.clone()))) {
            let shared = Arc::new(Shared::default());
            let (tx, rx) = HeapRb::new(capacity).split();
            taps.push(Tap::new(rate, shared.clone(), tx));
            analyzers.push(Analyzer::new(rate, shared.clone(), rx));
            strips.push(Strip {
                id,
                shared,
                previous_count: 0,
                removed: false,
            });
        }
        let lifetime = Arc::new(Lifetime::default());
        let analyzing = meters
            .worker
            .as_ref()
            .is_some_and(|worker| worker.install(analyzers, lifetime.clone()));
        let (reports, reader) = triple_buffer(&vec![Reading::default(); count]);
        if let Some(old) = meters.current.take() {
            meters.retired.push(old);
        }
        meters.current = Some(Receiver {
            project: project.id.clone(),
            strips,
            reports: reader,
            remap: true,
            lifetime: lifetime.clone(),
            analyzing,
        });
        self.levels = Some(Capture {
            lifetime,
            taps,
            reports,
            frames: 0,
            collecting: false,
        });
    }

    pub(in crate::audio) fn start_levels(&mut self) {
        if let Some(capture) = &mut self.levels {
            // Begin only after priming, even when output starts mid-block.
            capture.collecting = true;
            capture.frames = 0;
        }
    }

    pub(in crate::audio) fn publish_levels(&mut self, active: bool) {
        if let Some(capture) = &mut self.levels {
            capture.publish(active);
        }
    }

    pub(in crate::audio) fn retire_levels(&self) {
        if let Some(capture) = &self.levels {
            capture.lifetime.retired.store(true, Ordering::Release);
        }
    }
}

impl Receiver {
    // Check completion before reading. An acquire after the snapshot could
    // otherwise remove the reader without observing its final publication.
    fn collect(&mut self, levels: &mut Levels, active: Option<bool>, running: bool) -> bool {
        if self.project != levels.project {
            return true;
        }
        let retired = self.lifetime.retired.load(Ordering::Acquire);
        let finished = self.lifetime.finished.load(Ordering::Acquire);
        let lost = !finished && (!self.analyzing || !running);
        for (strip, &reading) in self.strips.iter_mut().zip(self.reports.read()) {
            if strip.removed {
                continue;
            }
            let level = match strip.id.as_deref() {
                None => &mut levels.master,
                Some(id) => {
                    let Some(level) = levels.tracks.get_mut(id) else {
                        strip.removed = true;
                        continue;
                    };
                    level
                }
            };
            strip.refresh(level, reading, active);
            if lost
                && reading.epoch == strip.shared.reset.load(Ordering::Acquire)
                && reading.sample_peak > 0.
            {
                level.true_peak_incomplete = true;
            }
        }
        retired && (finished || lost)
    }
}

impl LevelMeters {
    pub(in crate::audio) fn collect_retired(&mut self, levels: &mut Levels) {
        let running = self.worker.as_ref().is_some_and(Worker::running);
        self.retired
            .retain_mut(|reader| !reader.collect(levels, None, running));
    }

    pub(in crate::audio) fn refresh(
        &mut self,
        levels: &mut Levels,
        project: &Project,
        active: bool,
    ) {
        if let Some(reader) = &mut self.current
            && reader.project == project.id
        {
            if std::mem::take(&mut reader.remap) || levels.project != project.id {
                levels.reconcile(project);
            }
            reader.collect(
                levels,
                Some(active),
                self.worker.as_ref().is_some_and(Worker::running),
            );
        }
        self.collect_retired(levels);
    }

    fn reset(&mut self, project: &str, track: Option<&str>) {
        for reader in self.current.iter_mut().chain(&mut self.retired) {
            if reader.project == project
                && let Some(strip) = reader.strips.iter_mut().find(|s| s.id.as_deref() == track)
            {
                strip.shared.reset.fetch_add(1, Ordering::Release);
                strip.previous_count = 0;
            }
        }
    }

    fn finish(&mut self, levels: &mut Levels) {
        if let Some(last) = self.current.take() {
            self.retired.push(last);
        }
        for reader in &self.retired {
            reader.lifetime.retired.store(true, Ordering::Release);
        }
        // Join only on the control thread, after the stream has closed.
        drop(self.worker.take());
        self.collect_retired(levels);
        levels.master.rms = [0.; 2];
        for level in levels.tracks.values_mut() {
            level.rms = [0.; 2];
        }
    }
}

impl Audio {
    pub(crate) fn reset_levels(&mut self, project: &str, track: Option<&str>) {
        self.levels.reset(project, track);
    }

    pub(crate) fn finish_levels(mut self, levels: &mut Levels) {
        drop(self._stream.take());
        self.levels.finish(levels);
    }
}

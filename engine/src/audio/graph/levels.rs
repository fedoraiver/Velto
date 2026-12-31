//! Preview-only taps. Each published plan owns its own return path so late
//! callback and analysis results cannot be attributed to a replacement plan.
use super::{BLOCK, Channel, Graph, Project, Status, Stereo};
use crate::{
    audio::Audio,
    model::levels::{Level, Levels},
};
use ringbuf::{HeapRb, traits::Split};
use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering},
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

#[derive(Clone, Copy, Default)]
struct Reading {
    epoch: u32,
    rms: Stereo,
    sample_peak: f32,
    clipped_frames: u64,
    incomplete: bool,
}

pub(super) struct Capture {
    taps: Vec<Tap>,
    reports: Input<Vec<Reading>>,
    frames: usize,
    collecting: bool,
}

impl Capture {
    // Slot zero is always the master. Track indices are local to this plan
    // and never leave the graph as identities.
    pub(super) fn capture(&mut self, channels: &[Channel], master: &[Stereo]) {
        if !self.collecting {
            return;
        }
        if self.frames == 0 {
            for tap in &mut self.taps {
                tap.start();
            }
        }
        self.taps[0].copy(self.frames, master);
        for channel in channels {
            if channel.active && channel.fader.is_some() {
                self.taps[channel.track + 1].copy(self.frames, &channel.post[..master.len()]);
            }
        }
        self.frames += master.len();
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
}

impl Strip {
    fn refresh(&mut self, level: &mut Level, reading: Reading, active: bool) {
        level.rms = if active { reading.rms } else { [0.; 2] };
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
}

#[derive(Default)]
pub(in crate::audio) struct LevelMeters {
    current: Option<Receiver>,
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
        if !meters.worker.as_ref().is_some_and(Worker::running) {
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
            });
        }
        if let Some(worker) = &mut meters.worker {
            worker.install(analyzers);
        }
        let (reports, reader) = triple_buffer(&vec![Reading::default(); count]);
        meters.current = Some(Receiver {
            project: project.id.clone(),
            strips,
            reports: reader,
            remap: true,
        });
        self.levels = Some(Capture {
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
}

impl LevelMeters {
    pub(in crate::audio) fn refresh(
        &mut self,
        levels: &mut Levels,
        project: &Project,
        active: bool,
    ) {
        let Some(reader) = &mut self.current else {
            return;
        };
        if reader.project != project.id {
            return;
        }
        if levels.project != project.id {
            reader.remap = true;
            *levels = Levels {
                project: project.id.clone(),
                ..Default::default()
            };
        }
        if std::mem::take(&mut reader.remap) {
            let mut old = std::mem::take(&mut levels.tracks);
            for track in &project.tracks {
                let level = old.remove(&track.id).unwrap_or_default();
                levels.tracks.insert(track.id.clone(), level);
            }
        }
        let analyzing = self.worker.as_ref().is_some_and(Worker::running);
        for (strip, &reading) in reader.strips.iter_mut().zip(reader.reports.read()) {
            let level = match strip.id.as_deref() {
                None => &mut levels.master,
                Some(id) => {
                    let Some(level) = levels.tracks.get_mut(id) else {
                        continue;
                    };
                    level
                }
            };
            strip.refresh(level, reading, active);
            level.true_peak_incomplete |= !analyzing && level.sample_peak > 0.;
        }
    }

    fn reset(&mut self, project: &Project, track: Option<&str>) {
        if let Some(reader) = &mut self.current
            && reader.project == project.id
            && let Some(strip) = reader.strips.iter_mut().find(|s| s.id.as_deref() == track)
        {
            strip.shared.reset.fetch_add(1, Ordering::Release);
            strip.previous_count = 0;
        }
    }
}

impl Audio {
    pub(crate) fn reset_levels(
        &mut self,
        status: &mut Status,
        project: &Project,
        track: Option<&str>,
    ) -> Result<(), String> {
        status.levels.reset(project, track)?;
        self.levels.reset(project, track);
        Ok(())
    }
}

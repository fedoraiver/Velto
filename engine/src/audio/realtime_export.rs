//! Temporary device-clocked exports. The regular plan, reports and live event
//! queue stay with the device while it plays a private, non-looping graph.
mod callback;
#[cfg(test)]
mod tests;
mod writer;

use super::{Audio, BLOCK, Graph, Stereo, capture, devices::Stats, live, media, wav};
use crate::model::devices::{AudioSettings, DeviceStatus, StreamInfo};
use ringbuf::{
    HeapCons, HeapProd, HeapRb,
    traits::{Consumer, Producer, Split},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
};
pub(crate) use writer::{Publication, write};

const RUNNING: u8 = 0;
const COMPLETE: u8 = 1;
const STOPPED: u8 = 2;
const OVERFLOW: u8 = 3;
const MEDIA_GAP: u8 = 4;
const INPUT_GAP: u8 = 5;
const INVALID_SAMPLE: u8 = 6;

// One queue worker can lend one graph at a time. Both directions are bounded.
// Graphs own endpoints, media readers and helper threads, so even a failed
// callback must hand its graph back for destruction off the device thread.
pub(crate) struct Port {
    generation: Arc<AtomicU64>,
    publication: std::cell::Cell<Option<std::sync::Weak<AtomicBool>>>,
    pending: HeapProd<Box<Pass>>,
    retired: HeapCons<Box<Pass>>,
}

pub(super) struct Callback {
    pending: HeapCons<Box<Pass>>,
    retired: HeapProd<Box<Pass>>,
    current: Option<Box<Pass>>,
}

pub(super) fn pair() -> (Port, Callback) {
    let (send, pending) = HeapRb::new(1).split();
    let (retired, receive) = HeapRb::new(1).split();
    (
        Port {
            generation: Arc::default(),
            publication: Default::default(),
            pending: send,
            retired: receive,
        },
        Callback {
            pending,
            retired,
            current: None,
        },
    )
}

impl Port {
    pub(crate) fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        // Compete for the same transition as cancel_export, even if the last
        // device block is already retired and the worker is syncing the file.
        if let Some(closed) = self.publication.take().and_then(|flag| flag.upgrade()) {
            closed.store(true, Ordering::Release);
        }
    }

    pub(crate) fn reclaim(&mut self) {
        drop(self.retired.try_pop());
    }

    pub(crate) fn install(&mut self, pass: Box<Pass>) -> Result<(), String> {
        self.reclaim();
        if !Arc::ptr_eq(&self.generation, &pass.watch.binding.generation) || !pass.watch.active() {
            return Err("The realtime export device or plan changed.".into());
        }
        let publication = Arc::downgrade(&pass.watch.cancelled);
        self.pending
            .try_push(pass)
            .map_err(|_| "The previous realtime export has not left the device.")?;
        self.publication.set(Some(publication));
        Ok(())
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        self.invalidate();
    }
}

#[derive(Clone)]
struct Input {
    track: live::TrackId,
    stats: Arc<Stats>,
    drops: Arc<AtomicU64>,
}

#[derive(Clone)]
pub(crate) struct Binding {
    generation: Arc<AtomicU64>,
    version: u64,
    output: Arc<Stats>,
    input: Option<Input>,
    physical: Option<Arc<(AudioSettings, StreamInfo)>>,
}

impl Audio {
    pub(crate) fn export_binding(
        &self,
        rate: u32,
        input: Option<(&capture::Capture, &str)>,
    ) -> Result<Binding, String> {
        if self.failed() || self.sample_rate() != rate || self.stream_info().is_none() {
            return Err("Realtime export requires a working output at the export rate.".into());
        }
        let input = if let Some((capture, track)) = input {
            if !capture.export_available() || capture.sample_rate() != rate {
                return Err("Realtime input and output must be active at the same rate.".into());
            }
            Some(Input {
                track: live::TrackId::new(track),
                stats: capture.stats.clone(),
                drops: capture.feeds[0].drops.clone(),
            })
        } else {
            None
        };
        Ok(Binding {
            generation: self.realtime_export.generation.clone(),
            version: self.realtime_export.generation.load(Ordering::Acquire),
            output: self.stats.clone(),
            physical: None,
            input,
        })
    }
}

impl Binding {
    pub(crate) fn matches_input(&self, capture: &capture::Capture) -> bool {
        self.input
            .as_ref()
            .is_some_and(|i| Arc::ptr_eq(&i.stats, &capture.stats))
    }

    pub(crate) fn with_outputs(mut self, devices: &DeviceStatus) -> Self {
        // Only sends already admitted by the live plan can be used. Do not
        // resolve other projects' assignments or negotiate a wider stream.
        if !devices.active_bus_outputs.is_empty()
            && let Some(info) = &devices.output
        {
            let mut settings = devices.settings.clone();
            settings.bus_outputs.clone_from(&devices.active_bus_outputs);
            self.physical = Some(Arc::new((settings, info.clone())));
        }
        self
    }

    pub(crate) fn valid(&self) -> bool {
        self.generation.load(Ordering::Acquire) == self.version
            && !self.output.failed.load(Ordering::Relaxed)
            && self
                .input
                .as_ref()
                .is_none_or(|i| !i.stats.failed.load(Ordering::Relaxed))
    }

    fn counters(&self) -> [u64; 4] {
        let mut counters = [self.output.xruns.load(Ordering::Relaxed), 0, 0, 0];
        if let Some(input) = &self.input {
            counters[1] = input.stats.xruns.load(Ordering::Relaxed);
            counters[2] = input.drops.load(Ordering::Relaxed);
            counters[3] = input.stats.misses.load(Ordering::Relaxed);
        }
        counters
    }
}

struct Watch {
    binding: Binding,
    counters: [u64; 4],
    cancelled: Arc<AtomicBool>,
    state: AtomicU8,
    callbacks: AtomicU64,
}

impl Watch {
    fn new(binding: Binding, progress: &wav::Progress) -> Self {
        Self {
            counters: binding.counters(),
            binding,
            cancelled: progress.cancellation(),
            state: AtomicU8::new(RUNNING),
            callbacks: AtomicU64::new(0),
        }
    }

    fn active(&self) -> bool {
        self.state.load(Ordering::Acquire) == RUNNING
            && !self.cancelled.load(Ordering::Relaxed)
            && self.binding.valid()
            && self.binding.counters() == self.counters
    }

    fn finish(&self, result: u8) {
        let _ = self
            .state
            .compare_exchange(RUNNING, result, Ordering::Release, Ordering::Relaxed);
    }
}

pub(crate) struct Pass {
    graph: Graph,
    media: media::Stream,
    voices: live::Voices,
    input_frame: u64,
    end: u64,
    priming: usize,
    remaining: u64,
    frames: HeapProd<Stereo>,
    watch: Arc<Watch>,
}

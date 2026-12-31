//! One non-real-time consumer per device. Round-robin queues keep the master
//! and quieter strips progressing when analysis cannot keep up.
use super::{Shared, Stereo, capture::Packet};
use crate::audio::loudness::meter::{Meter, TAPS};
use ringbuf::{HeapCons, traits::Consumer};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use triple_buffer::{Input, TripleBuffer};

pub(super) struct Worker {
    plans: Input<Option<Vec<Analyzer>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub(super) fn new() -> Option<Self> {
        let (plans, mut reader) = TripleBuffer::<Option<Vec<Analyzer>>>::default().split();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let thread = thread::Builder::new()
            .name("velto-levels".into())
            .spawn(move || {
                while !done.load(Ordering::Acquire) {
                    reader.update();
                    let mut busy = false;
                    if let Some(strips) = reader.output_buffer_mut() {
                        for strip in strips {
                            busy |= strip.step();
                        }
                    }
                    if !busy {
                        thread::park_timeout(Duration::from_millis(2));
                    }
                }
            })
            .ok()?;
        Some(Self {
            plans,
            stop,
            thread: Some(thread),
        })
    }

    pub(super) fn install(&mut self, strips: Vec<Analyzer>) {
        self.plans.write(Some(strips));
    }

    pub(super) fn running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Owned only by Audio on the control thread, never by a device plan.
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

pub(super) struct Analyzer {
    rate: u32,
    shared: Arc<Shared>,
    input: HeapCons<Packet>,
    epoch: u32,
    peak: f32,
    filter: Option<Box<Filter>>,
}

impl Analyzer {
    pub(super) fn new(rate: u32, shared: Arc<Shared>, input: HeapCons<Packet>) -> Self {
        Self {
            rate,
            shared,
            input,
            epoch: 0,
            peak: 0.,
            filter: None,
        }
    }

    pub(super) fn step(&mut self) -> bool {
        let Some(block) = self.input.try_pop() else {
            return false;
        };
        if block.epoch != self.shared.reset.load(Ordering::Acquire) {
            return true;
        }
        if self.epoch != block.epoch {
            self.epoch = block.epoch;
            self.peak = 0.;
            self.filter = None;
        }
        if block.gap {
            self.filter = None;
        }
        let filter = self
            .filter
            .get_or_insert_with(|| Box::new(Filter::new(self.rate)));
        let peak = filter.measure(&block.samples[..block.frames], block.peak, block.end);
        self.peak = self.peak.max(peak as f32);
        self.shared.true_peak.store(
            u64::from(self.epoch) << 32 | u64::from(self.peak.to_bits()),
            Ordering::Release,
        );
        true
    }
}

struct Filter {
    meter: Meter,
    bound: f64,
    tail: [Stereo; TAPS - 1],
    skipped: bool,
}

impl Filter {
    fn new(rate: u32) -> Self {
        let meter = Meter::new(rate);
        Self {
            bound: meter.peak_error_factor() * (1. + 1e-12),
            meter,
            tail: [[0.; 2]; TAPS - 1],
            skipped: false,
        }
    }

    fn measure(&mut self, frames: &[Stereo], peak: f32, end: bool) -> f64 {
        // Every phase is bounded by ||h||_1 * max |x| over its support.
        // Omit a whole quiet block only if the tail *and* all new samples
        // cannot beat the held maximum. This is independent of block size.
        let maximum = self.meter.true_peak_linear();
        let quiet = f64::from(peak) * self.bound <= maximum
            && self
                .tail
                .iter()
                .flatten()
                .all(|x| f64::from(x.abs()) * self.bound <= maximum);
        if quiet {
            self.skipped = true;
        } else {
            if self.skipped {
                // Both the frozen and restored histories passed the bound.
                // Restoring exactly the FIR support cannot set a false peak.
                for &frame in &self.tail {
                    self.meter.push(frame);
                }
                self.skipped = false;
            }
            for &frame in frames {
                self.meter.push(frame);
            }
            if end {
                for _ in 1..TAPS {
                    self.meter.push([0.; 2]);
                }
            }
        }
        if end {
            self.tail.fill([0.; 2]);
        } else {
            let n = frames.len().min(self.tail.len());
            let offset = self.tail.len() - n;
            self.tail.copy_within(n.., 0);
            self.tail[offset..].copy_from_slice(&frames[frames.len() - n..]);
        }
        self.meter.true_peak_linear()
    }
}

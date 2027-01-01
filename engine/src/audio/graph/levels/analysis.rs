//! One non-real-time consumer per device. A replacement must not discard the
//! previous plan's queue, even when it races the last callback.
use super::{Lifetime, Shared, capture::Packet};
use crate::audio::loudness::meter::Meter;
use ringbuf::{HeapCons, traits::Consumer};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

// One adopted, one pending and one incoming plan. Bound the analysis backlog
// independently of the device slots so rapid edits cannot retain every graph.
const PLANS: usize = 3;

struct Work {
    strips: Vec<Analyzer>,
    lifetime: Arc<Lifetime>,
}

impl Work {
    fn step(&mut self, stopping: bool) -> (bool, bool) {
        // Acquire before polling queues. Retirement guarantees no more writes.
        let retired = stopping || self.lifetime.retired.load(Ordering::Acquire);
        let mut busy = false;
        for strip in &mut self.strips {
            busy |= strip.step();
        }
        if retired && !busy {
            for strip in &mut self.strips {
                strip.finish();
            }
            self.lifetime.finished.store(true, Ordering::Release);
            return (false, true);
        }
        (busy, false)
    }
}

pub(super) struct Worker {
    plans: SyncSender<Work>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub(super) fn new() -> Option<Self> {
        let (plans, reader) = sync_channel::<Work>(PLANS);
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let thread = thread::Builder::new()
            .name("velto-levels".into())
            .spawn(move || {
                let mut work = Vec::with_capacity(PLANS);
                loop {
                    let stopping = done.load(Ordering::Acquire);
                    while work.len() < PLANS
                        && let Ok(plan) = reader.try_recv()
                    {
                        work.push(plan);
                    }
                    if stopping && work.is_empty() {
                        break;
                    }
                    let mut busy = false;
                    work.retain_mut(|plan| {
                        let (processed, finished) = plan.step(stopping);
                        busy |= processed || finished;
                        !finished
                    });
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

    pub(super) fn install(&self, strips: Vec<Analyzer>, lifetime: Arc<Lifetime>) -> bool {
        // On saturation keep exact device counters and flag incomplete peaks.
        self.plans.try_send(Work { strips, lifetime }).is_ok()
    }

    pub(super) fn running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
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
    meter: Option<Box<Meter>>,
}

impl Analyzer {
    pub(super) fn new(rate: u32, shared: Arc<Shared>, input: HeapCons<Packet>) -> Self {
        Self {
            rate,
            shared,
            input,
            epoch: 0,
            peak: 0.,
            meter: None,
        }
    }

    fn publish(&mut self, peak: f64) {
        self.peak = self.peak.max(peak as f32);
        self.shared.true_peak.store(
            u64::from(self.epoch) << 32 | u64::from(self.peak.to_bits()),
            Ordering::Release,
        );
    }

    fn finish(&mut self) {
        if let Some(meter) = self.meter.take() {
            self.publish(meter.finish());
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
            self.meter = None;
        }
        if block.gap {
            self.finish();
        }
        if block.frames != 0 {
            let meter = self
                .meter
                .get_or_insert_with(|| Box::new(Meter::new(self.rate)));
            for &frame in &block.samples[..block.frames] {
                meter.push(frame);
            }
            let peak = meter.true_peak_linear();
            self.publish(peak);
        }
        if block.end {
            self.finish();
        }
        true
    }
}

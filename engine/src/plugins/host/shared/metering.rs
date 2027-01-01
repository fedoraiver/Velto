//! Single-writer counters shared by the worker rack and the preview graph.
//! Consumers read absolute snapshots, never deltas accumulated by polling.
use super::{Acquire, AtomicU64, Mapping, Relaxed, Release, STAGES};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::atomic::fence;

#[cfg(test)]
mod tests;

const UNKNOWN: u64 = u64::MAX;
// Slot zero measures submission to dequeue once for the entire rack.
pub(super) type RackMeter = Meter<{ STAGES + 1 }>;

#[cfg(all(windows, target_arch = "x86_64", not(test)))]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}

#[cfg(all(target_os = "macos", target_arch = "aarch64", not(test)))]
pub(super) fn ticks() -> u64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a common monotonic origin for both processes. No allocation.
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC_RAW, &mut now) } != 0 {
        return 0;
    }
    (now.tv_sec as u64)
        .saturating_mul(tick_rate())
        .saturating_add(now.tv_nsec as u64)
}

#[cfg(all(target_os = "macos", target_arch = "aarch64", not(test)))]
pub(super) const fn tick_rate() -> u64 {
    1_000_000_000
}

// Instant has no wire representation. Only the request timestamp needs a
// common monotonic clock across the two Windows processes.
#[cfg(all(windows, target_arch = "x86_64", not(test)))]
pub(super) fn ticks() -> u64 {
    let mut ticks = 0;
    // SAFETY: the output is a writable, aligned LARGE_INTEGER.
    if unsafe { QueryPerformanceCounter(&mut ticks) } == 0 {
        return 0;
    }
    ticks.max(0) as u64
}

#[cfg(all(windows, target_arch = "x86_64", not(test)))]
pub(super) fn tick_rate() -> u64 {
    let mut rate = 0;
    // SAFETY: the output is a writable, aligned LARGE_INTEGER.
    if unsafe { QueryPerformanceFrequency(&mut rate) } == 0 {
        return 0;
    }
    rate.max(0) as u64
}

#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
fn queue_ns(submitted: u64, received: u64, rate: u64) -> u64 {
    if submitted == 0 || received < submitted || rate == 0 {
        return UNKNOWN;
    }
    let ns = u128::from(received - submitted) * 1_000_000_000 / u128::from(rate);
    u64::try_from(ns).unwrap_or(UNKNOWN)
}

#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[derive(Default)]
pub(in super::super) struct PacketTimings {
    ns: [u64; STAGES + 1],
    len: usize,
}

#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
impl PacketTimings {
    #[cfg(not(test))]
    pub(super) fn begin(&mut self, submitted: u64, rate: u64) {
        self.reset(queue_ns(submitted, ticks(), rate));
    }

    fn reset(&mut self, wait_ns: u64) {
        self.ns[0] = wait_ns;
        self.len = 1;
    }

    // The ordered rack invokes each processor exactly once per packet, even
    // when its format adapter internally splits a block for automation.
    pub(in super::super) fn push(&mut self, duration: std::time::Duration) {
        if let Some(value) = self.ns.get_mut(self.len) {
            *value = duration.as_nanos().try_into().unwrap_or(UNKNOWN);
        }
        self.len = self.len.saturating_add(1);
    }

    pub(super) fn values(&self) -> &[u64] {
        self.ns.get(..self.len).unwrap_or_default()
    }
}

#[derive(Default)]
#[repr(C)]
struct Times {
    total: AtomicU64,
    peak: AtomicU64,
    last: AtomicU64,
}

#[repr(C, align(64))]
pub(crate) struct Meter<const N: usize> {
    sequence: AtomicU64,
    generation: AtomicU64,
    width: AtomicU64,
    frames: AtomicU64,
    times: [Times; N],
}

impl<const N: usize> Default for Meter<N> {
    fn default() -> Self {
        Self {
            sequence: AtomicU64::new(0),
            generation: AtomicU64::new(0),
            width: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            times: std::array::from_fn(|_| Times::default()),
        }
    }
}

impl<const N: usize> Meter<N> {
    // Only the mapping's processor thread or the plan's owner publishes.
    // All fields are atomic, including when a child dies partway through.
    pub(crate) fn record(&self, generation: u64, frames: u32, ns: &[u64]) {
        let seq = self.sequence.load(Relaxed);
        if frames == 0
            || ns.is_empty()
            || ns.len() > N
            || seq & 1 != 0
            || (seq != 0 && !self.matches(generation, ns.len()))
        {
            return;
        }
        self.sequence.store(seq + 1, Relaxed);
        // Order the odd marker before the payload, and never wrap to a
        // previously sampled sequence, even on counter exhaustion.
        fence(Release);
        let Some(next) = seq.checked_add(2) else {
            return;
        };
        if seq == 0 {
            self.generation.store(generation, Relaxed);
            self.width.store(ns.len() as u64, Relaxed);
        }
        let frames = self.frames.load(Relaxed).saturating_add(u64::from(frames));
        self.frames.store(frames, Relaxed);
        for (slot, &elapsed) in self.times.iter().zip(ns) {
            let total = slot.total.load(Relaxed).saturating_add(elapsed);
            slot.total.store(total, Relaxed);
            slot.peak
                .store(slot.peak.load(Relaxed).max(elapsed), Relaxed);
            slot.last.store(elapsed, Relaxed);
        }
        self.sequence.store(next, Release);
    }

    fn matches(&self, generation: u64, width: usize) -> bool {
        self.generation.load(Relaxed) == generation && self.width.load(Relaxed) == width as u64
    }

    pub(crate) fn read(&self, generation: u64, width: usize) -> Option<Snapshot<N>> {
        if width == 0 || width > N {
            return None;
        }
        // Control thread only. A busy or interrupted writer yields unknown.
        for _ in 0..3 {
            let seq = self.sequence.load(Acquire);
            if seq == 0 || seq & 1 != 0 || !self.matches(generation, width) {
                continue;
            }
            let mut snapshot = Snapshot {
                calls: seq / 2,
                frames: self.frames.load(Relaxed),
                width,
                values: [Reading::default(); N],
            };
            for (reading, slot) in snapshot.values[..width].iter_mut().zip(&self.times) {
                reading.total = slot.total.load(Relaxed);
                reading.peak = slot.peak.load(Relaxed);
                reading.last = slot.last.load(Relaxed);
            }
            fence(Acquire);
            if self.sequence.load(Relaxed) == seq && !matches!(snapshot.frames, 0 | UNKNOWN) {
                return Some(snapshot);
            }
        }
        None
    }
}

#[derive(Clone, Copy, Default)]
struct Reading {
    total: u64,
    peak: u64,
    last: u64,
}

pub(crate) struct Snapshot<const N: usize> {
    calls: u64,
    frames: u64,
    width: usize,
    values: [Reading; N],
}

impl<const N: usize> Snapshot<N> {
    fn reading(&self, index: usize) -> Option<Reading> {
        let reading = *self.values[..self.width].get(index)?;
        (reading.total != UNKNOWN && reading.last <= reading.peak && reading.peak <= reading.total)
            .then_some(reading)
    }

    fn wall_ratio(&self, ns: u64, rate: u32) -> Option<f64> {
        (rate != 0).then(|| ns as f64 * f64::from(rate) / (self.frames as f64 * 1e9))
    }

    pub(crate) fn processing(&self, index: usize, rate: u32) -> Option<Value> {
        let reading = self.reading(index)?;
        Some(json!({
            "calls": self.calls, "frames": self.frames, "sample_rate": rate,
            "wall_ns": reading.total, "peak_wall_ns": reading.peak, "last_wall_ns": reading.last,
            "wall_over_audio": self.wall_ratio(reading.total, rate),
            "cpu_time_ns": null
        }))
    }
}

impl Snapshot<{ STAGES + 1 }> {
    pub(in super::super) fn queue_wait(&self) -> Option<Value> {
        let wait = self.reading(0)?;
        Some(json!({
            "packets": self.calls, "total_ns": wait.total, "peak_ns": wait.peak, "last_ns": wait.last
        }))
    }

    // Each stage saw the same frames. Charge the denominator once for the
    // whole rack, leaving the queue and the engine's dry fallback outside.
    fn rack_cost(&self, rate: u32) -> Option<(u64, f64)> {
        if self.width < 2 {
            return None;
        }
        let ns =
            (1..self.width).try_fold(0u64, |sum, i| sum.checked_add(self.reading(i)?.total))?;
        Some((ns, self.wall_ratio(ns, rate)?))
    }
}

// Rebuilt from the ready groups in a single listing. A new worker on the
// same track starts a new accounting period even when its instance ID survives.
#[derive(Default)]
pub(crate) struct TrackLoad {
    generations: BTreeSet<u64>,
    mapping_bytes: u64,
    incomplete: bool,
    wall_ns: u64,
    ratios: f64,
}

impl TrackLoad {
    pub(in super::super) fn include(
        &mut self,
        generation: u64,
        bytes: u32,
        rate: u32,
        timing: Option<&Snapshot<{ STAGES + 1 }>>,
    ) {
        if !self.generations.insert(generation) {
            return;
        }
        self.mapping_bytes = self.mapping_bytes.saturating_add(u64::from(bytes));
        let Some((ns, ratio)) = timing.and_then(|t| t.rack_cost(rate)) else {
            self.incomplete = true;
            return;
        };
        self.wall_ns = self.wall_ns.saturating_add(ns);
        self.ratios += ratio;
    }

    pub(crate) fn row(&self) -> Value {
        // Ratios cover each live generation's own frame history. They are
        // neither simultaneous CPU measurements nor additive peak values.
        let complete = !self.incomplete && !self.generations.is_empty() && self.wall_ns != UNKNOWN;
        json!({
            "host_generations": self.generations,
            "hosted_processing": complete.then(|| json!({
                "wall_ns": self.wall_ns, "sum_wall_over_audio": self.ratios, "cpu_time_ns": null
            })),
            "host_mapping_bytes": (self.mapping_bytes != UNKNOWN).then_some(self.mapping_bytes),
            "graph_generation": null, "graph_buffer_bytes": null, "sampled_graph_processing": null,
            "disk_read_bytes": null, "disk_write_bytes": null
        })
    }
}

impl Mapping {
    pub(in super::super) fn mapping_bytes(&self) -> u32 {
        self.layout.bytes()
    }

    pub(in super::super) fn processing(
        &self,
        generation: u64,
        stages: usize,
    ) -> Option<Snapshot<{ STAGES + 1 }>> {
        self.data()
            .processing
            .read(generation, stages.checked_add(1)?)
    }
}

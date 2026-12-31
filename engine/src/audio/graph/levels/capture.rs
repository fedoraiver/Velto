//! Device-side accumulation. No interpolation, locks, waits or allocation.
use super::{BLOCK, Reading, Shared, Stereo};
use crate::audio::loudness::meter::TAPS;
use crate::model::levels::{RMS_STEP_MS, RMS_WINDOW_MS};
use ringbuf::{HeapProd, traits::Producer};
use std::sync::{Arc, atomic::Ordering};

const HOPS: usize = (RMS_WINDOW_MS / RMS_STEP_MS) as usize;

/// One contiguous portion of a strip's post-fader signal. Future analyzers
/// consume this same bounded stream on the worker, never a second device tap.
#[derive(Clone, Copy)]
pub(super) struct Packet {
    pub epoch: u32,
    pub frames: usize,
    pub peak: f32,
    pub end: bool,
    pub gap: bool,
    pub samples: [Stereo; BLOCK],
}

struct Window {
    hop: usize,
    remaining: usize,
    energy: [f64; 2],
    history: [[f64; 2]; HOPS],
    next: usize,
    filled: usize,
}

impl Window {
    fn new(rate: u32) -> Self {
        let hop = ((u64::from(rate) * u64::from(RMS_STEP_MS) + 500) / 1000).max(1) as usize;
        Self {
            hop,
            remaining: hop,
            energy: [0.; 2],
            history: [[0.; 2]; HOPS],
            next: 0,
            filled: 0,
        }
    }

    fn advance(&mut self, n: usize, reading: &mut Reading) {
        self.remaining -= n;
        if self.remaining != 0 {
            return;
        }
        self.history[self.next] = std::mem::take(&mut self.energy);
        self.next = (self.next + 1) % HOPS;
        self.filled = (self.filled + 1).min(HOPS);
        self.remaining = self.hop;
        // Re-sum at hop boundaries. Subtracting an old hot bus from a
        // running total could erase quiet samples in the same window.
        let mut sum = [0.; 2];
        for [l, r] in &self.history[..self.filled] {
            sum[0] += l;
            sum[1] += r;
        }
        reading.rms = sum.map(|e: f64| (e / (self.hop * self.filled) as f64).sqrt() as f32);
    }

    fn measure(&mut self, mut samples: &mut [Stereo], reading: &mut Reading) -> f32 {
        let mut peak = 0_f32;
        let mut clipped = 0;
        while !samples.is_empty() {
            let (part, rest) = samples.split_at_mut(samples.len().min(self.remaining));
            for frame in part.iter_mut() {
                // Sanitize only the metering copy, in the same pass as RMS.
                *frame = frame.map(|x| if x.is_finite() { x } else { 0. });
                let [l, r] = *frame;
                let amplitude = l.abs().max(r.abs());
                peak = peak.max(amplitude);
                clipped += u64::from(amplitude > 1.);
                self.energy[0] += f64::from(l) * f64::from(l);
                self.energy[1] += f64::from(r) * f64::from(r);
            }
            self.advance(part.len(), reading);
            samples = rest;
        }
        reading.clipped_frames = reading.clipped_frames.saturating_add(clipped);
        reading.sample_peak = reading.sample_peak.max(peak);
        peak
    }

    fn silence(&mut self, mut frames: usize, reading: &mut Reading) {
        while frames != 0 {
            let n = frames.min(self.remaining);
            self.advance(n, reading);
            frames -= n;
        }
    }
}

pub(super) struct Tap {
    shared: Arc<Shared>,
    queue: HeapProd<Packet>,
    window: Window,
    reading: Reading,
    samples: [Stereo; BLOCK],
    written: usize,
    streaming: bool,
    gap: bool,
}

impl Tap {
    pub(super) fn new(rate: u32, shared: Arc<Shared>, queue: HeapProd<Packet>) -> Self {
        Self {
            shared,
            queue,
            window: Window::new(rate),
            reading: Reading::default(),
            samples: [[0.; 2]; BLOCK],
            written: 0,
            streaming: false,
            gap: false,
        }
    }

    pub(super) fn start(&mut self) {
        self.written = 0;
        let epoch = self.shared.reset.load(Ordering::Acquire);
        if epoch != self.reading.epoch {
            self.reading = Reading {
                epoch,
                rms: self.reading.rms,
                ..Default::default()
            };
            self.streaming = false;
            self.gap = false;
        }
    }

    pub(super) fn copy(&mut self, offset: usize, frames: &[Stereo]) {
        self.samples[self.written..offset].fill([0.; 2]);
        self.written = offset + frames.len();
        self.samples[offset..self.written].copy_from_slice(frames);
    }

    pub(super) fn publish(&mut self, frames: usize, active: bool) -> Reading {
        let peak = if self.written == 0 {
            self.window.silence(frames, &mut self.reading);
            0.
        } else {
            let samples = &mut self.samples[..frames];
            samples[self.written..].fill([0.; 2]);
            self.window.measure(samples, &mut self.reading)
        };
        // A single zero-extension closes the preceding signal. Never enqueue
        // an idle strip on every block or interpolate across a missing block.
        let end = !active || (peak == 0. && frames >= TAPS - 1);
        if peak != 0. || self.streaming {
            if self.written == 0 && !end {
                self.samples[..frames].fill([0.; 2]);
            }
            let packet = Packet {
                epoch: self.reading.epoch,
                frames: if peak == 0. && end { 0 } else { frames },
                peak,
                end,
                gap: self.gap,
                samples: self.samples,
            };
            self.gap = self.queue.try_push(packet).is_err();
            self.reading.incomplete |= self.gap;
        }
        self.streaming = !end && (self.streaming || peak != 0.);
        if !active {
            self.window.filled = 0;
            self.window.next = 0;
            self.window.energy = [0.; 2];
            self.window.remaining = self.window.hop;
            self.reading.rms = [0.; 2];
        }
        self.reading
    }
}

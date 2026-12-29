//! VST2 has a scalar parameter setter. Split at changes, then deliver MIDI
//! and a clock relative to that exact span. All storage is prepared at launch.
use super::{
    Host, Instance,
    abi::*,
    callback,
    midi::MidiBuffer,
    shared::{Block, FRAMES, POINTS, Point},
};
use crate::model::routing::AUX_OUTPUT_BUSES;
use std::{ptr::null_mut, sync::Arc};

const CHANNELS: usize = 2 * (1 + AUX_OUTPUT_BUSES);

impl Time {
    fn at(block: &Block, stage: usize, rate: u32, first: usize, changed: bool) -> Option<Self> {
        let ctx = block.contexts[stage];
        if ctx.project < 0
            || ctx.playing > 1
            || block.cycling > 1
            || !ctx.quarter.is_finite()
            || !ctx.bar.is_finite()
            || !ctx.tempo.is_finite()
            || ctx.tempo <= 0.
            || !(1..=i32::MAX as u32).contains(&ctx.numerator)
            || !(1..=i32::MAX as u32).contains(&ctx.denominator)
            || (block.cycling != 0
                && !(block.cycle_start >= 0.
                    && block.cycle_end.is_finite()
                    && block.cycle_end > block.cycle_start))
        {
            return None;
        }
        let offset = if ctx.playing == 1 { first as f64 } else { 0. };
        let rate = f64::from(rate);
        let quarter = ctx.quarter + offset * ctx.tempo / (60. * rate);
        let length = 4. * f64::from(ctx.numerator) / f64::from(ctx.denominator);
        let bar = ctx.bar + ((quarter - ctx.bar) / length).floor().max(0.) * length;
        // Transport changed, playing, cycling. Valid PPQ, tempo, bar, optional
        // cycle and meter. No wall clock, SMPTE or external MIDI clock.
        let flags = i32::from(changed)
            | ((ctx.playing as i32) << 1)
            | if block.cycling != 0 { 4 | (1 << 12) } else { 0 }
            | (1 << 9)
            | (1 << 10)
            | (1 << 11)
            | (1 << 13);
        Some(Self {
            sample: ctx.project as f64 + offset,
            rate,
            quarter,
            tempo: ctx.tempo,
            bar,
            cycle_start: block.cycle_start,
            cycle_end: block.cycle_end,
            numerator: ctx.numerator as i32,
            denominator: ctx.denominator as i32,
            flags,
            ..Default::default()
        })
    }
}

pub(in super::super) struct Processor {
    handle: Handle,
    host: Arc<Host>,
    stage: usize,
    set: Option<Set>,
    replace: Replace,
    automatable: Vec<bool>,
    changes: Vec<(usize, Point)>,
    midi: Option<Box<MidiBuffer>>,
    planes: Vec<[f32; FRAMES]>,
    running: bool,
    next: i64,
    project: i64,
    playing: u32,
    cycling: u32,
}

// SAFETY: the rack transfers exactly one processing handle per component.
// It gates state calls, joins this thread and only then closes the component.
unsafe impl Send for Processor {}

impl Processor {
    pub(super) fn new(instance: &Instance) -> Self {
        let handle = instance.plugin.handle;
        // SAFETY: checked on activation, before the processing thread exists.
        let (set, replace) = unsafe { ((*handle.raw).set, (*handle.raw).replace.unwrap()) };
        Self {
            handle,
            host: instance.plugin.host.clone(),
            stage: instance.stage,
            set,
            replace,
            automatable: instance.automatable.clone(),
            changes: Vec::with_capacity(POINTS),
            midi: instance.info.instrument.then(MidiBuffer::new),
            planes: vec![[0.; FRAMES]; 2 + 2 * instance.info.audio_outputs as usize],
            running: false,
            next: 0,
            project: 0,
            playing: 0,
            cycling: 0,
        }
    }

    fn configured(&self) -> bool {
        // SAFETY: the rack retains the effect. Check even without IOChanged
        // before lending any of the planes prepared for the approved layout.
        unsafe { self.host.configured(self.handle.raw) }
    }

    fn prepare(&mut self, block: &Block) -> bool {
        self.changes.clear();
        let mut previous = None;
        for (order, &point) in block.changes[..block.points as usize].iter().enumerate() {
            if usize::from(point.stage) != self.stage {
                continue;
            }
            if self.automatable.get(point.id as usize) != Some(&true) {
                return false;
            }
            // The scheduler emits lane-major points. Do not make a new
            // replacing call for every sample of a held value.
            let current = (point.id, point.offset, point.value as f32);
            if previous != Some(current) {
                self.changes.push((order, point));
            }
            previous = Some((point.id, point.offset + 1, point.value as f32));
        }
        self.changes
            .sort_unstable_by_key(|(order, p)| (p.offset, *order));
        for (i, &[l, r]) in block.samples[..block.frames as usize].iter().enumerate() {
            self.planes[0][i] = l;
            self.planes[1][i] = r;
        }
        for plane in &mut self.planes[2..] {
            plane[..block.frames as usize].fill(0.);
        }
        true
    }

    pub(in super::super) fn process(&mut self, block: &mut Block) -> bool {
        // Mapping::consume validates all counts, offsets and normalized values.
        let notes = &block.notes[..block.count as usize];
        if !self.configured() || !self.prepare(block) || !notes.is_sorted_by_key(|n| n.offset) {
            return false;
        }
        let ctx = block.contexts[self.stage];
        let reset = self.running && self.next != block.continuous;
        let changed = !self.running
            || reset
            || ctx.project != self.project
            || ctx.playing != self.playing
            || block.cycling != self.cycling;
        let (mut first, mut point, mut note) = (0, 0, 0);
        let frames = block.frames as usize;
        while first < frames {
            let Some(time) = Time::at(
                block,
                self.stage,
                self.host.rate,
                first,
                first == 0 && changed,
            ) else {
                return false;
            };
            let end = callback::timed(self.handle, &time, || {
                if !self.running {
                    self.handle.command(Op::Start, 0, 0);
                    self.running = true;
                }
                while let Some((_, p)) = self.changes.get(point)
                    && p.offset as usize == first
                {
                    let raw = self.handle.raw;
                    let index = p.id as i32;
                    let value = p.value as f32;
                    let set = self.set?;
                    // SAFETY: only validated, writable, automatable IDs reach here.
                    let write = || unsafe { set(raw, index, value) };
                    if let Some(slots) = self.host.writes.get() {
                        let read = || unsafe { (*raw).get.map(|get| get(raw, index)) };
                        slots.get(p.id as usize)?.apply(value, read, write);
                    } else {
                        write();
                    }
                    point += 1;
                }
                let end = self
                    .changes
                    .get(point)
                    .map_or(frames, |(_, p)| p.offset as usize);
                if let Some(midi) = &mut self.midi {
                    let start = note;
                    while note < notes.len() && (notes[note].offset as usize) < end {
                        note += 1;
                    }
                    if !midi.send(self.handle, &notes[start..note], first, first == 0 && reset) {
                        return None;
                    }
                }
                if !self.configured() {
                    return None;
                }
                let (src, dst) = self.planes.split_at_mut(2);
                let mut inputs = [src[0][first..].as_mut_ptr(), src[1][first..].as_mut_ptr()];
                let mut outputs = [null_mut(); CHANNELS];
                for (out, plane) in outputs.iter_mut().zip(dst) {
                    *out = plane[first..].as_mut_ptr();
                }
                // Some wrappers construct a slice even for a zero-input
                // instrument. Supply a valid channel table for length zero.
                let input = inputs.as_mut_ptr();
                // SAFETY: each declared channel has a distinct plane and the
                // validated half-open range is within the prepared block size.
                unsafe {
                    (self.replace)(
                        self.handle.raw,
                        input,
                        outputs.as_mut_ptr(),
                        (end - first) as i32,
                    )
                };
                Some(end)
            });
            let Some(end) = end else { return false };
            first = end;
        }
        if !self.configured() {
            return false;
        }
        for (bus, dest) in std::iter::once(&mut block.samples)
            .chain(&mut block.aux)
            .enumerate()
        {
            if self.host.outputs & (1 << bus) == 0 {
                dest[..frames].fill([0.; 2]);
                continue;
            }
            let channel = 2 + 2 * bus;
            for (i, out) in dest[..frames].iter_mut().enumerate() {
                let pair = [self.planes[channel][i], self.planes[channel + 1][i]];
                if !pair.iter().all(|s| s.is_finite()) {
                    return false;
                }
                *out = pair;
            }
        }
        self.next = block.continuous + i64::from(block.frames);
        self.project = ctx
            .project
            .saturating_add(i64::from(block.frames * ctx.playing));
        self.playing = ctx.playing;
        self.cycling = block.cycling;
        true
    }

    pub(in super::super) fn stop(&mut self) {
        if self.running {
            self.handle.command(Op::Stop, 0, 0);
            self.running = false;
        }
    }
}

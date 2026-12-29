//! VST2 has a scalar parameter setter. Split at changes, then deliver MIDI
//! and a clock relative to that exact span. All storage is prepared at launch.
use super::{
    Host, Instance,
    abi::*,
    callback,
    shared::{Block, FRAMES, NOTES, Note, POINTS, Point},
};
use crate::model::routing::AUX_OUTPUT_BUSES;
use std::{
    ptr::null_mut,
    sync::{Arc, atomic::Ordering},
};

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

struct MidiBuffer {
    list: Events,
    messages: [Midi; MAX_EVENTS],
    held: [Option<Note>; NOTES],
}

impl MidiBuffer {
    fn push(&mut self, note: Note, delta: u32) {
        // Packet validation bounds the channel, key and velocity. Each fragment
        // can add at most NOTES releases and NOTES incoming messages.
        self.messages[self.list.count as usize] = Midi {
            kind: 1,
            size: size_of::<Midi>() as i32,
            delta: delta as i32,
            data: [
                (if note.on == 1 { 0x90 } else { 0x80 }) | note.channel,
                note.key,
                note.velocity,
                0,
            ],
            ..Default::default()
        };
        self.list.count += 1;
    }

    fn send(&mut self, handle: Handle, notes: &[Note], first: usize, reset: bool) -> bool {
        self.list.count = 0;
        if reset {
            for i in 0..NOTES {
                if let Some(note) = self.held[i].take() {
                    self.push(
                        Note {
                            on: 0,
                            velocity: 0,
                            ..note
                        },
                        0,
                    );
                }
            }
        }
        for &note in notes {
            let Some(slot) = self.held.get_mut(note.id as usize) else {
                return false;
            };
            *slot = (note.on == 1).then_some(note);
            self.push(note, note.offset - first as u32);
        }
        let count = self.list.count as usize;
        if count == 0 {
            return true;
        }
        for (p, message) in self.list.items[..count].iter_mut().zip(&mut self.messages) {
            *p = message;
        }
        // SAFETY: messages and pointer table live through the following
        // replacing call. The effect may not retain them after that call.
        unsafe { handle.send(Op::Events, 0, 0, (&raw mut self.list).cast(), 0.) > 0 }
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
    latency: usize,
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
            midi: instance.info.instrument.then(|| {
                Box::new(MidiBuffer {
                    list: Events {
                        count: 0,
                        reserved: 0,
                        items: [null_mut(); MAX_EVENTS],
                    },
                    messages: [Midi::default(); MAX_EVENTS],
                    held: [None; NOTES],
                })
            }),
            planes: vec![[0.; FRAMES]; 2 + 2 * instance.info.audio_outputs as usize],
            latency: instance.info.latency_frames,
            running: false,
            next: 0,
            project: 0,
            playing: 0,
            cycling: 0,
        }
    }

    fn configured(&self) -> bool {
        let raw = self.handle.raw;
        // SAFETY: checked on the sole processing thread, outside dispatcher
        // calls. Never expose stale plane counts after a configuration change.
        !self.host.changed.load(Ordering::Acquire)
            && unsafe {
                (*raw).inputs == if self.midi.is_some() { 0 } else { 2 }
                    && (*raw).outputs == self.planes.len() as i32 - 2
                    && (*raw).params == self.automatable.len() as i32
                    && (*raw).latency as usize == self.latency
            }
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
                    // SAFETY: only validated, writable, automatable IDs reach here.
                    unsafe { self.set.unwrap()(self.handle.raw, p.id as i32, p.value as f32) };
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
                let input = if self.midi.is_some() {
                    null_mut()
                } else {
                    inputs.as_mut_ptr()
                };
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

//! VST2 has a scalar parameter setter. Split at changes, then deliver MIDI
//! and a clock relative to that exact span. All storage is prepared at launch.
use super::{
    Host, Instance,
    abi::*,
    callback,
    layout::{pair, pointers},
    midi::MidiBuffer,
    shared::{Block, FRAMES, POINTS, Packet, Point},
};
use crate::model::routing::{AUX_INPUT_BUSES, AUX_OUTPUT_BUSES};
use std::sync::Arc;

const INPUTS: usize = 2 * (1 + AUX_INPUT_BUSES);
const OUTPUTS: usize = 2 * (1 + AUX_OUTPUT_BUSES);

pub(in super::super) struct Processor {
    handle: Handle,
    host: Arc<Host>,
    stage: usize,
    automatable: Vec<bool>,
    changes: Vec<(usize, Point)>,
    midi: Option<Box<MidiBuffer>>,
    inputs: Vec<[f32; FRAMES]>,
    outputs: Vec<[f32; FRAMES]>,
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
        let io = instance
            .info
            .declared_io
            .expect("VST2 launch validated the pin counts");
        Self {
            handle: instance.plugin.handle,
            host: instance.plugin.host.clone(),
            stage: instance.stage,
            automatable: instance.automatable.clone(),
            changes: Vec::with_capacity(POINTS),
            midi: instance.info.instrument.then(MidiBuffer::new),
            inputs: vec![[0.; FRAMES]; io.inputs as usize],
            outputs: vec![[0.; FRAMES]; io.outputs as usize],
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
        let frames = block.frames as usize;
        // The request and response reuse block.aux. Copy every routed input
        // first and keep separate writable planes even for disconnected pins.
        for plane in self.inputs.iter_mut().chain(&mut self.outputs) {
            plane[..frames].fill(0.);
        }
        for (bus, source) in std::iter::once(&block.samples)
            .chain(&block.aux[..AUX_INPUT_BUSES])
            .enumerate()
        {
            let Some([left, right]) = pair(self.inputs.len(), self.host.inputs, bus) else {
                continue;
            };
            if left == right {
                for (i, &[l, r]) in source[..frames].iter().enumerate() {
                    self.inputs[left][i] = l.midpoint(r);
                }
            } else {
                for (i, &[l, r]) in source[..frames].iter().enumerate() {
                    self.inputs[left][i] = l;
                    self.inputs[right][i] = r;
                }
            }
        }
        true
    }

    pub(in super::super) fn process(&mut self, packet: &mut Packet) -> bool {
        // Mapping::consume validates all counts, offsets and normalized values.
        let block = &packet.block;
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
                packet,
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
                    if !self.configured() {
                        return None;
                    }
                }
                while let Some((_, p)) = self.changes.get(point)
                    && p.offset as usize == first
                {
                    let raw = self.handle.raw;
                    let index = p.id as i32;
                    let value = p.value as f32;
                    // SAFETY: the active configuration includes the setter address.
                    let set = unsafe { (*raw).set }?;
                    // SAFETY: only validated, writable, automatable IDs reach here.
                    let write = || unsafe { set(raw, index, value) };
                    if let Some(slots) = self.host.writes.get() {
                        let read = || unsafe { (*raw).get.map(|get| get(raw, index)) };
                        slots.get(p.id as usize)?.apply(value, read, write);
                    } else {
                        write();
                    }
                    if !self.configured() {
                        return None;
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
                let mut inputs = pointers::<INPUTS>(&mut self.inputs, first, end)?;
                let mut outputs = pointers::<OUTPUTS>(&mut self.outputs, first, end)?;
                // SAFETY: each declared channel has a distinct plane and the
                // validated half-open range is within the prepared block size.
                unsafe {
                    let replace = (*self.handle.raw).replace?;
                    replace(
                        self.handle.raw,
                        inputs.as_mut_ptr(),
                        outputs.as_mut_ptr(),
                        (end - first) as i32,
                    )
                };
                self.configured().then_some(end)
            });
            let Some(end) = end else { return false };
            first = end;
        }
        let block = &mut packet.block;
        for (bus, dest) in std::iter::once(&mut block.samples)
            .chain(&mut block.aux)
            .chain(&mut packet.extra_outputs)
            .enumerate()
        {
            let Some([left, right]) = pair(self.outputs.len(), self.host.outputs, bus) else {
                dest[..frames].fill([0.; 2]);
                continue;
            };
            for (i, out) in dest[..frames].iter_mut().enumerate() {
                let pair = [self.outputs[left][i], self.outputs[right][i]];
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

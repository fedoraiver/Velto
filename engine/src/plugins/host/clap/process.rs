//! Per-stage conversion of a validated shared packet. All variable storage
//! is reserved on the control thread, before this handle is published.
use super::{Range, abi::*};
use crate::plugins::host::shared::{Block, FRAMES, NOTES, POINTS};
use std::ptr::{null, null_mut};

enum Event {
    Parameter(Value),
    Key(Note),
}
impl Event {
    fn ptr(&self) -> *const Header {
        // Derive the pointer from the complete payload that the plugin reads.
        match self {
            Self::Parameter(v) => std::ptr::from_ref(v).cast(),
            Self::Key(n) => std::ptr::from_ref(n).cast(),
        }
    }
    fn header(&self) -> &Header {
        match self {
            Self::Parameter(v) => &v.header,
            Self::Key(n) => &n.header,
        }
    }
}
impl Header {
    fn new<T>(kind: u16, time: u32) -> Self {
        Self {
            size: size_of::<T>() as u32,
            time,
            space: 0,
            kind,
            flags: 0,
        }
    }
}

type Events = Vec<(usize, Event)>;

unsafe extern "C" fn size(input: *const Input) -> u32 {
    // SAFETY: process borrows an immutable event list for the call.
    unsafe { (&*(*input).ctx.cast::<Events>()).len() as u32 }
}
unsafe extern "C" fn get(input: *const Input, index: u32) -> *const Header {
    // SAFETY: all events start with the common header and live until return.
    unsafe {
        (&*(*input).ctx.cast::<Events>())
            .get(index as usize)
            .map_or(null(), |(_, e)| e.ptr())
    }
}
unsafe extern "C" fn reject_output(_: *const Output, _: *const Header) -> bool {
    // No output event sink or editor gesture permission in this host.
    false
}

fn fixed(value: f64) -> i64 {
    (value * 2_147_483_648.).round() as i64
}

fn transport(b: &Block, stage: usize) -> Transport {
    let ctx = b.contexts[stage];
    // The shared clock carries quarter positions (including loop endpoints),
    // tempo and meter. Do not advertise a seconds timeline without loop times.
    Transport {
        header: Header::new::<Transport>(9, 0),
        flags: 1 | 2 | 8 | (ctx.playing << 4) | (b.cycling << 6),
        beats: fixed(ctx.quarter),
        seconds: 0,
        tempo: ctx.tempo,
        tempo_inc: 0.,
        loop_start: fixed(b.cycle_start),
        loop_end: fixed(b.cycle_end),
        loop_start_seconds: 0,
        loop_end_seconds: 0,
        bar: fixed(ctx.bar),
        bar_number: ctx.bar_number,
        numerator: ctx.numerator as u16,
        denominator: ctx.denominator as u16,
    }
}

impl Audio {
    fn stereo(data: &mut [*mut f32; 2]) -> Self {
        Self {
            data32: data.as_mut_ptr(),
            data64: null_mut(),
            channels: 2,
            latency: 0,
            constant_mask: 0,
        }
    }
}

pub(in super::super) struct Processor {
    handle: Handle,
    stage: usize,
    instrument: bool,
    ranges: Vec<Range>,
    events: Events,
    running: bool,
    next: i64,
    steady: i64,
}

// SAFETY: this is the sole processing handle. Its owning instance and module
// outlive the scoped thread. State I/O uses the worker's existing gate.
unsafe impl Send for Processor {}

impl Processor {
    pub(super) fn new(handle: Handle, stage: usize, instrument: bool, ranges: Vec<Range>) -> Self {
        Self {
            handle,
            stage,
            instrument,
            ranges,
            events: Vec::with_capacity(POINTS + NOTES),
            running: false,
            next: 0,
            steady: 0,
        }
    }

    fn prepare(&mut self, block: &Block) -> bool {
        self.events.clear();
        for p in &block.changes[..block.points as usize] {
            if usize::from(p.stage) != self.stage {
                continue;
            }
            let Ok(index) = self.ranges.binary_search_by_key(&p.id, |r| r.id) else {
                return false;
            };
            let range = &self.ranges[index];
            if !range.automatable {
                return false;
            }
            let plain = (range.min + p.value * (range.max - range.min)).clamp(range.min, range.max);
            self.events.push((
                self.events.len(),
                Event::Parameter(Value {
                    header: Header::new::<Value>(5, p.offset.into()),
                    id: p.id,
                    cookie: null_mut(),
                    note_id: -1,
                    port: -1,
                    channel: -1,
                    key: -1,
                    value: if range.stepped { plain.trunc() } else { plain },
                }),
            ));
        }
        if self.instrument {
            for note in &block.notes[..block.count as usize] {
                self.events.push((
                    self.events.len(),
                    Event::Key(Note {
                        header: Header::new::<Note>(if note.on == 1 { 0 } else { 1 }, note.offset),
                        note_id: note.id,
                        port: 0,
                        channel: note.channel.into(),
                        key: note.key.into(),
                        velocity: f64::from(note.velocity) / 127.,
                    }),
                ));
            }
        }
        self.events
            .sort_unstable_by_key(|(index, e)| (e.header().time, *index));
        true
    }

    pub(in super::super) fn stop(&mut self) {
        if self.running {
            // SAFETY: runs exactly once after a successful start, before join.
            unsafe {
                ((*self.handle).stop.unwrap())(self.handle);
            }
            self.running = false;
        }
    }

    pub(in super::super) fn process(&mut self, block: &mut Block) -> bool {
        if !self.prepare(block) {
            return false;
        }
        let n = block.frames as usize;
        let mut left = [0f32; FRAMES];
        let mut right = [0f32; FRAMES];
        for (i, sample) in block.samples[..n].iter().enumerate() {
            [left[i], right[i]] = *sample;
        }
        let mut out_l = [0f32; FRAMES];
        let mut out_r = [0f32; FRAMES];
        let mut src = [left.as_mut_ptr(), right.as_mut_ptr()];
        let mut dst = [out_l.as_mut_ptr(), out_r.as_mut_ptr()];
        let input = Audio::stereo(&mut src);
        let mut output = Audio::stereo(&mut dst);
        let events = Input {
            ctx: (&raw const self.events).cast(),
            size,
            get,
        };
        let outgoing = Output {
            ctx: null_mut(),
            push: reject_output,
        };
        let clock = transport(block, self.stage);
        let process = Process {
            steady: self.steady,
            frames: block.frames,
            transport: &clock,
            inputs: if self.instrument { null() } else { &input },
            outputs: &mut output,
            input_count: u32::from(!self.instrument),
            output_count: 1,
            events: &events,
            outgoing: &outgoing,
        };
        // SAFETY: the plugin borrows the bounded local planes, event list and
        // clock only for this call. All audio-thread lifecycle calls stay here.
        unsafe {
            let plugin = &*self.handle;
            if !self.running {
                self.running = (plugin.start.unwrap())(self.handle);
                if !self.running {
                    return false;
                }
            } else if self.next != block.continuous {
                (plugin.reset.unwrap())(self.handle);
            }
            self.next = block.continuous + i64::from(block.frames);
            self.steady += i64::from(block.frames);
            if !(1..=4).contains(&(plugin.process.unwrap())(self.handle, &process)) {
                return false;
            }
        }
        for (i, sample) in block.samples[..n].iter_mut().enumerate() {
            if !out_l[i].is_finite() || !out_r[i].is_finite() {
                return false;
            }
            *sample = [out_l[i], out_r[i]];
        }
        true
    }
}

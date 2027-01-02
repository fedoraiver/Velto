//! Per-stage conversion of a validated shared packet. All variable storage
//! is reserved on the control thread, before this handle is published.
use super::{Range, abi::*, buffers::Buffers, ports::NoteTarget};
use crate::plugins::host::shared::{Block, NOTES, Note as KeyEvent, POINTS, Packet, mpe};
use std::{
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

enum Event {
    Parameter(Value),
    Key(Note),
    Expression(Expression),
    Midi(Midi),
}
impl Event {
    fn ptr(&self) -> *const Header {
        // Derive the pointer from the complete payload that the plugin reads.
        match self {
            Self::Parameter(v) => std::ptr::from_ref(v).cast(),
            Self::Key(n) => std::ptr::from_ref(n).cast(),
            Self::Expression(e) => std::ptr::from_ref(e).cast(),
            Self::Midi(m) => std::ptr::from_ref(m).cast(),
        }
    }
    fn header(&self) -> &Header {
        match self {
            Self::Parameter(v) => &v.header,
            Self::Key(n) => &n.header,
            Self::Expression(e) => &e.header,
            Self::Midi(m) => &m.header,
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
    (value * ffi::CLAP_BEATTIME_FACTOR as f64).round() as i64
}

fn transport(b: &Block, stage: usize) -> Transport {
    let ctx = b.contexts[stage];
    // The shared clock carries quarter positions (including loop endpoints),
    // tempo and meter. Do not advertise a seconds timeline without loop times.
    Transport {
        header: Header::new::<Transport>(ffi::CLAP_EVENT_TRANSPORT as u16, 0),
        flags: (ffi::CLAP_TRANSPORT_HAS_TEMPO
            | ffi::CLAP_TRANSPORT_HAS_BEATS_TIMELINE
            | ffi::CLAP_TRANSPORT_HAS_TIME_SIGNATURE) as u32
            | ctx
                .playing
                .wrapping_mul(ffi::CLAP_TRANSPORT_IS_PLAYING as u32)
            | b.cycling
                .wrapping_mul(ffi::CLAP_TRANSPORT_IS_LOOP_ACTIVE as u32),
        song_pos_beats: fixed(ctx.quarter),
        song_pos_seconds: 0,
        tempo: ctx.tempo,
        tempo_inc: 0.,
        loop_start_beats: fixed(b.cycle_start),
        loop_end_beats: fixed(b.cycle_end),
        loop_start_seconds: 0,
        loop_end_seconds: 0,
        bar_start: fixed(ctx.bar),
        bar_number: ctx.bar_number,
        tsig_num: ctx.numerator as u16,
        tsig_denom: ctx.denominator as u16,
    }
}

pub(in super::super) struct Processor {
    handle: Handle,
    stage: usize,
    notes: Option<NoteTarget>,
    buffers: Buffers,
    restart: Arc<AtomicBool>,
    ranges: Vec<Range>,
    events: Events,
    members: mpe::Members,
    running: bool,
    next: i64,
    steady: i64,
}

// SAFETY: this is the sole processing handle. Its owning instance and module
// outlive the scoped thread. State I/O uses the worker's existing gate.
unsafe impl Send for Processor {}

impl Processor {
    pub(super) fn new(
        handle: Handle,
        stage: usize,
        notes: Option<NoteTarget>,
        buffers: Buffers,
        ranges: Vec<Range>,
        restart: Arc<AtomicBool>,
    ) -> Self {
        let capacity = match notes {
            None => 0,
            Some(NoteTarget::Clap(_)) => 4 * NOTES,
            Some(NoteTarget::Midi(_)) => mpe::MESSAGES,
        };
        Self {
            handle,
            stage,
            notes,
            buffers,
            restart,
            ranges,
            events: Vec::with_capacity(POINTS + capacity),
            members: mpe::Members::default(),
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
                    header: Header::new::<Value>(
                        ffi::CLAP_EVENT_PARAM_VALUE as u16,
                        p.offset.into(),
                    ),
                    param_id: p.id,
                    cookie: null_mut(),
                    note_id: -1,
                    port_index: -1,
                    channel: -1,
                    key: -1,
                    value: if range.stepped { plain.trunc() } else { plain },
                }),
            ));
        }
        if let Some(target) = self.notes {
            let events = &mut self.events;
            if self.running
                && self.next != block.continuous
                && let NoteTarget::Midi(port) = target
            {
                self.members.reset(|data| {
                    let midi = Midi::new(port, 0, data);
                    events.push((events.len(), Event::Midi(midi)));
                });
            }
            let notes = &block.notes[..block.count as usize];
            match target {
                NoteTarget::Clap(port) => {
                    for note in notes {
                        if note.kind != KeyEvent::EXPRESSION {
                            events.push((events.len(), Event::Key(Note::new(port, note))));
                        }
                        Expression::visit(port, note, |e| {
                            events.push((events.len(), Event::Expression(e)));
                        });
                    }
                }
                NoteTarget::Midi(port) => {
                    if !self.members.send(notes, |offset, data| {
                        let event = Midi::new(port, offset, data);
                        events.push((events.len(), Event::Midi(event)));
                    }) {
                        return false;
                    }
                }
            }
        }
        self.events
            .sort_unstable_by_key(|(index, e)| (e.header().time, *index));
        true
    }

    pub(in super::super) fn stop_sounds(&mut self) {
        // SAFETY: reset is required at creation. The rack is still active
        // and this is its sole processing thread, between process calls.
        unsafe { ((*self.handle).reset.unwrap())(self.handle) };
        self.members = mpe::Members::default();
        self.next = 0;
    }

    pub(in super::super) fn stop(&mut self) {
        if self.running {
            // SAFETY: runs exactly once after a successful start, before join.
            unsafe {
                ((*self.handle).stop_processing.unwrap())(self.handle);
            }
            self.running = false;
        }
    }

    pub(in super::super) fn process(&mut self, packet: &mut Packet) -> bool {
        let block = &mut packet.block;
        if self.restart.load(Ordering::Acquire) || !self.prepare(block) {
            return false;
        }
        let n = block.frames as usize;
        let Some((inputs, outputs)) = self.buffers.prepare(n, &block.samples, &packet.aux) else {
            return false;
        };
        let events = Input {
            ctx: (&raw const self.events).cast_mut().cast(),
            size: Some(size),
            get: Some(get),
        };
        let outgoing = Output {
            ctx: null_mut(),
            try_push: Some(reject_output),
        };
        let clock = transport(block, self.stage);
        let process = Process {
            steady_time: self.steady,
            frames_count: block.frames,
            transport: &clock,
            audio_inputs: if inputs.is_empty() {
                null()
            } else {
                inputs.as_ptr()
            },
            audio_outputs: outputs.as_mut_ptr(),
            audio_inputs_count: inputs.len() as u32,
            audio_outputs_count: outputs.len() as u32,
            in_events: &events,
            out_events: &outgoing,
        };
        // SAFETY: the plugin borrows the preallocated planes, event list and
        // clock only for this call. All audio-thread lifecycle calls stay here.
        unsafe {
            let plugin = &*self.handle;
            if !self.running {
                self.running = (plugin.start_processing.unwrap())(self.handle);
                if !self.running {
                    return false;
                }
            } else if self.next != block.continuous {
                (plugin.reset.unwrap())(self.handle);
            }
            self.next = block.continuous + i64::from(block.frames);
            self.steady += i64::from(block.frames);
            if self.restart.load(Ordering::Acquire)
                || !(ffi::CLAP_PROCESS_CONTINUE as i32..=ffi::CLAP_PROCESS_SLEEP as i32)
                    .contains(&(plugin.process.unwrap())(self.handle, &process))
                || self.restart.load(Ordering::Acquire)
            {
                return false;
            }
        }
        self.buffers.write(n, &mut block.samples, &mut packet.aux)
    }
}

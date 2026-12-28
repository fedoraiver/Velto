//! Compile project identity and event admission on the owner thread. Each
//! fragment reuses the same note storage, including live releases at offset 0.
use super::{Block, Channel, Graph, Instrument, MAX_VOICES, Note, Plan, Project, Status, live};
use crate::plugins::host::shared::{NOTES, Note as Event};

pub(super) struct Clock {
    project: Project,
    position: u64,
    beat: f64,
    playing: bool,
    cycle: Option<(f64, f64)>,
}
impl Clock {
    pub(super) fn set(&mut self, start: Option<u64>, rate: f64) {
        self.playing = start.is_some();
        if let Some(frame) = start {
            self.position = frame;
            self.beat = self.project.beat_at_frame(frame, rate);
        } else {
            self.position = self.project.frame_at(self.beat, rate)
        }
    }
    pub(super) fn fill(&self, b: &mut Block) {
        let p = &self.project;
        b.project = self.position as i64;
        b.playing = u32::from(self.playing);
        b.tempo = p.tempo_at(self.beat);
        b.quarter = p.quarter_at(self.beat);
        b.bar = p.quarter_at(p.bar_start(p.bar_position(self.beat).0));
        (b.numerator, b.denominator) = p.meter_at(self.beat);
        if let Some((begin, end)) = self.cycle {
            b.cycling = 1;
            b.cycle_start = begin;
            b.cycle_end = end;
        }
    }
}

impl Graph {
    pub(in super::super) fn attach(&mut self, mut plan: Plan, state: &Status) {
        for channel in &mut self.nodes.channels {
            if plan.silent.contains(&channel.track) {
                let mut midi = Midi::new();
                midi.instrument = true;
                midi.silent = true;
                channel.host_midi = Some(Box::new(midi));
            }
            for (i, slot) in channel.inserts.iter_mut().enumerate() {
                if let Some(endpoint) = plan.endpoints.remove(&(channel.track, i)) {
                    let midi = channel
                        .host_midi
                        .get_or_insert_with(|| Box::new(Midi::new()));
                    midi.instrument |= endpoint.instrument;
                    channel.buffered = true;
                    slot.worker = Some(Box::new(endpoint));
                }
            }
        }
        let project = plan.project;
        let cycle = state.looping.then(|| {
            let end = if state.loop_end == 0. {
                project.beats()
            } else {
                state.loop_end
            };
            (
                project.quarter_at(state.loop_start),
                project.quarter_at(end),
            )
        });
        self.nodes.host_clock = Some(Box::new(Clock {
            project,
            position: 0,
            beat: state.beat,
            playing: false,
            cycle,
        }));
    }
}

const VOICES: usize = MAX_VOICES + live::POLYPHONY;
const _: () = assert!(VOICES <= NOTES / 2);
pub(super) struct Midi {
    pub(super) instrument: bool,
    pub(super) silent: bool,
    pub(super) overflow: bool,
    pub(super) count: usize,
    pub(super) events: [Event; NOTES],
    pub(super) rewind: bool,
    held: [Option<Event>; VOICES],
    live: u64,
}

impl Midi {
    fn new() -> Self {
        Self {
            instrument: false,
            silent: false,
            overflow: false,
            count: 0,
            events: [Event::default(); NOTES],
            rewind: false,
            held: [None; VOICES],
            live: 0,
        }
    }
    fn push(&mut self, e: Event) {
        if self.count == NOTES {
            // A truncated gesture must not leave a held note in the worker.
            self.overflow = true;
            return;
        }
        self.events[self.count] = e;
        self.count += 1;
    }
    fn release(&mut self, id: usize, offset: u32) {
        if let Some(note) = self.held[id].take() {
            self.push(Event {
                offset,
                on: 0,
                velocity: 0,
                ..note
            });
        }
    }
    fn hold(&mut self, id: usize, channel: u8, n: &Note, offset: u32) {
        let event = Event {
            key: n.midi,
            velocity: n.velocity,
            channel,
            id: id as i32,
            offset,
            on: 1,
        };
        self.held[id] = Some(event);
        self.push(event);
    }
    pub(super) fn begin(&mut self, start: Option<u64>, frames: usize, source: &Instrument) {
        self.count = 0;
        self.live = 0;
        if self.rewind || start.is_none() {
            for i in 0..MAX_VOICES {
                self.release(i, 0)
            }
            self.rewind = false;
        }
        let Some(start) = start else { return };
        let end = start + frames as u64;
        for (id, voice) in source.voices.iter().enumerate() {
            let first = voice.notes.partition_point(|n| n.note.end <= start);
            let notes = &voice.notes[first..];
            if notes.first().is_none_or(|n| n.note.start >= start) {
                self.release(id, 0)
            }
            for scheduled in notes {
                let n = &scheduled.note;
                if n.start >= end || self.overflow {
                    break;
                }
                if self.held[id].is_none() {
                    self.hold(
                        id,
                        source.channel.unwrap_or(1) - 1,
                        n,
                        n.start.saturating_sub(start) as u32,
                    )
                }
                if n.end < end {
                    self.release(id, (n.end - start) as u32)
                }
            }
        }
    }
    pub(super) fn finish(&mut self) {
        for i in 0..live::POLYPHONY {
            if self.live & (1 << i) == 0 {
                self.release(MAX_VOICES + i, 0)
            }
        }
        // Unstable slice sorting has no allocator fallback. A release at the
        // same offset precedes reusing a note ID.
        self.events[..self.count].sort_unstable_by_key(|e| (e.offset, e.on, e.id));
    }
}

impl Channel {
    pub(in super::super) fn live_note(
        &mut self,
        id: usize,
        channel: u8,
        n: Note,
        fresh: bool,
    ) -> bool {
        let Some(midi) = &mut self.host_midi else {
            return false;
        };
        if n.end == u64::MAX {
            midi.live |= 1 << id;
            let slot = MAX_VOICES + id;
            if fresh {
                midi.release(slot, 0)
            }
            if midi.held[slot].is_none() {
                midi.hold(slot, channel, &n, 0)
            }
        }
        midi.instrument
    }
}

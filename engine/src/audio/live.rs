//! Live input has its own voice budget. The control thread owns every string
//! and reserves space for a matching release before admitting a press.
use super::controls::{Expression, Overrides};
use super::{Graph, Note, Sound, graph::Channel};
use crate::{format::MAX_ID_BYTES, model::Project};
use ringbuf::{
    HeapCons, HeapProd, HeapRb,
    traits::{Consumer, Observer, Split},
};

mod input;
pub(crate) use crate::model::live::MAX_VOICES as POLYPHONY;
use input::Held;
// Leave room to silence each slot individually after its normal key-up.
const CAPACITY: usize = POLYPHONY * 5;

// Project identifiers are bounded ASCII without NUL. Copy the ID into
// the event so a newer plan can resolve it even after a track reorder.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TrackId([u8; MAX_ID_BYTES]);

impl TrackId {
    pub(super) fn new(name: &str) -> Self {
        let mut id = [0; MAX_ID_BYTES];
        id[..name.len()].copy_from_slice(name.as_bytes());
        Self(id)
    }
}

#[derive(Clone, Copy)]
struct Voice {
    track: TrackId,
    route: Option<usize>,
    note: Note,
    age: u64,
    fresh: bool,
    pitch_age: f64,
    channel: u8,
    controls: Overrides,
}

#[derive(Clone, Copy)]
enum Event {
    Start(usize, Voice),
    Stop { slots: u64, cancel: bool },
    Silence { slots: u64 },
    Adjust { slots: u64, controls: Overrides },
}

// A released slot can still be sounding until the consumer replaces it or
// finishes its envelope. Keep the last destination past the end of the hold.
#[derive(Clone, Copy, Default)]
struct LastStart {
    track: Option<TrackId>,
    position: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Input {
    held: Vec<Held>,
    chains: super::midi_chain::Live,
    pub(super) published: u64,
    reserved: usize,
    starts: Vec<LastStart>,
    events: Option<HeapProd<Event>>,
    rate: f64,
}

pub(super) struct Voices {
    pub(super) monitor: triple_buffer::Output<Option<super::capture::Monitor>>,
    pub(super) received: u64,
    slots: [Option<Voice>; POLYPHONY],
    events: HeapCons<Event>,
}

pub(super) fn queue(
    rate: f64,
    monitor: triple_buffer::Output<Option<super::capture::Monitor>>,
) -> (Input, Voices) {
    let (events, receiver) = HeapRb::new(CAPACITY).split();
    (
        Input {
            held: vec![],
            chains: Default::default(),
            published: 0,
            reserved: 0,
            starts: vec![LastStart::default(); POLYPHONY],
            events: Some(events),
            rate,
        },
        Voices {
            monitor,
            received: 0,
            slots: [None; POLYPHONY],
            events: receiver,
        },
    )
}

impl Voices {
    pub(super) fn active(&self) -> bool {
        self.monitor.output_buffer().is_some() || self.slots.iter().any(Option::is_some)
    }

    pub(super) fn pending_count(&self) -> usize {
        self.events.occupied_len()
    }

    #[cfg(test)]
    pub(super) fn begin_block(&mut self, graph: &Graph, changed: bool, rate: f64) {
        self.begin_block_through(graph, changed, rate, self.pending_count());
    }

    // The device snapshots the queue before reading graph commands. It may
    // extend that snapshot through a matching cut, never through a later key.
    pub(super) fn begin_block_through(
        &mut self,
        graph: &Graph,
        changed: bool,
        rate: f64,
        count: usize,
    ) {
        if (self.monitor.update() || changed)
            && let Some(monitor) = self.monitor.output_buffer_mut()
        {
            monitor.resolve(graph);
        }
        if changed {
            for voice in self.slots.iter_mut().flatten() {
                voice.route = graph.routes.get(&voice.track).copied();
            }
        }
        // Limit work even if a producer keeps adding events while we drain.
        for _ in 0..count.min(CAPACITY) {
            let Some(event) = self.events.try_pop() else {
                break;
            };
            self.received = self.received.wrapping_add(1);
            match event {
                Event::Start(slot, mut voice) => {
                    voice.route = graph.routes.get(&voice.track).copied();
                    self.slots[slot] = Some(voice);
                }
                Event::Stop { slots, cancel } => self.for_slots(slots, |slot| {
                    let Some(voice) = slot else { return };
                    // A cancelled attack has no tail. A normal queued tap still
                    // needs its first fragment, including on a hosted track.
                    if cancel && voice.fresh {
                        *slot = None;
                    } else {
                        voice.note.end = voice.age + (0.012 * rate).round().max(1.) as u64;
                    }
                }),
                Event::Silence { slots } => self.for_slots(slots, |slot| *slot = None),
                Event::Adjust { slots, controls } => self.for_slots(slots, |slot| {
                    if let Some(voice) = slot {
                        voice.controls = controls;
                    }
                }),
            }
        }
    }

    fn for_slots(&mut self, mut slots: u64, mut apply: impl FnMut(&mut Option<Voice>)) {
        while slots != 0 {
            let slot = slots.trailing_zeros() as usize;
            slots &= slots - 1;
            apply(&mut self.slots[slot]);
        }
    }

    pub(super) fn render(&mut self, rate: f64, frames: usize, channels: &mut [Channel]) {
        if let Some(monitor) = self.monitor.output_buffer_mut() {
            monitor.render(frames, channels);
        }
        for (id, slot) in self.slots.iter_mut().enumerate() {
            let Some(voice) = slot else { continue };
            let count = (voice.note.end - voice.age).min(frames as u64) as usize;
            if let Some(target) = voice.route.and_then(|i| channels[i].note_target) {
                let channel = &mut channels[target.slot];
                if !channel.live_note(id, target.channel(voice.channel), voice.note, voice.fresh) {
                    let (input, controls) = channel.live_input(frames, voice.channel);
                    for (i, frame) in input[..count].iter_mut().enumerate() {
                        let age = voice.age + i as u64;
                        let expression = controls
                            .map_or(Expression::default(), |block| block[i])
                            .overlay(voice.controls);
                        let value = voice.note.sample(age, voice.pitch_age, rate)
                            * voice.note.gain
                            * expression.gain(age, rate);
                        voice.pitch_age += expression.pitch_ratio();
                        frame[0] += value;
                        frame[1] += value;
                    }
                }
            } else {
                voice.pitch_age +=
                    count as f64 * Expression::default().overlay(voice.controls).pitch_ratio();
            }
            voice.fresh = false;
            voice.age += count as u64;
            if voice.age == voice.note.end {
                *slot = None;
            }
        }
    }
}

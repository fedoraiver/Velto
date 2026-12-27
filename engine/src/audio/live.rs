//! Live input has its own voice budget. The control thread owns every string
//! and reserves space for a matching release before admitting a press.
use super::{Graph, Note, Sound, graph::Channel};
use crate::{format::MAX_ID_BYTES, model::Project};
use ringbuf::{
    HeapCons, HeapProd, HeapRb,
    traits::{Consumer, Observer, Producer, Split},
};

pub(crate) const POLYPHONY: usize = 64;
const CAPACITY: usize = POLYPHONY * 4;

#[derive(PartialEq, Eq)]
pub(crate) struct Trigger {
    pub connection: u64,
    pub source: String,
    pub window: String,
    pub id: String,
}

pub(crate) struct Held {
    pub trigger: Trigger,
    pub track: String,
    pub channel: u8,
    pub note: u8,
    pub velocity: u8,
}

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
}

struct Event {
    slot: usize,
    start: Option<Voice>,
}

pub(crate) struct Input {
    held: [Option<Held>; POLYPHONY],
    events: HeapProd<Event>,
    reserved: usize,
    rate: f64,
}

pub(super) struct Voices {
    slots: [Option<Voice>; POLYPHONY],
    events: HeapCons<Event>,
}

pub(super) fn queue(rate: f64) -> (Input, Voices) {
    let (events, receiver) = HeapRb::new(CAPACITY).split();
    (
        Input {
            held: std::array::from_fn(|_| None),
            events,
            reserved: 0,
            rate,
        },
        Voices {
            slots: [None; POLYPHONY],
            events: receiver,
        },
    )
}

impl Input {
    pub(crate) fn len(&self) -> usize {
        self.held.iter().flatten().count()
    }

    pub(crate) fn held(&self, trigger: &Trigger) -> Option<&Held> {
        self.held.iter().flatten().find(|h| h.trigger == *trigger)
    }

    // Each scheduled press owns a voice and two queue entries. Immediate
    // input must leave these available until the scheduler starts or cancels it.
    fn capacity_for(&self, count: usize) -> Result<(), &'static str> {
        let active = self.len();
        if active + self.reserved + count > POLYPHONY {
            return Err("Live voice limit reached.");
        }
        if self.events.vacant_len() < active + 2 * (self.reserved + count) {
            return Err("Live input queue full.");
        }
        Ok(())
    }

    pub(crate) fn reserve(&mut self, count: usize) -> Result<(), &'static str> {
        self.capacity_for(count)?;
        self.reserved += count;
        Ok(())
    }

    pub(crate) fn unreserve(&mut self) {
        self.reserved -= 1;
    }

    pub(crate) fn press(&mut self, held: Held, sound: Sound) -> Result<&Held, &'static str> {
        self.capacity_for(1)?;
        let slot = self
            .held
            .iter()
            .position(Option::is_none)
            .ok_or("Live voice limit reached.")?;
        let voice = Voice {
            track: TrackId::new(&held.track),
            route: None,
            note: Note::new(0, u64::MAX, held.note, held.velocity, sound, self.rate),
            age: 0,
        };
        self.events
            .try_push(Event {
                slot,
                start: Some(voice),
            })
            .map_err(|_| "Live input queue full.")?;
        Ok(self.held[slot].insert(held))
    }

    pub(crate) fn release(&mut self, matches: impl Fn(&Held) -> bool) -> usize {
        let mut released = 0;
        for (slot, item) in self.held.iter_mut().enumerate() {
            if item.as_ref().is_some_and(&matches) {
                // Space was reserved at admission and is never offered to another press.
                assert!(self.events.try_push(Event { slot, start: None }).is_ok());
                *item = None;
                released += 1;
            }
        }
        released
    }

    pub(super) fn reconcile(&mut self, project: &Project) {
        self.release(|h| !project.tracks.iter().any(|t| t.id == h.track));
    }
}

impl Voices {
    pub(super) fn active(&self) -> bool {
        self.slots.iter().any(Option::is_some)
    }

    pub(super) fn begin_block(&mut self, graph: &Graph, changed: bool, rate: f64) {
        if changed {
            for voice in self.slots.iter_mut().flatten() {
                voice.route = graph.routes.get(&voice.track).copied();
            }
        }
        // Limit work even if a producer keeps adding events while we drain.
        for _ in 0..self.events.occupied_len() {
            let Some(event) = self.events.try_pop() else {
                break;
            };
            let slot = &mut self.slots[event.slot];
            if let Some(mut voice) = event.start {
                voice.route = graph.routes.get(&voice.track).copied();
                *slot = Some(voice);
            } else if let Some(voice) = slot {
                voice.note.end = voice.age + (0.012 * rate).round().max(1.) as u64;
            }
        }
    }

    pub(super) fn render(&mut self, rate: f64, frames: usize, channels: &mut [Channel]) {
        for slot in &mut self.slots {
            let Some(voice) = slot else { continue };
            let count = (voice.note.end - voice.age).min(frames as u64) as usize;
            if let Some(route) = voice.route {
                for (i, frame) in channels[route].input(frames)[..count]
                    .iter_mut()
                    .enumerate()
                {
                    let value = voice.note.sample(voice.age + i as u64, rate) * voice.note.gain;
                    frame[0] += value;
                    frame[1] += value;
                }
            }
            voice.age += count as u64;
            if voice.age == voice.note.end {
                *slot = None;
            }
        }
    }
}

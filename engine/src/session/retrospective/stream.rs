use super::{Owner, Transport};
use crate::model::{live::MidiAction, midi_ports::MidiPortEvent};
use crate::session::midi::controls::{Control, Kind};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

// Match the ordinary live take limit. The port manager admits at most 32
// streams. Packets contain neither heap-backed MIDI data nor source strings.
pub(super) const LIMIT: usize = 16_384;

#[derive(Clone, Copy)]
pub(super) struct Stamp {
    pub sequence: u64,
    pub arrived: Instant,
    pub us: u64,
    pub beat: Option<f64>,
    pub run: u64,
}

#[derive(Clone, Copy)]
pub(super) enum Message {
    Press(u8, u8),
    Release(u8),
    Control(Control),
    Panic,
}

impl Message {
    fn read(event: &MidiPortEvent) -> Option<Self> {
        use MidiAction::*;
        let channel = event.channel;
        let control = |kind, value| {
            Self::Control(Control {
                channel,
                kind,
                value,
            })
        };
        let (&status, data) = event.bytes.split_first()?;
        if channel != (status & 15) + 1 || data.len() > 2 || data.iter().any(|&v| v > 127) {
            return None;
        }
        Some(match (event.action, status >> 4, data) {
            (NoteOn, 9, &[key, velocity @ 1..=127]) => Self::Press(key, velocity),
            (NoteOff, 8, &[key, _]) | (NoteOff, 9, &[key, 0]) => Self::Release(key),
            (Cc, 11, &[cc @ 0..=119, value]) => control(Kind::Cc(cc), value.into()),
            (PitchBend, 14, &[lo, hi]) => {
                control(Kind::Bend, ((hi as i16) << 7 | lo as i16) - 8192)
            }
            (Aftertouch, 13, &[value]) => control(Kind::Pressure, value.into()),
            (Panic, 11, &[120 | 123, _]) => Self::Panic,
            _ => return None,
        })
    }
}

pub(super) struct Packet {
    pub stamp: Stamp,
    pub channel: u8,
    pub message: Message,
}

// Only successful project edits have receipts. Identity includes a generated
// occurrence ID because deleting a clip can free its local name for reuse.
pub(super) struct Receipt {
    pub revision: u64,
    pub track: String,
    pub uid: String,
    pub pattern: String,
    pub note: String,
    pub first: Stamp,
    pub before: Option<u64>,
    pub floor: u64,
    pub through: u64,
}

pub(super) struct Stream {
    pub owner: Owner,
    pub port: String,
    pub events: VecDeque<Packet>,
    pub latest: Option<Stamp>,
    pub run: u64,
    pub cut: Option<Instant>,
    since: Instant,
    applied: VecDeque<Receipt>,
    undone: Vec<Receipt>,
}

impl Stream {
    pub fn new(owner: Owner, port: &str, since: Instant) -> Self {
        Self {
            owner,
            since,
            port: port.to_owned(),
            events: VecDeque::new(),
            latest: None,
            run: 0,
            cut: None,
            applied: VecDeque::new(),
            undone: Vec::new(),
        }
    }

    pub fn clear(&mut self, now: Instant) {
        self.events.clear();
        self.latest = None;
        self.cut = None;
        self.applied.clear();
        self.undone.clear();
        // Never readmit a packet still waiting in the driver's queue.
        self.since = now;
    }

    pub fn transition(&mut self, state: &Transport, now: Instant) {
        if state.playing || self.events.back().is_some_and(|p| p.stamp.beat.is_some()) {
            self.since = now;
            self.end_run(now);
        }
    }

    fn end_run(&mut self, at: Instant) {
        if self.latest.is_some_and(|s| s.run == self.run) {
            self.cut = Some(at);
        }
        self.run += 1;
    }

    pub fn push(
        &mut self,
        event: &MidiPortEvent,
        arrived: Instant,
        state: &Transport,
        window: Duration,
    ) {
        if arrived < self.since || self.port != event.port {
            return;
        }
        let Some(message) = Message::read(event) else {
            return;
        };
        let beat = state.playing.then_some(state.beat);
        if let Some(last) = self.events.back().map(|p| p.stamp) {
            if arrived < last.arrived
                || event.sequence <= last.sequence
                || event.timestamp_us < last.us
            {
                // A reversed device clock cannot be spliced onto the old stream.
                self.clear(arrived);
                return;
            }
            if last.run == self.run && (last.beat.is_some() != beat.is_some() || beat < last.beat) {
                self.end_run(arrived);
            }
        }
        let stamp = Stamp {
            sequence: event.sequence,
            arrived,
            us: event.timestamp_us,
            beat,
            run: self.run,
        };
        if self.events.len() == LIMIT {
            self.evict();
        }
        self.events.push_back(Packet {
            stamp,
            channel: event.channel,
            message,
        });
        if matches!(message, Message::Press(..)) {
            self.latest = Some(stamp);
            self.cut = None;
        }
        self.expire(arrived, window);
    }

    fn evict(&mut self) {
        let Some(event) = self.events.pop_front() else {
            return;
        };
        let seq = event.stamp.sequence;
        if self.latest.is_some_and(|s| s.sequence == seq) {
            self.latest = None;
        }
        while self.applied.front().is_some_and(|r| r.through <= seq) {
            self.applied.pop_front();
        }
        while self.undone.last().is_some_and(|r| r.through <= seq) {
            self.undone.pop();
        }
    }

    pub fn expire(&mut self, now: Instant, window: Duration) {
        let Some(last) = self.events.back().map(|p| p.stamp) else {
            return;
        };
        while self.events.front().is_some_and(|p| {
            now.saturating_duration_since(p.stamp.arrived) > window
                || Duration::from_micros(last.us - p.stamp.us) > window
        }) {
            self.evict();
        }
    }

    pub fn receipt(&self) -> Option<&Receipt> {
        self.applied.back()
    }

    pub fn can_recover(&self) -> bool {
        self.latest
            .is_some_and(|s| self.receipt().is_none_or(|r| s.sequence > r.through))
    }

    pub fn can_prepend(&self) -> bool {
        !self.can_recover()
            && self.latest.is_some()
            && self.receipt().and_then(|r| r.before).is_some_and(|before| {
                self.events
                    .front()
                    .is_some_and(|p| p.stamp.sequence <= before)
            })
    }

    pub fn commit(&mut self, receipt: Receipt) {
        self.undone.clear();
        self.applied.push_back(receipt);
    }

    pub fn history(&mut self, id: u64, redo: bool) {
        if redo && self.undone.last().is_some_and(|r| r.revision == id) {
            self.applied.push_back(self.undone.pop().unwrap());
        } else if !redo && self.applied.back().is_some_and(|r| r.revision == id) {
            self.undone.push(self.applied.pop_back().unwrap());
        }
    }
}

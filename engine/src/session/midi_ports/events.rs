//! One bounded queue per input. The callback never talks to the session.
use crate::model::{
    live::{MidiAction, MidiInput},
    midi_ports::MidiPortEvent,
};
use ringbuf::{
    HeapCons, HeapProd, HeapRb,
    traits::{Consumer, Observer, Producer, Split},
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

const QUEUE: usize = 256;

struct Packet {
    arrived: Instant,
    timestamp_us: u64,
    action: MidiAction,
    bytes: [u8; 3],
    len: usize,
}

pub(super) struct Sink {
    tx: HeapProd<Packet>,
    overflow: Arc<AtomicBool>,
}

pub(super) struct Stream {
    rx: HeapCons<Packet>,
    overflow: Arc<AtomicBool>,
}

pub(super) fn queue() -> (Sink, Stream) {
    let (tx, rx) = HeapRb::new(QUEUE).split();
    let overflow = Arc::new(AtomicBool::new(false));
    (
        Sink {
            tx,
            overflow: overflow.clone(),
        },
        Stream { rx, overflow },
    )
}

impl Sink {
    pub fn receive(&mut self, timestamp_us: u64, data: &[u8]) {
        self.receive_at(Instant::now(), timestamp_us, data);
    }

    pub(super) fn receive_at(&mut self, arrived: Instant, timestamp_us: u64, data: &[u8]) {
        use MidiAction::*;
        let Some((&status, payload)) = data.split_first() else {
            return;
        };
        if payload.iter().take(2).any(|b| *b > 127) {
            return;
        }
        let action = match (status >> 4, payload) {
            (8, [_, _]) | (9, [_, 0]) => NoteOff,
            (9, [_, _]) => NoteOn,
            (11, [120 | 123, _]) => Panic,
            (11, [0..=119, _]) => Cc,
            (12, [_]) => ProgramChange,
            (13, [_]) => Aftertouch,
            (14, [_, _]) => PitchBend,
            _ => return,
        };
        let mut bytes = [0; 3];
        bytes[..data.len()].copy_from_slice(data);
        if self
            .tx
            .try_push(Packet {
                arrived,
                timestamp_us,
                action,
                bytes,
                len: data.len(),
            })
            .is_err()
        {
            // Dropping even a single note-off makes the held state unreliable.
            self.overflow.store(true, Ordering::Release);
        }
    }
}

impl Stream {
    pub fn disconnected(&self) -> bool {
        !self.rx.write_is_held()
    }

    pub fn overflowed(&self) -> bool {
        self.overflow.load(Ordering::Acquire)
    }

    pub fn pending(&self) -> usize {
        self.rx.occupied_len()
    }

    pub fn pending_through(&self, cutoff: Instant) -> usize {
        // Arrivals on one callback are monotonic. Snapshot both halves of a
        // wrapped ring together without removing newer packets.
        let (first, second) = self.rx.as_slices();
        let mut count = 0;
        for packets in [first, second] {
            if packets.last().is_some_and(|p| p.arrived > cutoff) {
                return count + packets.partition_point(|p| p.arrived <= cutoff);
            }
            count += packets.len();
        }
        count
    }

    pub fn arrival(&self) -> Option<Instant> {
        self.rx.first().map(|packet| packet.arrived)
    }

    pub fn pop(
        &mut self,
        port: &str,
        stream: u64,
        sequence: u64,
    ) -> Option<(Instant, MidiPortEvent)> {
        let packet = self.rx.try_pop()?;
        Some((
            packet.arrived,
            MidiPortEvent {
                sequence,
                port: port.into(),
                stream,
                timestamp_us: packet.timestamp_us,
                channel: 1 + (packet.bytes[0] & 15),
                action: packet.action,
                bytes: packet.bytes[..packet.len].to_vec(),
            },
        ))
    }
}

pub(super) fn message(event: &MidiPortEvent, targets: &[String]) -> MidiInput {
    let mut input = raw_message(event, targets);
    if input.controller == Some(64) {
        // A live pedal release follows the original selection. Recording
        // receives the unmodified CC value, including half-pedal positions.
        if event.bytes[2] < 64 {
            input.action = MidiAction::NoteOff;
            input.controller = None;
            input.channel = None;
            input.targets = None;
            input.value = None;
        } else {
            input.release_value = Some(0);
        }
    }
    input
}

pub(in crate::session) fn raw_message(event: &MidiPortEvent, targets: &[String]) -> MidiInput {
    use MidiAction::*;
    let first = event.bytes[1];
    let action = event.action;
    let trigger_id = match event.action {
        NoteOff | NoteOn => Some(format!("key-{first}")),
        Panic => None,
        Cc => Some(format!("cc-{first}")),
        _ => Some(format!("{action:?}")),
    };
    let attack = !matches!(action, NoteOff | Panic);
    MidiInput {
        action,
        time_us: Some(event.timestamp_us),
        source: event.port.clone(),
        window: Some(format!("channel-{}", event.channel)),
        trigger_id,
        channel: attack.then_some(event.channel),
        target: None,
        targets: attack.then(|| targets.to_vec()),
        note: (action == NoteOn).then_some(first),
        notes: None,
        velocity: (action == NoteOn).then(|| event.bytes[2]),
        controller: (action == Cc).then_some(first),
        value: match action {
            Cc => Some(event.bytes[2].into()),
            Aftertouch => Some(first.into()),
            PitchBend => Some(((event.bytes[2] as i16) << 7 | first as i16) - 8192),
            _ => None,
        },
        program: (action == ProgramChange).then_some(first),
        release_value: None,
    }
}

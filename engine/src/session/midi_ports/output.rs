//! MIDI 1.0 receivers cannot distinguish owners of the same key. Send one
//! attack and release it only after the last owner lifts. Never broadcast a
//! channel panic to clean up a single source.
use super::{Outcome, backend::SendMidi, invalid};
use crate::model::live::{MidiAction, MidiInput};
use std::{collections::BTreeMap, sync::Arc};

const LIMIT: usize = 256;

// Status byte including channel, plus key or controller where applicable.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Address(u8, u8);

impl Address {
    fn note(self) -> bool {
        self.0 >> 4 == 9
    }

    fn idle(self) -> Option<i16> {
        match (self.0 >> 4, self.1) {
            (9 | 13 | 14, _) | (11, 64) => Some(0),
            (11, 7 | 11) => Some(127),
            // Program and arbitrary CCs have no universal reset value.
            _ => None,
        }
    }

    fn send(self, device: &mut dyn SendMidi, value: i16) -> Result<(), String> {
        let Self(status, key) = self;
        match status >> 4 {
            9 if value == 0 => device.send(&[status - 16, key, 0]),
            12 | 13 => device.send(&[status, value as u8]),
            14 => {
                let raw = value + 8192;
                device.send(&[status, (raw & 127) as u8, (raw >> 7) as u8])
            }
            _ => device.send(&[status, key, value as u8]),
        }
    }
}

fn messages(input: &MidiInput) -> Vec<(Address, i16)> {
    use MidiAction::*;
    let ch = input.channel.unwrap() - 1;
    match input.action {
        NoteOn | Chord => input
            .pitches()
            .iter()
            .map(|&key| (Address(0x90 | ch, key), input.velocity.unwrap().into()))
            .collect(),
        Cc => vec![(
            Address(0xb0 | ch, input.controller.unwrap()),
            input.value.unwrap(),
        )],
        Sustain => vec![(Address(0xb0 | ch, 64), 127)],
        ProgramChange => vec![(Address(0xc0 | ch, 0), input.program.unwrap().into())],
        Aftertouch => vec![(Address(0xd0 | ch, 0), input.value.unwrap())],
        PitchBend => vec![(Address(0xe0 | ch, 0), input.value.unwrap())],
        Panic | NoteOff => unreachable!(),
    }
}

struct Hold {
    connection: u64,
    input: Arc<MidiInput>,
    address: Address,
    value: i16,
}

impl Hold {
    fn same_source(&self, connection: u64, input: &MidiInput) -> bool {
        self.connection == connection
            && self.input.source == input.source
            && self.input.window == input.window
    }

    fn replaces(&self, connection: u64, input: &MidiInput, address: Address) -> bool {
        !address.note()
            && self.address == address
            && self.same_source(connection, input)
            && self.input.held() == input.held()
            && (!input.held() || input.trigger_id == self.input.trigger_id)
    }
}

pub(super) struct Output {
    device: Box<dyn SendMidi>,
    held: Vec<Hold>,
}

impl Output {
    pub fn new(device: Box<dyn SendMidi>) -> Self {
        Self {
            device,
            held: vec![],
        }
    }

    // The receiver can still be sounding after key-up while sustain is down.
    // Other latched controller values can remain in the ownership table forever.
    pub(super) fn has_notes(&self) -> bool {
        self.held.iter().any(|hold| {
            let Address(status, key) = hold.address;
            hold.address.note() || (status >> 4 == 11 && key == 64 && hold.value >= 64)
        })
    }

    pub fn repeated(&self, connection: u64, input: &MidiInput) -> Option<MidiInput> {
        self.held
            .iter()
            .find(|h| {
                h.same_source(connection, input)
                    && h.input.held()
                    && h.input.trigger_id == input.trigger_id
            })
            .map(|h| (*h.input).clone())
    }

    pub fn check(&self, connection: u64, input: &MidiInput) -> Outcome<()> {
        if input.controller >= Some(120) {
            return Err(invalid("Channel-mode CCs cannot be sent to MIDI outputs."));
        }
        let additional = messages(input)
            .into_iter()
            .filter(|(address, _)| {
                !self
                    .held
                    .iter()
                    .any(|h| h.replaces(connection, input, *address))
            })
            .count();
        if self.held.len() + additional > LIMIT {
            return Err(("busy", "MIDI output ownership limit reached.".into()));
        }
        Ok(())
    }

    fn current(&self, address: Address) -> Option<i16> {
        let mut values = self
            .held
            .iter()
            .rev()
            .filter(|h| h.address == address)
            .map(|h| h.value);
        if address.0 >> 4 == 11 && address.1 == 64 {
            // A second source lifting its pedal cannot cancel a held pedal.
            values.max()
        } else {
            values.next()
        }
    }

    pub fn press(&mut self, connection: u64, input: &MidiInput) -> Result<(), String> {
        let input = Arc::new(input.clone());
        for (address, value) in messages(&input) {
            let sounding = address.note() && self.current(address).is_some();
            self.held
                .retain(|h| !h.replaces(connection, &input, address));
            self.held.push(Hold {
                connection,
                input: input.clone(),
                address,
                value,
            });
            if !sounding {
                let value = self.current(address).unwrap();
                address.send(&mut *self.device, value)?;
            }
        }
        Ok(())
    }

    pub fn release(&mut self, matches: &impl Fn(u64, &MidiInput) -> bool) -> Result<usize, String> {
        let mut removed = BTreeMap::new();
        let mut count = 0;
        self.held.retain(|h| {
            if !matches(h.connection, &h.input) {
                return true;
            }
            count += 1;
            removed.insert(h.address, h.input.release_value.map(i16::from));
            false
        });
        let mut error = None;
        for (address, release) in removed {
            let remaining = self.current(address);
            if address.note() && remaining.is_some() {
                continue;
            }
            if let Some(value) = remaining.or(release).or_else(|| address.idle())
                && let Err(e) = address.send(&mut *self.device, value)
            {
                error = Some(e);
            }
        }
        error.map_or(Ok(count), Err)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        let _ = self.release(&|_, _| true);
    }
}

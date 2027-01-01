//! The native driver is reached only from the local picker or an opted-in session.
use super::events::Sink;
use crate::model::midi_ports::{Direction, MidiPort};
use midir::{MidiIO, MidiInput, MidiInputPort, MidiOutput, MidiOutputConnection, MidiOutputPort};
use sha2::{Digest, Sha256};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::mpsc::{self, Receiver},
};

#[cfg(any(target_os = "macos", test))]
mod coremidi;

pub(super) type Scan = Result<Vec<MidiPort>, String>;

pub(super) trait Backend {
    fn scan(&self) -> Scan;
    fn monitor(&self) -> Receiver<Scan>;
    fn input(&self, id: &str, sink: Sink) -> Result<Box<dyn FnOnce()>, String>;
    fn output(&self, id: &str) -> Result<Box<dyn SendMidi>, String>;
}

pub(super) trait SendMidi {
    fn send(&mut self, data: &[u8]) -> Result<(), String>;
}

pub(super) struct Native;

fn endpoint(direction: Direction, native_id: String, name: String) -> MidiPort {
    let kind = match direction {
        Direction::Input => "in",
        Direction::Output => "out",
    };
    // A name alone is ambiguous, and some operating systems reuse addresses.
    let hash = Sha256::digest(format!("{native_id}\0{name}"));
    MidiPort {
        id: format!("midi:{kind}:{hash:x}"),
        name,
        direction,
        connected: false,
        targets: vec![],
    }
}

// Some driver errors (including WinRT discovery failures) panic inside midir.
fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err("MIDI driver failed.".into()))
}

fn inputs() -> Result<MidiInput, String> {
    MidiInput::new("Velto input").map_err(|e| e.to_string())
}

fn outputs() -> Result<MidiOutput, String> {
    MidiOutput::new("Velto output").map_err(|e| e.to_string())
}

// Discovery, hot-plug checks and the last lookup before connect must all
// apply the same identity and availability rules.
fn ports<D: MidiIO>(
    device: &D,
    direction: Direction,
    address: fn(&D::Port) -> String,
) -> impl Iterator<Item = (D::Port, MidiPort)> {
    let ports = device.ports().into_iter().map(move |port| {
        let id = address(&port);
        let name = device.port_name(&port).ok();
        (port, id, name)
    });
    #[cfg(not(target_os = "macos"))]
    let ports = ports.filter_map(|(port, id, name)| Some((port, id, name?)));
    #[cfg(target_os = "macos")]
    let ports = coremidi::available(ports, direction, coremidi::online);
    ports.map(move |(port, id, name)| (port, endpoint(direction, id, name)))
}

impl Backend for Native {
    fn monitor(&self) -> Receiver<Scan> {
        // OS enumeration can wait for a driver. Never stall live event
        // delivery for a periodic hot-plug check.
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("midi-monitor".into())
            .spawn(move || {
                let _ = tx.send(Native.scan());
            });
        rx
    }

    fn scan(&self) -> Result<Vec<MidiPort>, String> {
        guarded(|| {
            let input = inputs()?;
            let output = outputs()?;
            Ok(ports(&input, Direction::Input, MidiInputPort::id)
                .map(|(_, port)| port)
                .chain(ports(&output, Direction::Output, MidiOutputPort::id).map(|(_, port)| port))
                .collect())
        })
    }

    fn input(&self, id: &str, sink: Sink) -> Result<Box<dyn FnOnce()>, String> {
        guarded(|| {
            let input = inputs()?;
            let port = ports(&input, Direction::Input, MidiInputPort::id)
                .find_map(|(port, found)| (found.id == id).then_some(port))
                .ok_or("MIDI input unavailable.")?;
            // midir otherwise accumulates segmented SysEx in the CoreMIDI
            // callback. Velto consumes only MIDI 1.0 channel messages.
            #[cfg(target_os = "macos")]
            let input = {
                let mut input = input;
                input.ignore(midir::Ignore::All);
                input
            };
            let connection = input
                .connect(
                    &port,
                    "Velto",
                    |time, bytes, sink| sink.receive(time, bytes),
                    sink,
                )
                .map_err(|e| e.to_string())?;
            let close: Box<dyn FnOnce()> = Box::new(move || {
                let _ = guarded(|| Ok(connection.close()));
            });
            Ok(close)
        })
    }

    fn output(&self, id: &str) -> Result<Box<dyn SendMidi>, String> {
        guarded(|| {
            let output = outputs()?;
            let port = ports(&output, Direction::Output, MidiOutputPort::id)
                .find_map(|(port, found)| (found.id == id).then_some(port))
                .ok_or("MIDI output unavailable.")?;
            let connection = output.connect(&port, "Velto").map_err(|e| e.to_string())?;
            Ok(Box::new(NativeOutput(Some(connection))) as Box<dyn SendMidi>)
        })
    }
}

struct NativeOutput(Option<MidiOutputConnection>);

impl SendMidi for NativeOutput {
    fn send(&mut self, data: &[u8]) -> Result<(), String> {
        guarded(|| {
            self.0
                .as_mut()
                .unwrap()
                .send(data)
                .map_err(|e| e.to_string())
        })
    }
}

impl Drop for NativeOutput {
    fn drop(&mut self) {
        if let Some(connection) = self.0.take() {
            let _ = guarded(|| Ok(connection.close()));
        }
    }
}

#[cfg(test)]
#[test]
fn identity_includes_direction_address_and_name() {
    let id =
        |direction, address: &str, name: &str| endpoint(direction, address.into(), name.into()).id;
    let original = id(Direction::Output, "A", "Keys");
    assert_ne!(original, id(Direction::Input, "A", "Keys"));
    assert_ne!(original, id(Direction::Output, "B", "Keys"));
    assert_ne!(original, id(Direction::Output, "A", "Pads"));
}

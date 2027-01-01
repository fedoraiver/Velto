//! MIDI device snapshots, local input preferences and the bounded pre-routing stream.
use crate::live::MidiAction;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A consistent cut of the input history and the open input connections.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct MidiPage {
    pub events: Vec<MidiPortEvent>,
    pub cursor: u64,
    pub head: u64,
    pub streams: BTreeMap<String, u64>,
    pub truncated: bool,
    pub more: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Input,
    Output,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MidiPort {
    pub id: String,
    pub name: String,
    pub direction: Direction,
    pub connected: bool,
    pub targets: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct MidiPorts {
    pub enabled: bool,
    /// Direct access from the verified desktop, independent of shared port IDs.
    pub desktop: bool,
    /// The desktop may request automatic connection. The engine rechecks ownership.
    pub auto_connect: bool,
    /// Local input preferences, visible only to the verified desktop.
    pub remembered: Vec<RememberedInput>,
    pub os_virtual_ports: bool,
    pub create_virtual_port: bool,
    pub ports: Vec<MidiPort>,
    pub console: Option<MidiConsole>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct MidiConsole {
    pub input: String,
    /// Keep the confirmed name reserved across a change of endpoint ID.
    pub input_name: String,
    pub output: String,
    pub protocol: String,
    pub connected: bool,
    pub error: Option<String>,
    /// Zero-based index of the first track in the bank.
    pub bank: usize,
    /// One-based strip numbers.
    pub touched: Vec<u8>,
    /// Transient track gains in thousandths of a decibel.
    pub preview: BTreeMap<String, i32>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct RememberedInput {
    pub name: String,
    pub targets: Vec<String>,
    pub reconnect: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MidiPortEvent {
    pub sequence: u64,
    pub port: String,
    /// Identifies one uninterrupted input connection.
    pub stream: u64,
    /// Backend clock in microseconds. Compare only within the same stream.
    pub timestamp_us: u64,
    pub channel: u8,
    pub action: MidiAction,
    /// One complete MIDI 1.0 channel message, including the status byte.
    pub bytes: Vec<u8>,
}

// A generic MIDI name can also describe a virtual cable or a control surface.
// Match only known performance endpoints on first use. Once the user chooses
// an input explicitly, its exact, unique name takes precedence.
pub fn performance_input(port: &MidiPort) -> bool {
    if port.direction != Direction::Input {
        return false;
    }
    let name = port.name.trim().to_ascii_lowercase();
    let model = name.strip_prefix("arturia ").unwrap_or(&name);
    let words: Vec<_> = model.split_whitespace().collect();
    matches!(
        words.as_slice(),
        [
            "kl" | "keylab",
            "essential",
            "49" | "61" | "88",
            "mk3",
            "midi"
        ] | ["usb", "midi", "keyboard"]
            | ["midi", "keyboard"]
    )
}

//! Session-only MIDI devices and the bounded, pre-routing input stream.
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
    #[serde(default)]
    pub desktop: bool,
    /// The desktop may request automatic connection. The engine rechecks ownership.
    #[serde(default)]
    pub auto_connect: bool,
    /// Local input preferences, visible only to the verified desktop.
    #[serde(default)]
    pub remembered: Vec<RememberedInput>,
    pub os_virtual_ports: bool,
    pub create_virtual_port: bool,
    pub ports: Vec<MidiPort>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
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

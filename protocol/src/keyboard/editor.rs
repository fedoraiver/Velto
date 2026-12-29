//! Private channel between an engine and the desktop it launched.
//! Neither direction carries input events. No WebSocket operation accepts these types.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write},
};

pub const DESKTOP_CHALLENGE: &str = "velto-desktop-challenge";

/// Only the engine's child can send these replies over its inherited stdout.
/// A new WebSocket receives a fresh challenge, including after reconnect.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum DesktopReply {
    Connected(u128),
    /// The keyboard's independent socket can only play or record MIDI.
    MidiConnected(u128),
    Bindings(Vec<Shortcut>),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub instance: String,
    pub generation: u64,
    pub revision: u64,
    pub desktop: u64,
    pub track: Option<String>,
    pub clip: Option<String>,
    pub playing: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

// Compare the settings received by sync with the engine's current copy.
// This is a change detector only. The inherited pipes establish identity.
pub fn settings_id(desktop: &serde_json::Value) -> u64 {
    let mut hash = DefaultHasher::new();
    desktop.hash(&mut hash);
    hash.finish()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum History {
    Undo,
    Redo,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shortcut {
    pub action: History,
    // Normalized Windows VK or scan code, modifier bits and physical flag.
    // Zero terminates sequences shorter than the keyboard model's eight steps.
    pub steps: [u32; 8],
}

pub const MAX_SHORTCUTS: usize = 64;
const LIMIT: usize = 16 * 1024;

pub fn write(w: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let data = serde_json::to_vec(value)?;
    if data.len() > LIMIT {
        return Err(io::Error::other("Editor binding message too large"));
    }
    w.write_all(&(data.len() as u32).to_le_bytes())?;
    w.write_all(&data)?;
    w.flush()
}

pub fn read<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<T> {
    let mut size = [0; 4];
    r.read_exact(&mut size)?;
    let size = u32::from_le_bytes(size) as usize;
    if !(1..=LIMIT).contains(&size) {
        return Err(io::Error::other("Invalid editor binding message size"));
    }
    let mut data = vec![0; size];
    r.read_exact(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_connection_and_binding_replies_have_distinct_frames() {
        let mut bytes = Vec::new();
        let connection = DesktopReply::Connected(u128::MAX);
        let keyboard = DesktopReply::MidiConnected(u128::MAX - 1);
        let bindings = DesktopReply::Bindings(Vec::new());
        write(&mut bytes, &connection).unwrap();
        write(&mut bytes, &keyboard).unwrap();
        write(&mut bytes, &bindings).unwrap();
        let mut frames = bytes.as_slice();
        assert_eq!(read::<DesktopReply>(&mut frames).unwrap(), connection);
        assert_eq!(read::<DesktopReply>(&mut frames).unwrap(), keyboard);
        assert_eq!(read::<DesktopReply>(&mut frames).unwrap(), bindings);
        assert!(frames.is_empty());
    }
}

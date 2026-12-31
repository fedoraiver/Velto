//! Validate declarations while the instance is inactive. Port IDs identify
//! declarations. Process buffers and note events use the enumeration index.
use super::abi::{AudioPort, Header, Midi, Note, NotePort};
use crate::plugins::host::shared;
use std::ffi::CStr;

const MAIN: u32 = 1;
const CLAP: u32 = 1;
const MIDI: u32 = 2;
pub(super) const DIALECTS: u32 = CLAP | MIDI;

pub(super) fn direction(input: bool) -> &'static str {
    if input { "input" } else { "output" }
}

pub(super) fn reserve<T>(len: usize) -> Result<Vec<T>, String> {
    let mut items = Vec::new();
    items
        .try_reserve_exact(len)
        .map_err(|_| "Cannot allocate CLAP port storage")?;
    Ok(items)
}

pub(super) fn unique(ids: &mut [u32], kind: &str) -> Result<(), String> {
    ids.sort_unstable();
    if let Some(pair) = ids.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(format!("Duplicate CLAP {kind} port ID {}", pair[0]));
    }
    Ok(())
}

pub(super) struct Declaration {
    pub id: u32,
    pub channels: usize,
}

impl AudioPort {
    pub(super) fn validate(
        &self,
        input: bool,
        index: u32,
        kind: &CStr,
    ) -> Result<Declaration, String> {
        let side = direction(input);
        if self.id == u32::MAX {
            return Err(format!("Invalid CLAP {side} port ID at index {index}"));
        }
        if (self.flags & MAIN != 0) != (index == 0) {
            return Err(format!(
                "Invalid CLAP {side} port {index}. Only port 0 must be marked main"
            ));
        }
        let channels = self.channels;
        if !matches!(channels, 1 | 2)
            || (!kind.is_empty() && kind != if channels == 1 { c"mono" } else { c"stereo" })
        {
            return Err(format!(
                "Unsupported CLAP {side} port {index} with {channels} channels. Expected mono or stereo with a matching port type"
            ));
        }
        Ok(Declaration {
            id: self.id,
            channels: channels as usize,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoteTarget {
    Clap(i16),
    Midi(u16),
}

impl Note {
    pub(super) fn new(port: i16, note: &shared::Note) -> Self {
        Self {
            header: Header::new::<Self>(if note.on == 1 { 0 } else { 1 }, note.offset),
            note_id: note.id,
            port,
            channel: note.channel.into(),
            key: note.key.into(),
            velocity: f64::from(note.velocity) / 127.,
        }
    }
}

impl Midi {
    pub(super) fn new(port: u16, note: &shared::Note) -> Self {
        // MIDI interprets a zero-velocity note-on as a release.
        let (status, velocity) = if note.on == 1 {
            (0x90, note.velocity.max(1))
        } else {
            (0x80, note.velocity)
        };
        Self {
            header: Header::new::<Self>(10, note.offset),
            port,
            data: [status | note.channel, note.key, velocity],
        }
    }
}

impl NoteTarget {
    pub(super) fn select(
        instrument: bool,
        inputs: u32,
        outputs: u32,
        mut get: impl FnMut(u32) -> Result<NotePort, String>,
    ) -> Result<Option<Self>, String> {
        if outputs != 0 {
            return Err("CLAP note outputs are unsupported".into());
        }
        if !instrument && inputs != 0 {
            return Err("CLAP effects with note inputs are unsupported".into());
        }
        // MIDI event port indices are unsigned 16-bit. Native note indices
        // are signed and cannot use the upper half of that range.
        if inputs > u32::from(u16::MAX) + 1 {
            return Err("CLAP note input index exceeds the MIDI event range".into());
        }
        let mut ids = reserve(inputs as usize)?;
        let mut target = None;
        for index in 0..inputs {
            let port = get(index)?;
            if port.id == u32::MAX || port.supported == 0 {
                return Err(format!("Invalid CLAP note input at index {index}"));
            }
            ids.push(port.id);
            if target.is_some() {
                continue;
            }
            let midi = port.supported & MIDI != 0;
            if port.supported & CLAP != 0
                && !(midi && port.preferred == MIDI)
                && let Ok(index) = i16::try_from(index)
            {
                target = Some(Self::Clap(index));
            } else if midi {
                target = Some(Self::Midi(index as u16));
            }
        }
        unique(&mut ids, "note input")?;
        if instrument && target.is_none() {
            return Err(
                "CLAP instrument requires an addressable CLAP or MIDI 1.0 note input".into(),
            );
        }
        Ok(target)
    }
}

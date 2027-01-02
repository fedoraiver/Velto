//! Validate declarations while the instance is inactive. Port IDs identify
//! declarations. Process buffers and note events use the enumeration index.
use super::abi::{AudioPort, Expression, Header, Midi, Note, NotePort};
use crate::plugins::host::shared;
use std::ffi::CStr;
use velto_protocol::plugins::PluginRole;

const MAIN: u32 = 1;
const CLAP: u32 = 1;
const MIDI: u32 = 2;
const MPE: u32 = 4;
pub(super) const DIALECTS: u32 = CLAP | MIDI | MPE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AudioInputs {
    Instrument(u32),
    Effect(u32),
}

impl AudioInputs {
    pub(super) fn classify(
        inputs: u32,
        factory: PluginRole,
        instance: PluginRole,
        stage: usize,
    ) -> Result<Self, String> {
        use PluginRole::{Effect, Instrument};
        let roles = [factory, instance];
        if inputs == 0 && roles.contains(&Effect) {
            return Err("CLAP effect requires a main audio input".into());
        }
        if inputs != 0 && roles.contains(&Instrument) && factory != instance {
            return Err("CLAP factory and instance disagree on instrument role".into());
        }
        if inputs != 0 && roles != [Instrument, Instrument] {
            return Ok(Self::Effect(inputs));
        }
        if stage != 0 {
            return Err("A CLAP instrument must be the first processor".into());
        }
        Ok(Self::Instrument(inputs))
    }

    pub(super) fn native(self) -> u32 {
        match self {
            Self::Instrument(n) | Self::Effect(n) => n,
        }
    }

    pub(super) fn is_instrument(self) -> bool {
        matches!(self, Self::Instrument(_))
    }

    // CLAP requires every native buffer even when the project has no input bus.
    pub(super) fn routed(self) -> u32 {
        match self {
            Self::Instrument(_) => 0,
            Self::Effect(n) => n,
        }
    }
}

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
    pub main: bool,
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
        let main = self.flags & MAIN != 0;
        if main && index != 0 {
            return Err(format!(
                "Invalid CLAP {side} port {index}. Only port 0 can be main"
            ));
        }
        if !input && index == 0 && !main {
            return Err("CLAP output port 0 must be marked main".into());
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
            main,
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
            header: Header::new::<Self>(
                u16::from(note.kind == shared::Note::OFF),
                note.offset.into(),
            ),
            note_id: note.id,
            port,
            channel: note.channel.into(),
            key: note.key.into(),
            velocity: f64::from(note.velocity) / 127.,
        }
    }
}

impl Expression {
    pub(super) fn visit(port: i16, note: &shared::Note, mut emit: impl FnMut(Self)) {
        use shared::Note as Event;
        for (flag, expression_id, value) in [
            (Event::BEND, 2, f64::from(note.bend) / 4096.),
            (Event::PRESSURE, 6, f64::from(note.pressure) / 127.),
            (Event::SLIDE, 5, f64::from(note.slide) / 127.),
        ] {
            if note.flags & flag != 0 {
                emit(Self {
                    header: Header::new::<Self>(4, note.offset.into()),
                    expression_id,
                    note_id: note.id,
                    port,
                    channel: note.channel.into(),
                    key: note.key.into(),
                    value,
                });
            }
        }
    }
}

impl Midi {
    pub(super) fn new(port: u16, offset: u16, data: [u8; 3]) -> Self {
        Self {
            header: Header::new::<Self>(10, offset.into()),
            port,
            data,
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
            // Effects may advertise note inputs. Validate every declaration,
            // but only an instrument receives track notes or expression.
            if !instrument || target.is_some() {
                continue;
            }
            let midi = port.supported & (MIDI | MPE) != 0;
            if port.supported & CLAP != 0
                && !(matches!(port.preferred, MIDI | MPE) && port.supported & port.preferred != 0)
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
                "CLAP instrument requires an addressable CLAP, MPE or MIDI 1.0 note input".into(),
            );
        }
        Ok(target)
    }
}

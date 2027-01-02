//! Validate declarations while the instance is inactive. Port IDs identify
//! declarations. Process buffers and note events use the enumeration index.
use super::abi::{AudioPort, Expression, Header, Midi, Note, NotePort, ffi};
use crate::plugins::host::shared;
use std::ffi::CStr;
use velto_protocol::plugins::PluginRole;

const MAIN: u32 = ffi::CLAP_AUDIO_PORT_IS_MAIN as u32;
const CLAP: u32 = ffi::CLAP_NOTE_DIALECT_CLAP as u32;
const MIDI: u32 = ffi::CLAP_NOTE_DIALECT_MIDI as u32;
const MPE: u32 = ffi::CLAP_NOTE_DIALECT_MIDI_MPE as u32;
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
        if self.id == ffi::CLAP_INVALID_ID {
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
        let channels = self.channel_count;
        let expected = if channels == 1 {
            ffi::CLAP_PORT_MONO
        } else {
            ffi::CLAP_PORT_STEREO
        };
        if !matches!(channels, 1 | 2) || (!kind.is_empty() && kind != expected) {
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
        let kind = if note.kind == shared::Note::OFF {
            ffi::CLAP_EVENT_NOTE_OFF
        } else {
            ffi::CLAP_EVENT_NOTE_ON
        };
        Self {
            header: Header::new::<Self>(kind as u16, note.offset.into()),
            note_id: note.id,
            port_index: port,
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
            (
                Event::BEND,
                ffi::CLAP_NOTE_EXPRESSION_TUNING,
                f64::from(note.bend) / 4096.,
            ),
            (
                Event::PRESSURE,
                ffi::CLAP_NOTE_EXPRESSION_PRESSURE,
                f64::from(note.pressure) / 127.,
            ),
            (
                Event::SLIDE,
                ffi::CLAP_NOTE_EXPRESSION_BRIGHTNESS,
                f64::from(note.slide) / 127.,
            ),
        ] {
            if note.flags & flag != 0 {
                emit(Self {
                    header: Header::new::<Self>(
                        ffi::CLAP_EVENT_NOTE_EXPRESSION as u16,
                        note.offset.into(),
                    ),
                    expression_id: expression_id as i32,
                    note_id: note.id,
                    port_index: port,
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
            header: Header::new::<Self>(ffi::CLAP_EVENT_MIDI as u16, offset.into()),
            port_index: port,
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
            let supported = port.supported_dialects;
            let preferred = port.preferred_dialect;
            if port.id == ffi::CLAP_INVALID_ID || supported == 0 {
                return Err(format!("Invalid CLAP note input at index {index}"));
            }
            ids.push(port.id);
            // Effects may advertise note inputs. Validate every declaration,
            // but only an instrument receives track notes or expression.
            if !instrument || target.is_some() {
                continue;
            }
            let midi = supported & (MIDI | MPE) != 0;
            if supported & CLAP != 0
                && !(matches!(preferred, MIDI | MPE) && supported & preferred != 0)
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

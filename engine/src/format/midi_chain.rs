use super::{Parsed, Reader};
use crate::model::midi_chain::{Operation, Processor, validate};

pub(super) fn read(r: &mut Reader, chain: &mut Vec<Processor>) -> Parsed<()> {
    let id = r.id()?;
    let operation = match r.word("MIDI processor type")? {
        "transpose" => Operation::Transpose {
            semitones: r.number("Transposition in semitones", -127, 127)?,
        },
        "velocity" => Operation::Velocity {
            percent: r.number("Velocity percent", 0, 200)?,
            offset: r.number("Velocity offset", -127, 127)?,
        },
        "scale_cc" => Operation::ScaleCc {
            controller: r.number("MIDI controller", 0, 127)?,
            percent: r.number("Controller percent", 0, 200)?,
        },
        _ => return Err("Choose transpose, velocity or scale_cc for a MIDI processor.".into()),
    };
    let bypassed = r.more();
    if bypassed && r.word("bypass")? != "bypass" {
        return Err("Expected 'bypass' after the MIDI processor settings.".into());
    }
    chain.push(Processor {
        id,
        bypassed,
        operation,
    });
    validate(chain)
}

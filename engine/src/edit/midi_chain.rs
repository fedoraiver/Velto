//! Reorder the processor rows, keeping each row's own spacing and comment.
use super::{Edit, Text, code, find_track, replace_body};
use crate::model::{
    Project,
    midi_chain::{Operation, Processor, validate},
};

fn row(processor: &Processor) -> String {
    let body = match processor.operation {
        Operation::Transpose { semitones } => format!("transpose {semitones}"),
        Operation::Velocity { percent, offset } => format!("velocity {percent} {offset}"),
        Operation::ScaleCc {
            controller,
            percent,
        } => format!("scale_cc {controller} {percent}"),
    };
    let suffix = if processor.bypassed { " bypass" } else { "" };
    format!("midi_processor {} {body}{suffix}", processor.id)
}

pub(crate) fn set(
    project: &Project,
    source: &str,
    track: &str,
    processors: &[Processor],
) -> Result<Edit, String> {
    validate(processors)?;
    let track = find_track(project, track)?;
    let mut text = Text::new(source, project);
    let end = text.end(track.line);
    let lines: Vec<_> = (track.line + 1..end)
        .filter(|&i| code(text.lines[i]).split_whitespace().next() == Some("midi_processor"))
        .collect();
    if lines.len() != track.midi_chain.len() {
        return Err("The MIDI processor rows changed. Refresh the project.".into());
    }
    let mut slots = Vec::new();
    for (&line, old) in lines.iter().zip(&track.midi_chain) {
        if processors.iter().any(|p| p.id == old.id) {
            slots.push(line);
        } else {
            text.replace(line, "");
        }
    }
    let mut slots = slots.into_iter().peekable();
    for processor in processors {
        let Some(index) = track.midi_chain.iter().position(|p| p.id == processor.id) else {
            text.insert(
                slots.peek().copied().unwrap_or(end),
                format!("    {}{}", row(processor), text.newline),
            );
            continue;
        };
        let destination = slots
            .next()
            .ok_or("The MIDI processor rows changed. Refresh the project.")?;
        let original = text.lines[lines[index]];
        if processor != &track.midi_chain[index] {
            let body = replace_body(original, &row(processor));
            text.patches.push((destination..destination + 1, body));
        } else if destination != lines[index] {
            text.patches
                .push((destination..destination + 1, original.to_owned()));
        }
    }
    Ok(text.finish(None))
}

#[cfg(test)]
mod tests;

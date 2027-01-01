//! One physical instrument owns the state. Its secondary outputs are ordinary
//! sends so the same latency, cycle and export checks cover every return.
use super::{Edit, Text, code, quoted};
use crate::model::{Project, Track, plugins::InstrumentPart, routing::Tap};
use std::collections::{HashMap, HashSet};

fn placements(project: &Project) -> impl Iterator<Item = (&str, (&Track, &str))> {
    project
        .plugin_devices()
        .filter(|(_, pos, _, d)| *pos == 0 && d.format.supports_instrument_parts())
        .map(|(t, _, slot, d)| (d.instance_id.as_str(), (t, slot.id.as_str())))
}

fn missing_placement(instance: &str) -> String {
    format!(
        "Shared instrument '{instance}' requires a first-slot device. Detach its parts before moving or replacing it."
    )
}

pub(crate) fn validate_fields(part: &InstrumentPart) -> Result<(), String> {
    part.validate()?;
    // Unicode line and paragraph separators are not control characters.
    if part.name.contains(['\u{2028}', '\u{2029}']) {
        return Err("Supply a single-line part name.".into());
    }
    Ok(())
}

fn validate_return(owner: &Track, slot: &str, part: &InstrumentPart) -> Result<(), String> {
    let send_id = part.send_id();
    let bus = usize::try_from(part.output - 1).map_err(|_| "Invalid instrument output.")?;
    let expected = Tap::Output {
        insert: slot.into(),
        bus,
    };
    let mut found = false;
    for send in &owner.sends {
        if send.target != part.track || send.tap != expected {
            continue;
        }
        if send.id != send_id || found {
            return Err(format!(
                "Send '{}' conflicts with the return for part '{}' from {slot}:{bus} to '{}'. Remove or reroute the conflicting send first.",
                send.id, part.id, part.track
            ));
        }
        found = true;
    }
    if !found {
        return Err(format!(
            "Part '{}' needs send '{send_id}' to '{}' from {slot}:{bus}. Use set_instrument_parts to change the return.",
            part.id, part.track
        ));
    }
    Ok(())
}

// Return the declaration index so the parser can report forward-reference errors
// on the original line without storing source locations in the public model.
pub(crate) fn validate(project: &Project) -> Result<(), (usize, String)> {
    if project.instrument_parts.is_empty() {
        return Ok(());
    }
    let tracks: HashMap<_, _> = project.tracks.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut ids = HashSet::new();
    let mut occupied = HashSet::new();
    let mut channels = HashSet::new();
    let mut outputs = HashSet::new();
    let placements: HashMap<_, _> = placements(project).collect();
    for (index, part) in project.instrument_parts.iter().enumerate() {
        let invalid = |message| (index, message);
        let instance = part.instance.as_str();
        let &(owner, slot) = placements
            .get(instance)
            .ok_or_else(|| invalid(missing_placement(instance)))?;
        let track = tracks.get(part.track.as_str()).ok_or_else(|| {
            invalid(format!(
                "Missing track for part '{}'. Detach the part first.",
                part.id
            ))
        })?;
        if !track.frozen_clips.is_empty() || track.clips.iter().any(|c| c.media.is_some()) {
            return Err(invalid(format!(
                "Use a MIDI track without audio placements for part '{}'.",
                part.id
            )));
        }
        if !ids.insert(&part.id)
            || !occupied.insert(&part.track)
            || !channels.insert((instance, part.midi_channel))
            || !outputs.insert((instance, part.output))
        {
            return Err(invalid(format!(
                "Conflicting part '{}'. Use unique part IDs and tracks, and distinct MIDI channels and outputs per instance.",
                part.id
            )));
        }
        if (owner.id == part.track) != (part.output == 1) {
            return Err(invalid(
                "Output 1 belongs to the track containing the shared instrument.".into(),
            ));
        }
        if part.output > 1 {
            validate_return(owner, slot, part).map_err(invalid)?;
        }
    }
    for (index, part) in project.instrument_parts.iter().enumerate() {
        if !outputs.contains(&(part.instance.as_str(), 1)) {
            return Err((
                index,
                format!(
                    "Include the owner track of '{}' on output 1.",
                    part.instance
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn declaration(part: &InstrumentPart) -> String {
    let mixer = part
        .mixer_insert
        .map(|n| format!(" {n}"))
        .unwrap_or_default();
    format!(
        "instrument_part {} {} {} {} {} {}{mixer}",
        part.id,
        part.instance,
        part.track,
        part.midi_channel,
        part.output,
        quoted(&part.name)
    )
}

pub(crate) fn set(
    project: &Project,
    source: &str,
    instance: &str,
    parts: &[InstrumentPart],
) -> Result<Edit, String> {
    let (_, (owner, slot)) = placements(project)
        .find(|(id, _)| *id == instance)
        .ok_or_else(|| missing_placement(instance))?;
    if parts.len() > 16 {
        return Err("Use at most 16 parts per shared instrument.".into());
    }
    let mut next = HashMap::new();
    for part in parts {
        validate_fields(part)?;
        if part.instance != instance || next.insert(&part.id, part).is_some() {
            return Err("Use unique part IDs and the requested instance on every row.".into());
        }
    }
    let mut text = Text::new(source, project);
    let old: HashMap<_, _> = project
        .instrument_parts
        .iter()
        .filter(|p| p.instance == instance)
        .map(|p| (p.id.as_str(), p))
        .collect();
    let mut old_returns = HashMap::new();
    let mut finish = 0;
    for i in 1..text.lines.len() {
        let mut words = code(text.lines[i]).split_whitespace();
        match words.next() {
            Some("finish") => finish = i,
            Some("instrument_part") => {
                if let Some(prev) = words.next().and_then(|id| old.get(id).copied()) {
                    let replacement = next.get(&prev.id).copied();
                    if replacement != Some(prev) {
                        text.replace(i, &replacement.map(declaration).unwrap_or_default());
                    }
                }
            }
            _ => (),
        }
    }
    let end = text.end(owner.line);
    for i in owner.line + 1..end {
        let mut fields = code(text.lines[i]).split_whitespace();
        if fields.next() == Some("send")
            && let Some(id) = fields.next()
        {
            old_returns.insert(id, i);
        }
    }
    for part in old.values().filter(|p| p.output > 1) {
        if next.get(&part.id).is_none_or(|p| p.output == 1) {
            let line = old_returns
                .get(part.send_id().as_str())
                .ok_or("Missing instrument return.")?;
            text.replace(*line, "");
        }
    }
    for part in parts {
        let prev = old.get(part.id.as_str()).copied();
        if prev.is_none() {
            text.insert(finish, format!("{}{}", declaration(part), text.newline));
        }
        if part.output == 1 {
            continue;
        }
        let send = part.send_id();
        let row = format!("send {send} {slot}:{} {}", part.output - 1, part.track);
        if let Some(prev) = prev.filter(|p| p.output > 1) {
            if prev.output != part.output || prev.track != part.track {
                let i = *old_returns
                    .get(send.as_str())
                    .ok_or("Missing instrument return.")?;
                let gain = code(text.lines[i]).split_whitespace().last().unwrap();
                text.replace(i, &format!("{row} {gain}"));
            }
        } else {
            if old_returns.contains_key(send.as_str()) {
                return Err(format!(
                    "Send '{send}' already exists. Choose a different part ID."
                ));
            }
            text.insert(end, format!("    {row} 0{}", text.newline));
        }
    }
    Ok(text.finish(None))
}

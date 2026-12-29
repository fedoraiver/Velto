//! One physical instrument owns the state. Its secondary outputs are ordinary
//! sends so the same latency, cycle and export checks cover every return.
use super::{Edit, Text, code, quoted};
use crate::model::{
    Project, Track,
    plugins::{InstrumentPart, PluginFormat},
    routing::Tap,
};
use std::collections::{HashMap, HashSet};

fn placement<'a>(project: &'a Project, instance: &str) -> Result<(&'a Track, &'a str), String> {
    project.plugin_devices()
        .find(|(_, pos, _, d)| d.instance_id == instance && *pos == 0 && d.format == PluginFormat::Vst3)
        .map(|(t, _, slot, _)| (t, slot.id.as_str()))
        .ok_or_else(|| format!("Shared instrument '{instance}' requires a first-slot VST3 device. Detach its parts before moving or replacing it."))
}

pub(crate) fn validate(project: &Project) -> Result<(), String> {
    if project.instrument_parts.is_empty() {
        return Ok(());
    }
    let tracks: HashMap<_, _> = project.tracks.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut ids = HashSet::new();
    let mut occupied = HashSet::new();
    let mut channels = HashSet::new();
    let mut outputs = HashSet::new();
    let mut placements = HashMap::new();
    for part in &project.instrument_parts {
        let instance = part.instance.as_str();
        let (owner, slot) = match placements.entry(instance) {
            std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                *entry.insert(placement(project, instance)?)
            }
        };
        let track = tracks.get(part.track.as_str()).ok_or_else(|| {
            format!(
                "Missing track for part '{}'. Detach the part first.",
                part.id
            )
        })?;
        if !track.frozen_clips.is_empty() || track.clips.iter().any(|c| c.media.is_some()) {
            return Err(format!(
                "Use a MIDI track without audio placements for part '{}'.",
                part.id
            ));
        }
        if !ids.insert(&part.id)
            || !occupied.insert(&part.track)
            || !channels.insert((instance, part.midi_channel))
            || !outputs.insert((instance, part.output))
        {
            return Err(format!(
                "Conflicting part '{}'. Use unique part IDs and tracks, and distinct MIDI channels and outputs per instance.",
                part.id
            ));
        }
        if (owner.id == part.track) != (part.output == 1) {
            return Err("Output 1 belongs to the track containing the shared instrument.".into());
        }
        if part.output > 1 {
            let send_id = part.send_id();
            let expected = Tap::Output {
                insert: slot.into(),
                bus: usize::from(part.output - 1),
            };
            let valid = owner
                .sends
                .iter()
                .any(|s| s.id == send_id && s.target == part.track && s.tap == expected);
            if !valid {
                return Err(format!(
                    "Part '{}' needs send '{send_id}' to '{}' from {}:{}. Use set_instrument_parts to change the return.",
                    part.id,
                    part.track,
                    slot,
                    part.output - 1
                ));
            }
        }
    }
    for instance in placements.keys() {
        if !outputs.contains(&(*instance, 1)) {
            return Err(format!(
                "Include the owner track of '{instance}' on output 1."
            ));
        }
    }
    Ok(())
}

fn declaration(part: &InstrumentPart) -> String {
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
    let (owner, slot) = placement(project, instance)?;
    if parts.len() > 16 {
        return Err("Use at most 16 parts per shared instrument.".into());
    }
    let mut next = HashMap::new();
    for part in parts {
        part.validate()?;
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

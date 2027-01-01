//! Patch rows at their original coordinates. Never regenerate a retained strip.
use super::{HashMap, HashSet, Network, PlannedTrack, Project, Text, find_track, network};
use crate::{
    edit::{code, quoted},
    model::{
        Track,
        network::{Kind, Node},
        plugins::{PluginDevice, PluginFormat},
        routing::SendRoute,
    },
};

pub(super) struct Rows<'a> {
    pub(super) states: HashSet<&'a str>,
    devices: HashMap<&'a str, usize>,
    marker: Option<usize>,
    finish: usize,
}

impl<'a> Rows<'a> {
    pub(super) fn scan(text: &Text<'a>, index: Option<usize>) -> Result<Self, String> {
        let mut states = HashSet::new();
        let mut devices = HashMap::new();
        let mut marker = None;
        let mut declarations = 0;
        let mut finish = None;
        for (line, &raw) in text.lines.iter().enumerate().skip(1) {
            let row = if line == 1 {
                raw.strip_prefix('\u{feff}').unwrap_or(raw)
            } else {
                raw
            };
            // network::read returns declarations in source order.
            if row.trim_start().starts_with(network::PREFIX) {
                if index == Some(declarations) {
                    marker = Some(line);
                }
                declarations += 1;
                continue;
            }
            let mut fields = code(row).split_whitespace();
            match (fields.next(), fields.next()) {
                (Some("plugin_state"), Some(instance)) => {
                    states.insert(instance);
                }
                (Some("plugin_device"), Some(instance)) => {
                    devices.insert(instance, line);
                }
                (Some("finish"), _) => finish = Some(line),
                _ => (),
            }
        }
        if index.is_some() != marker.is_some() {
            return Err("Missing network declaration.".into());
        }
        Ok(Self {
            states,
            devices,
            marker,
            finish: finish.ok_or("Missing finish.")?,
        })
    }

    pub(super) fn apply(
        &self,
        text: &mut Text<'_>,
        project: &Project,
        previous: Option<&Network>,
        next: &Network,
        plan: &[PlannedTrack],
    ) -> Result<(), String> {
        let old = previous.map_or(&[][..], |n| n.nodes.as_slice());
        for node in old {
            if node.kind == Kind::Instrument {
                continue;
            }
            let track = find_track(project, &node.id)?;
            if !track.frozen_clips.is_empty() {
                return Err(format!(
                    "Thaw track '{}' before editing its network.",
                    track.id
                ));
            }
            if !next.nodes.iter().any(|n| n.id == node.id) {
                remove_strip(text, track, &node.name)?;
                crate::edit::vca::remove_member(text, project, &track.id);
            }
        }

        for row in plan {
            if row.id == next.source {
                let track = find_track(project, &row.id)?;
                instrument(text, track, old, row)?;
                output(text, track, row);
                continue;
            }
            let node = next
                .nodes
                .iter()
                .find(|n| n.id == row.id)
                .ok_or("Missing network node.")?;
            let Some(before) = old.iter().find(|n| n.id == row.id) else {
                text.insert(self.finish, strip(row, &node.name, text.newline));
                continue;
            };
            let track = find_track(project, &row.id)?;
            if before.name != node.name && track.name != node.name {
                if track.name != before.name {
                    return Err(format!("Track '{}' was renamed independently.", row.id));
                }
                let header = code(text.lines[track.line]);
                let pos = header.find('"').ok_or("Missing track name.")?;
                text.replace(
                    track.line,
                    &format!("{}{}", &header[..pos], quoted(&node.name)),
                );
            }
            output(text, track, row);
            sends(text, track, row)?;
        }
        self.write_devices(text, old, plan)?;
        self.write_marker(text, next)
    }

    fn write_devices(
        &self,
        text: &mut Text<'_>,
        old: &[Node],
        plan: &[PlannedTrack],
    ) -> Result<(), String> {
        let nl = text.newline;
        // A checkpoint belongs to its instance, not to a slot. Leave its row
        // intact as an unplaced state when the corresponding device is removed.
        let mut remaining: HashMap<_, _> = old
            .iter()
            .filter_map(|n| n.device.as_ref())
            .map(|d| (d.instance_id.as_str(), d))
            .collect();
        for row in plan {
            for slot in &row.inserts {
                let device = slot.device.as_ref().ok_or("Missing network processor.")?;
                let instance = device.instance_id.as_str();
                if let Some(before) = remaining.remove(instance) {
                    if before.bypassed != device.bypassed {
                        let &line = self
                            .devices
                            .get(instance)
                            .ok_or("Missing network device.")?;
                        let body = code(text.lines[line]);
                        let mode = body
                            .split_whitespace()
                            .next_back()
                            .ok_or("Missing device mode.")?;
                        let prefix = &body[..body.len() - mode.len()];
                        text.replace(line, &format!("{prefix}{}", mode_key(device)));
                    }
                } else {
                    let hash = device
                        .fingerprint
                        .as_deref()
                        .ok_or("Pin the network processor.")?;
                    let class = match device.format {
                        PluginFormat::Clap => quoted(&device.class_id),
                        _ => device.class_id.clone(),
                    };
                    text.insert(
                        self.finish,
                        format!(
                            "plugin_device {instance} {} {} {} {class} {hash} {}{nl}",
                            row.id,
                            slot.id,
                            device.format.key(),
                            mode_key(device)
                        ),
                    );
                }
            }
        }
        for &instance in remaining.keys() {
            let &line = self
                .devices
                .get(instance)
                .ok_or("Missing network device.")?;
            text.replace(line, "");
        }
        Ok(())
    }

    fn write_marker(&self, text: &mut Text<'_>, next: &Network) -> Result<(), String> {
        let marker = if next.nodes.is_empty() {
            String::new()
        } else {
            format!(
                "{}{}",
                network::PREFIX,
                serde_json::to_string(next).map_err(|e| e.to_string())?
            )
        };
        if let Some(line) = self.marker {
            let raw = text.lines[line];
            let bom = if raw.starts_with('\u{feff}') {
                "\u{feff}"
            } else {
                ""
            };
            let row = raw.trim_start_matches('\u{feff}');
            let replacement = if marker.is_empty() {
                bom.to_owned()
            } else {
                format!("{bom}{}", crate::edit::replace_body(row, &marker))
            };
            text.patches.push((line..line + 1, replacement));
        } else {
            text.insert(self.finish, format!("{marker}{}", text.newline));
        }
        Ok(())
    }
}

fn instrument(
    text: &mut Text<'_>,
    track: &Track,
    old: &[Node],
    row: &PlannedTrack,
) -> Result<(), String> {
    let old_slot = old.iter().find(|n| n.kind == Kind::Instrument);
    let new_slot = row.inserts.first();
    if old_slot.map(|n| &n.id) == new_slot.map(|s| &s.id) {
        return Ok(());
    }
    let end = text.end(track.line);
    let first = (track.line + 1..end)
        .find(|&i| code(text.lines[i]).split_whitespace().next() == Some("insert"));
    if old_slot.is_some() {
        if track.inserts[0].latency_frames != 0 {
            return Err("Reset the instrument's reserved delay before removing it.".into());
        }
        text.replace(first.ok_or("Missing network instrument.")?, "");
    }
    if let Some(slot) = new_slot {
        text.insert(
            first.unwrap_or(end),
            format!("    insert {} 0{}", slot.id, text.newline),
        );
    }
    Ok(())
}

fn mode_key(device: &PluginDevice) -> &'static str {
    if device.bypassed { "bypass" } else { "on" }
}

fn send_row(send: &SendRoute) -> String {
    format!(
        "    send {} {} {} {}",
        send.id,
        send.tap.key(),
        send.target,
        send.gain_db
    )
}

fn strip(row: &PlannedTrack, name: &str, nl: &str) -> String {
    // A regular track defaults to -6 dB. Every generated stage must start at unity.
    let mut block = format!("track {} {}{nl}    gain 0{nl}", row.id, quoted(name));
    for slot in &row.inserts {
        block.push_str(&format!(
            "    insert {} {}{nl}",
            slot.id, slot.latency_frames
        ));
    }
    if let Some(target) = &row.output {
        block.push_str(&format!("    output {target}{nl}"));
    }
    for send in &row.sends {
        block.push_str(&format!("{}{nl}", send_row(send)));
    }
    block.push_str(&format!("end{nl}"));
    block
}

fn output(text: &mut Text<'_>, track: &Track, row: &PlannedTrack) {
    if track.output == row.output {
        return;
    }
    let end = text.end(track.line);
    let line = (track.line + 1..end)
        .find(|&i| code(text.lines[i]).split_whitespace().next() == Some("output"));
    if let Some(line) = line {
        let body = code(text.lines[line]);
        let target = row.output.as_deref().unwrap_or("@master");
        if row.output.is_none() && !text.lines[line].contains("//") {
            text.replace(line, "");
        } else {
            let prefix = body.trim_end_matches(|c: char| !c.is_whitespace());
            text.replace(line, &format!("{prefix}{target}"));
        }
    } else if let Some(target) = &row.output {
        text.insert(end, format!("    output {target}{}", text.newline));
    }
}

fn sends(text: &mut Text<'_>, track: &Track, row: &PlannedTrack) -> Result<(), String> {
    let end = text.end(track.line);
    for i in track.line + 1..end {
        let body = code(text.lines[i]);
        let mut fields = body.split_whitespace();
        if fields.next() != Some("send") {
            continue;
        }
        let id = fields.next().ok_or("Missing send ID.")?;
        let current = track
            .sends
            .iter()
            .find(|s| s.id == id)
            .ok_or("Missing network send.")?;
        match row.sends.iter().find(|s| s.id == id) {
            Some(next) if current.target != next.target => {
                let gain = fields.next_back().ok_or("Missing send gain.")?;
                let route = body[..body.len() - gain.len()].trim_end();
                let prefix = route
                    .strip_suffix(current.target.as_str())
                    .ok_or("Send target changed.")?;
                let suffix = &body[route.len()..];
                text.replace(i, &format!("{prefix}{}{suffix}", next.target));
            }
            Some(_) => (),
            None if current.gain_db != 0. => {
                return Err(format!(
                    "Reset send '{id}' to unity before disconnecting it."
                ));
            }
            None => text.replace(i, ""),
        }
    }
    for send in &row.sends {
        if !track.sends.iter().any(|s| s.id == send.id) {
            text.insert(end, format!("{}{}", send_row(send), text.newline));
        }
    }
    Ok(())
}

fn remove_strip(text: &mut Text<'_>, track: &Track, name: &str) -> Result<(), String> {
    let occupied = || {
        format!(
            "Track '{}' contains user edits. Clear them before removing its node.",
            track.id
        )
    };
    if track.name != name
        || track.gain_db != 0.
        || track.pan != 0.
        || track.mute
        || track.solo
        || track.inserts.iter().any(|s| s.latency_frames != 0)
        || track.sends.iter().any(|s| s.gain_db != 0.)
    {
        return Err(occupied());
    }
    // An allowlist protects clips, automation, keys and future track data.
    // Keep all comments in place, including markers inside a track block.
    for i in track.line..=text.end(track.line) {
        let raw = text.lines[i];
        if raw.trim_start().starts_with(network::PREFIX) {
            continue;
        }
        match code(raw).split_whitespace().next() {
            None => (),
            Some(
                "track" | "mix_uid" | "gain" | "pan" | "mute" | "solo" | "insert" | "output"
                | "send" | "end",
            ) => text.replace(i, ""),
            _ => return Err(occupied()),
        }
    }
    Ok(())
}

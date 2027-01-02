//! Build a single project candidate, including the insert and all incoming keys.
use super::{Text, code, find_track, new_id};
use crate::{
    api::{PluginDeviceAction::*, PluginDeviceEdit},
    format::identifier,
    model::{
        Project, Track,
        plugins::{PluginDevice, is_plugin_device_comment},
    },
    plugin_state::{Index, StateRef},
};

impl Text<'_> {
    // Insert IDs are local to a track. Declarations elsewhere in the document
    // belong to the resolved instance, even when the processor never loaded.
    pub(super) fn remove_track_devices(&mut self, track: &Track) -> Result<(), String> {
        let instances: std::collections::HashSet<_> = track
            .inserts
            .iter()
            .filter_map(|slot| slot.device.as_ref())
            .map(|device| device.instance_id.as_str())
            .collect();
        if instances.is_empty() {
            return Ok(());
        }
        for line in 1..self.lines.len() {
            let mut fields = code(self.lines[line]).split_whitespace();
            let kind = fields.next();
            let instance = match kind {
                Some("plugin_device" | "plugin_state" | "instrument_key") => fields.next(),
                Some("instrument_part") => fields.nth(1),
                _ => continue,
            };
            let Some(id) = instance.filter(|id| instances.contains(*id)) else {
                continue;
            };
            if kind == Some("plugin_device") {
                self.device_comment(line, id, None);
            } else if kind == Some("instrument_part") && fields.next() != Some(track.id.as_str()) {
                return Err(format!(
                    "Detach the other parts of instrument '{id}' before deleting its owner track."
                ));
            }
            self.replace(line, "");
        }
        Ok(())
    }

    fn row(&self, kind: &str, id: &str) -> Option<usize> {
        self.lines.iter().position(|line| {
            let mut fields = code(line).split_whitespace();
            fields.next() == Some(kind) && fields.next() == Some(id)
        })
    }

    fn declaration(&mut self, old: Option<usize>, body: String) {
        if let Some(line) = old {
            if code(self.lines[line]) != body {
                self.replace(line, &body);
            }
        } else if !body.is_empty() {
            let line = self
                .lines
                .iter()
                .position(|line| code(line) == "finish")
                .unwrap();
            self.insert(line, format!("{body}{}", self.newline));
        }
    }

    fn device_comment(&mut self, line: usize, instance: &str, comment: Option<String>) {
        let mut start = line;
        while start > 1 && is_plugin_device_comment(self.lines[start - 1], instance) {
            start -= 1;
        }
        let row = self.lines[line];
        let replacement = match comment {
            Some(comment) => {
                let indent = &row[..row.len() - row.trim_start().len()];
                let newline = if row.ends_with("\r\n") { "\r\n" } else { "\n" };
                format!("{indent}{comment}{newline}")
            }
            None if start == line => return,
            None => String::new(),
        };
        self.patches.push((start..line, replacement));
    }

    fn inserts(&self, track: &Track) -> Vec<usize> {
        (track.line + 1..self.end(track.line))
            .filter(|&i| code(self.lines[i]).split_whitespace().next() == Some("insert"))
            .collect()
    }

    fn reconnect(&mut self, project: &Project, from: &str, to: &str) {
        for track in &project.tracks {
            if !track.sends.iter().any(|s| s.targets(from)) {
                continue;
            }
            for i in track.line + 1..self.end(track.line) {
                let body = code(self.lines[i]);
                let mut fields = body.split_whitespace();
                if fields.next() == Some("send")
                    && fields.nth(2).is_some_and(|dest| {
                        dest == from || dest.strip_prefix(from).is_some_and(|s| s.starts_with(':'))
                    })
                {
                    self.replace(i, &body.replacen(from, to, 1));
                }
            }
        }
    }
}

pub(crate) fn candidate(
    project: &Project,
    source: &str,
    states: &Index,
    e: &PluginDeviceEdit,
    preset: Option<&StateRef>,
    comment_for: impl Fn(&PluginDevice) -> Option<String>,
) -> Result<(String, String), String> {
    let action = &e.action;
    let create = matches!(action, Add | Replace | Copy);
    let choose = matches!(action, Add | Replace | Place);
    if (e.instance.is_some() != (*action != Add))
        || (e.new_instance.is_some() && !create)
        || (e.class_id.is_some() != choose)
        || ((e.format.is_some() || e.fingerprint.is_some()) && !choose)
        || (e.bypassed.is_some() != (*action == Bypass))
        || (preset.is_some() && !matches!(action, Add | Replace | Preset))
        || (*action == Preset && preset.is_none())
        || ((e.position.is_some() || e.track.is_some())
            && !matches!(action, Add | Place | Move | Copy))
        || (*action == Move && e.position.is_none() && e.track.is_none())
    {
        return Err("Invalid fields for this plugin device action.".into());
    }
    let instance = e.instance.as_deref().unwrap_or_default();
    let find = |id: &str| {
        project
            .plugin_devices()
            .find(|(_, _, _, d)| d.instance_id == id)
    };
    let original = match action {
        Add => None,
        Place if find(instance).is_none() && states.contains_key(instance) => None,
        Place => return Err("Expected an unplaced plugin state.".into()),
        _ => Some(find(instance).ok_or("Unknown plugin device.")?),
    };
    let mut text = Text::new(source, project);
    let declaration = original.and_then(|_| text.row("plugin_device", instance));
    let state_line = text.row("plugin_state", instance);
    let id = if create {
        let fresh = e
            .new_instance
            .clone()
            .unwrap_or_else(crate::identity::fresh);
        if !identifier(&fresh) || states.contains_key(&fresh) || find(&fresh).is_some() {
            return Err("Expected a fresh plugin instance ID.".into());
        }
        fresh
    } else {
        instance.to_owned()
    };
    let mut device = if choose {
        PluginDevice::new(
            e.format.unwrap_or_default(),
            id,
            e.class_id.as_deref().unwrap(),
            e.fingerprint.as_deref(),
            false,
        )?
    } else {
        PluginDevice {
            instance_id: id,
            ..original.unwrap().3.clone()
        }
    };
    let id = &device.instance_id;
    if *action == Annotate {
        let comment = comment_for(&device).ok_or(
            "No unambiguous display metadata matches the device format, class ID and pinned fingerprint.",
        )?;
        text.device_comment(declaration.unwrap(), instance, Some(comment));
        return Ok((text.finish(None).source, id.clone()));
    }
    match action {
        Copy => text.instrument_keys(instance, Some(id)),
        Delete | Replace => text.instrument_keys(instance, None),
        _ => (),
    }
    if let Some(next) = preset {
        let compatible = if *action == Preset
            && let Some(old) = states.get(instance)
        {
            old.plugin == next.plugin && old.version == next.version
        } else {
            next.plugin == device.plugin_id()
        };
        if !compatible {
            return Err("Preset belongs to a different processor or state version.".into());
        }
    }
    if *action == Preset {
        let next = preset.unwrap();
        if states.get(id) != Some(next) {
            text.declaration(state_line, next.declaration(id));
        }
        return Ok((text.finish(None).source, id.clone()));
    }
    if *action == Delete {
        let (track, pos, _, _) = original.unwrap();
        text.replace(text.inserts(track)[pos], "");
        text.device_comment(declaration.unwrap(), instance, None);
        text.declaration(declaration, String::new());
        text.declaration(state_line, String::new());
        return Ok((text.finish(None).source, id.clone()));
    }
    if let Some(value) = e.bypassed {
        if device.bypassed == value {
            return Ok((source.into(), id.clone()));
        }
        device.bypassed = value;
    }
    let track = match &e.track {
        Some(track) => find_track(project, track)?,
        None => original.ok_or("Specify the destination track.")?.0,
    };
    let mut slot = original.map_or_else(|| id.clone(), |row| row.2.id.clone());
    if matches!(action, Add | Place | Move | Copy) {
        let mut rows = text.inserts(track);
        let same = *action == Move && original.unwrap().0.id == track.id;
        if same {
            rows.remove(original.unwrap().1);
        } else if track.inserts.iter().any(|s| s.id == slot) {
            slot = new_id("slot", track.inserts.iter().map(|s| s.id.as_str()));
        }
        let pos = e.position.unwrap_or(rows.len());
        if pos > rows.len() {
            return Err("Insert position is outside the chain.".into());
        }
        let at = rows
            .get(pos)
            .copied()
            .unwrap_or_else(|| text.end(track.line));
        let frames = original.map_or(0, |row| row.2.latency_frames);
        let body = format!("insert {slot} {frames}");
        if *action == Move {
            let (previous, old_pos, old, _) = original.unwrap();
            if same && pos == old_pos {
                return Ok((source.into(), id.clone()));
            }
            let line = text.inserts(previous)[old_pos];
            let moved = if slot == old.id {
                text.lines[line].to_owned()
            } else {
                super::replace_body(text.lines[line], &body)
            };
            text.patches.push((line..line + 1, String::new()));
            text.insert(at, moved);
            if same {
                return Ok((text.finish(None).source, id.clone()));
            }
            text.reconnect(
                project,
                &format!("{}:{}", previous.id, old.id),
                &format!("{}:{slot}", track.id),
            );
        } else {
            text.insert(at, format!("    {body}{}", text.newline));
        }
    }
    let mode = if device.bypassed { "bypass" } else { "on" };
    let hash = device.fingerprint.as_deref().unwrap_or("-");
    let class = if device.format == crate::model::plugins::PluginFormat::Clap {
        super::quoted(&device.class_id)
    } else {
        device.class_id.clone()
    };
    let row = format!(
        "plugin_device {id} {} {slot} {} {class} {hash} {mode}",
        track.id,
        device.format.key()
    );
    if *action == Replace {
        text.device_comment(declaration.unwrap(), instance, comment_for(&device));
    } else if matches!(action, Add | Place | Copy)
        && let Some(comment) = comment_for(&device)
    {
        text.declaration(None, comment);
    }
    text.declaration(if *action == Copy { None } else { declaration }, row);
    if *action == Replace {
        text.declaration(
            state_line,
            preset.map_or_else(String::new, |s| s.declaration(id)),
        );
    } else if let Some(next) = preset.or_else(|| states.get(instance).filter(|_| *action == Copy)) {
        text.declaration(None, next.declaration(id));
    }
    Ok((text.finish(None).source, id.clone()))
}

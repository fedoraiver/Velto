//! Change only the keys that differ. Leave other rows and inline comments intact.
use super::{Edit, Text, code, find_track, quoted};
use crate::model::{
    Project,
    key_map::{Key, KeyMap},
};

pub(super) fn row(instance: Option<&str>, key: &Key) -> String {
    let mut body = match instance {
        Some(id) => format!("instrument_key {id} {}", key.midi),
        None => format!("key {}", key.midi),
    };
    if let Some(name) = &key.name {
        body.push_str(&format!(" name {}", quoted(name)));
    }
    if let Some([r, g, b]) = key.color {
        body.push_str(&format!(" color #{r:02X}{g:02X}{b:02X}"));
    }
    if let Some(comment) = &key.comment {
        body.push_str(&format!(" comment {}", quoted(comment)));
    }
    if key.keyswitch {
        body.push_str(" keyswitch");
    }
    body
}

fn address(line: &str, instance: Option<&str>) -> Option<u8> {
    let mut fields = code(line).split_whitespace();
    match (fields.next()?, instance) {
        ("key", None) => (),
        ("instrument_key", Some(id)) if fields.next()? == id => (),
        _ => return None,
    }
    fields.next()?.parse().ok()
}

pub(crate) fn set(
    project: &Project,
    source: &str,
    track: &str,
    instance: Option<&str>,
    map: &KeyMap,
) -> Result<Edit, String> {
    map.validate()?;
    let track = find_track(project, track)?;
    if let Some(id) = instance
        && !track
            .inserts
            .iter()
            .any(|slot| slot.device.as_ref().is_some_and(|d| d.instance_id == id))
    {
        return Err("Unknown instrument instance on this track.".into());
    }
    let mut text = Text::new(source, project);
    let old = track.key_maps.scope(instance);
    let (start, end, indent) = if instance.is_some() {
        (
            1,
            text.lines.iter().position(|l| code(l) == "finish").unwrap(),
            "",
        )
    } else {
        (track.line + 1, text.end(track.line), "    ")
    };
    for i in start..end {
        let Some(midi) = address(text.lines[i], instance) else {
            continue;
        };
        let next = map.get(midi);
        if next != old.and_then(|m| m.get(midi)) {
            text.replace(i, &next.map_or_else(String::new, |key| row(instance, key)));
        }
    }
    for key in &map.keys {
        if old.and_then(|m| m.get(key.midi)).is_none() {
            text.insert(
                end,
                format!("{indent}{}{}", row(instance, key), text.newline),
            );
        }
    }
    Ok(text.finish(None))
}

impl Text<'_> {
    // Moves retain the instance ID. Copies receive independent rows, while
    // removing or replacing a device must never leave a dangling reference.
    pub(super) fn instrument_keys(&mut self, instance: &str, copy_to: Option<&str>) {
        for i in 1..self.lines.len() {
            let line = code(self.lines[i]);
            if address(line, Some(instance)).is_some() {
                if let Some(id) = copy_to {
                    let rest = line["instrument_key".len()..].trim_start();
                    self.insert(
                        i + 1,
                        format!(
                            "instrument_key {id}{}{}",
                            &rest[instance.len()..],
                            self.newline
                        ),
                    );
                } else {
                    self.replace(i, "");
                }
            }
        }
    }
}

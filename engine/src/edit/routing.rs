use super::{Edit, Text, code, find_track, new_id, replace_body};
use crate::{
    api::{PointAction, RouteKind, RoutingEdit},
    format::identifier,
    model::{
        Project,
        routing::{MAX_INSERT_FRAMES, Tap, input_bus_index},
    },
};

pub fn routing(project: &Project, source: &str, e: RoutingEdit) -> Result<Edit, String> {
    use PointAction::*;
    let track = find_track(project, &e.track)?;
    let mut text = Text::new(source, project);
    let kind = match e.kind {
        RouteKind::Send => "send",
        RouteKind::Insert => "insert",
    };
    let send_fields = e.target.is_some() || e.tap.is_some() || e.gain_db.is_some();
    let insert_fields = e.position.is_some() || e.latency_frames.is_some();
    if (send_fields && e.kind != RouteKind::Send) || (insert_fields && e.kind != RouteKind::Insert)
    {
        return Err(
            "Use target, tap and gain_db for sends or position and latency_frames for inserts."
                .into(),
        );
    }
    if (e.action == Delete && (send_fields || insert_fields))
        || (e.action == Update && !send_fields && !insert_fields)
    {
        return Err("Specify changes for update and only the object ID for delete.".into());
    }
    let end = text.end(track.line);
    let rows: Vec<_> = (track.line + 1..end)
        .filter_map(|line| {
            let mut words = code(text.lines[line]).split_whitespace();
            (words.next()? == kind).then(|| (line, words.next().unwrap()))
        })
        .collect();
    let id = match e.id {
        Some(id) if identifier(&id) => id,
        None if e.action == Add => {
            new_id(&format!("{kind}{}_", e.revision), rows.iter().map(|r| r.1))
        }
        _ => return Err("Specify a valid routing ID.".into()),
    };
    let old = rows.iter().position(|r| r.1 == id);
    if e.kind == RouteKind::Insert
        && old.is_some_and(|i| track.inserts[i].device.is_some())
        && (e.action == Delete || e.position.is_some())
    {
        return Err("Use edit_plugin_device to move or delete an occupied insert.".into());
    }
    match (e.action, old) {
        (Add, Some(_)) => return Err(format!("Duplicate {kind} ID '{id}'.")),
        (Update | Delete, None) => return Err(format!("Unknown {kind} ID '{id}'.")),
        (Delete, Some(i)) => {
            text.replace(rows[i].0, "");
            return Ok(text.finish(None));
        }
        _ => {}
    }
    let body = match e.kind {
        RouteKind::Send => {
            let original = old.map(|i| &track.sends[i]);
            let target = e
                .target
                .as_deref()
                .or_else(|| original.map(|s| s.target.as_str()))
                .ok_or("Specify a send destination.")?;
            let mut parts = target.split(':');
            let track_id = parts.next().unwrap();
            let insert = parts.next();
            if let Some(bus) = parts.next() {
                input_bus_index(bus)?;
            }
            if !identifier(track_id)
                || insert.is_some_and(|s| !identifier(s))
                || parts.next().is_some()
            {
                return Err(
                    "Use a track ID, track:insert or track:insert:bus for the send destination."
                        .into(),
                );
            }
            let tap = e
                .tap
                .as_deref()
                .map(Tap::parse)
                .transpose()?
                .unwrap_or_else(|| original.map_or(Tap::Post, |s| s.tap.clone()));
            let gain = e
                .gain_db
                .unwrap_or_else(|| original.map_or(0., |s| f64::from(s.gain_db)));
            if !(-90.0..=12.0).contains(&gain) {
                return Err("Send gain must be between -90 and +12 dB.".into());
            }
            let gain = gain as f32;
            if original.is_some_and(|s| s.target == target && s.tap == tap && s.gain_db == gain) {
                return Ok(text.finish(None));
            }
            format!("send {id} {} {target} {gain}", tap.key())
        }
        RouteKind::Insert => {
            let current = old.map(|i| track.inserts[i].latency_frames);
            let frames = e.latency_frames.or(current).unwrap_or(0);
            if frames > MAX_INSERT_FRAMES {
                return Err("Insert latency must be between 0 and 16384 frames.".into());
            }
            if current == Some(frames) && e.position.is_none_or(|i| Some(i) == old) {
                return Ok(text.finish(None));
            }
            format!("insert {id} {frames}")
        }
    };
    let position = e.position.or(old).unwrap_or(rows.len());
    if position >= rows.len() + usize::from(old.is_none()) {
        return Err("Insert position is outside the chain.".into());
    }
    if let Some(i) = old {
        let line = rows[i].0;
        if i == position {
            text.replace(line, &body);
        } else {
            let at = rows[position].0 + usize::from(i < position);
            let moved = if e.latency_frames.is_none() {
                text.lines[line].to_owned()
            } else {
                replace_body(text.lines[line], &body)
            };
            text.patches.push((line..line + 1, String::new()));
            text.insert(at, moved);
        }
    } else {
        let at = rows.get(position).map_or(end, |r| r.0);
        text.insert(at, format!("    {body}{}", text.newline));
    }
    Ok(text.finish(None))
}

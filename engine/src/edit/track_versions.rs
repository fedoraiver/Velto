//! Version ownership is a placement option. Active rows remain ordinary clip rows.
mod bindings;
#[cfg(test)]
mod tests;

pub(crate) use bindings::duplicate_bindings;
pub(super) use bindings::remove_track_bindings;

use super::{Edit, Text, clips, code, find_track, quoted};
use crate::model::{
    Clip, Project, Track,
    track_versions::{MAIN, MAX_VERSIONS, TrackVersion, TrackVersionAction, TrackVersionEdit},
};
use std::collections::HashMap;

fn fresh(prefix: &str) -> String {
    format!("{prefix}_{:032x}", rand::random::<u128>())
}

fn declaration(id: &str, name: &str, active: bool, selected: Option<&str>) -> String {
    let state = if active { "active" } else { "inactive" };
    let mut row = format!("track_version {id} {state} {}", quoted(name));
    if let Some(clip) = selected {
        row.push_str(" selected ");
        row.push_str(clip);
    }
    row
}

fn write_version(text: &mut Text, track: &Track, line: usize, row: &str) {
    if line == 0 {
        text.insert(track.line + 1, format!("  {row}{}", text.newline));
    } else {
        text.replace(line, row);
    }
}

// A source entered by hand can put the owner before other options. Skip complete
// key/value pairs so an extension value or a pattern called "version" survives.
fn activate_row(body: &str, media: bool) -> Result<String, String> {
    let mut rest = body;
    let advance = |rest: &mut &str| {
        *rest = rest.trim_start();
        let len = rest.split_whitespace().next().map_or(0, str::len);
        *rest = &rest[len..];
    };
    for _ in 0..if media { 6 } else { 4 } {
        advance(&mut rest);
    }
    while !rest.is_empty() {
        let prefix = &body[..body.len() - rest.len()];
        let owner = rest.split_whitespace().next() == Some("version");
        advance(&mut rest);
        advance(&mut rest);
        if owner {
            return Ok(format!("{prefix}{rest}"));
        }
    }
    Err("Missing placement version.".into())
}

fn activate(text: &mut Text, version: &TrackVersion) -> Result<Option<String>, String> {
    text.replace(
        version.line,
        &declaration(&version.id, &version.name, true, None),
    );
    for clip in &version.clips {
        let row = activate_row(code(text.lines[clip.line]), clip.media.is_some())?;
        text.replace(clip.line, &row);
    }
    Ok(version.selected.clone())
}

fn duplicate(
    text: &mut Text,
    project: &Project,
    track: &Track,
    selected: Option<&str>,
) -> Result<Option<String>, String> {
    let mut copies = String::new();
    let mut uids = HashMap::new();
    let mut focus = None;
    for clip in &track.clips {
        let id = fresh("clip");
        let body = clips::without_uid(code(text.lines[clip.line]));
        let mut words = body.split_whitespace();
        let keyword = words.next().ok_or("Missing placement keyword.")?;
        let mut row = body[keyword.len()..].trim_start();
        row = row[clip.id.len()..].trim_start();
        copies.push_str(&format!("  {keyword} {id} {row}{}", text.newline));
        uids.insert(clip.uid.as_str(), format!("{}:{id}", track.id));
        if selected == Some(clip.id.as_str()) {
            focus = Some(id);
        }
    }
    text.insert(text.end(track.line), copies);
    bindings::copy(text, project, &uids, None)?;
    Ok(focus)
}

fn remove(text: &mut Text, project: &Project, clips: &[Clip]) -> Result<(), String> {
    bindings::remove(text, project, clips)?;
    for clip in clips {
        text.replace(clip.line, "");
    }
    Ok(())
}

/// The caller supplies the selection of the editing connection, scoped to this track.
pub(crate) fn edit(
    project: &Project,
    source: &str,
    request: TrackVersionEdit,
    selected: Option<&str>,
    persist_selection: bool,
) -> Result<Edit, String> {
    use TrackVersionAction::*;
    let track = find_track(project, &request.track)?;
    if !track.frozen_clips.is_empty() {
        return Err("Thaw the track before editing versions.".into());
    }
    let action = request.action;
    let creates = matches!(action, Create | Duplicate);
    if creates == request.version.is_some() {
        return Err("Supply a version ID only for activate, rename or delete.".into());
    }
    if (creates || action == Rename) != request.name.is_some() {
        return Err("Supply a name only for create, duplicate or rename.".into());
    }
    let name = request.name.as_deref().unwrap_or_default();
    if request.name.is_some() && (name.trim().is_empty() || name.contains(['\r', '\n'])) {
        return Err("A version name must be nonempty and fit on one line.".into());
    }
    let main = TrackVersion {
        id: MAIN.into(),
        name: "Main".into(),
        active: true,
        selected: None,
        clips: Vec::new(),
        line: 0,
    };
    let active = track.active_version().unwrap_or(&main);
    let mut text = Text::new(source, project);
    let selected = selected.filter(|id| track.clips.iter().any(|c| c.id == *id));
    let next = if let Some(id) = &request.version {
        let versions = if track.versions.is_empty() {
            std::slice::from_ref(&main)
        } else {
            &track.versions[..]
        };
        let index = versions
            .iter()
            .position(|v| v.id == *id)
            .ok_or("Unknown track version.")?;
        let target = &versions[index];
        match action {
            Rename => {
                let row = declaration(id, name, target.active, target.selected.as_deref());
                write_version(&mut text, track, target.line, &row);
                return Ok(text.finish(None));
            }
            Delete => {
                if versions.len() == 1 {
                    return Err("Keep at least one version on this track.".into());
                }
                text.replace(target.line, "");
                if !target.active {
                    remove(&mut text, project, &target.clips)?;
                    return Ok(text.finish(None));
                }
                remove(&mut text, project, &track.clips)?;
                let neighbor = &versions[index.checked_sub(1).unwrap_or(1)];
                let focus = activate(&mut text, neighbor)?.filter(|_| persist_selection);
                return Ok(text.finish(Some((track.id.clone(), focus))));
            }
            Activate if target.active => return Ok(text.finish(None)),
            Activate => Some(target),
            _ => unreachable!(),
        }
    } else {
        if track.versions.len() >= MAX_VERSIONS {
            return Err(format!("A track can have at most {MAX_VERSIONS} versions."));
        }
        None
    };

    let row = declaration(
        &active.id,
        &active.name,
        false,
        selected.filter(|_| persist_selection),
    );
    write_version(&mut text, track, active.line, &row);
    for clip in &track.clips {
        let body = code(text.lines[clip.line]);
        text.replace(clip.line, &format!("{body} version {}", active.id));
    }
    let focus = if let Some(target) = next {
        activate(&mut text, target)?.filter(|_| persist_selection)
    } else {
        let row = declaration(&fresh("v"), name, true, None);
        text.insert(text.end(track.line), format!("  {row}{}", text.newline));
        if action == Duplicate {
            duplicate(&mut text, project, track, selected)?
        } else {
            None
        }
    };
    Ok(text.finish(Some((track.id.clone(), focus))))
}

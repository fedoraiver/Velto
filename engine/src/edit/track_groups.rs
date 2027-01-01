//! Group edits are patches against the same source snapshot as ordinary track edits.
mod mix;
pub(super) use mix::Mix;
pub(crate) use mix::{clear_switches, permitted};

use super::{Edit, Text, property};
use crate::{
    format::identifier,
    model::{
        Project, Track,
        track_groups::{GroupEdit, Link, TrackGroup},
    },
};
use std::collections::HashSet;

/// Also validate forward references from the text reader on their declaration line.
pub(crate) fn validate<'a>(
    project: &Project,
    groups: impl IntoIterator<Item = &'a TrackGroup>,
) -> Result<(), (usize, String)> {
    let mut groups = groups.into_iter().peekable();
    if groups.peek().is_none() {
        return Ok(());
    }
    let mut available: HashSet<_> = project.tracks.iter().map(|t| t.id.as_str()).collect();
    let mut ids = HashSet::new();
    for group in groups {
        let invalid = |message| (group.line, message);
        if !identifier(&group.id) || !ids.insert(&group.id) {
            return Err(invalid("Use a unique, valid track group ID.".into()));
        }
        if group.tracks.len() < 2 {
            return Err(invalid("A track group needs at least two tracks.".into()));
        }
        for id in &group.tracks {
            if !available.remove(id.as_str()) {
                return Err(invalid(format!(
                    "Unknown or repeated track '{id}'. Each track can belong to only one group."
                )));
            }
        }
        for (index, field) in group.links.iter().enumerate() {
            if group.links[..index].contains(field) {
                return Err(invalid(format!(
                    "Duplicate track group link '{}'.",
                    field.key()
                )));
            }
        }
    }
    Ok(())
}

fn declaration(group: &TrackGroup) -> String {
    let state = if group.paused { "paused" } else { "active" };
    let fields = if group.links.is_empty() {
        "none".into()
    } else {
        group
            .links
            .iter()
            .map(|l| l.key())
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "track_group {} {state} {fields} {}",
        group.id,
        group.tracks.join(" ")
    )
}

pub(super) fn edit(project: &Project, source: &str, change: GroupEdit) -> Result<Edit, String> {
    let mut text = Text::new(source, project);
    let existing = |id: &str| {
        project
            .track_groups
            .iter()
            .find(|group| group.id == id)
            .ok_or("Unknown track group.")
    };
    let group = match change {
        GroupEdit::Create {
            id,
            tracks,
            links,
            paused,
        } => TrackGroup {
            id,
            tracks,
            links,
            paused,
            line: 0,
        },
        GroupEdit::Update {
            id,
            tracks,
            links,
            paused,
        } => {
            if tracks.is_none() && links.is_none() && paused.is_none() {
                return Err("Specify tracks, links or paused for a group update.".into());
            }
            let old = existing(&id)?;
            let mut next = old.clone();
            if let Some(tracks) = tracks {
                next.tracks = tracks;
            }
            if let Some(links) = links {
                next.links = links;
            }
            if let Some(paused) = paused {
                next.paused = paused;
            }
            if &next == old {
                return Ok(text.finish(None));
            }
            next
        }
        GroupEdit::Delete { id } => {
            text.replace(existing(&id)?.line, "");
            return Ok(text.finish(None));
        }
    };
    let others = project.track_groups.iter().filter(|g| g.line != group.line);
    validate(project, others.chain([&group])).map_err(|(_, reason)| reason)?;
    let body = declaration(&group);
    if body.len() > crate::model::source::MAX_LINE {
        return Err("Track group declaration exceeds 16 KiB.".into());
    }
    if group.line == 0 {
        text.insert(project.tracks[0].line, format!("{body}{}", text.newline));
    } else {
        text.replace(group.line, &body);
    }
    Ok(text.finish(None))
}

pub(super) fn remove_member(text: &mut Text, project: &Project, id: &str) {
    if let Some(group) = project.track_group(id) {
        let mut next = group.clone();
        next.tracks.retain(|track| track != id);
        if next.tracks.len() < 2 {
            text.replace(group.line, "");
        } else {
            text.replace(group.line, &declaration(&next));
        }
    }
}

/// The caller owns the anchor block (including a possible move in the same edit).
pub(super) fn color(text: &mut Text, project: &Project, anchor: &Track, value: &str) {
    let Some(group) = project
        .track_group(&anchor.id)
        .filter(|g| g.links(Link::Color))
    else {
        return;
    };
    for track in &project.tracks {
        if track.id != anchor.id && group.contains(&track.id) {
            let range = track.line..text.end(track.line) + 1;
            let mut block = text.lines[range.clone()].concat();
            property(&mut block, Some(1), "color", value);
            text.patches.push((range, block));
        }
    }
}

#[cfg(test)]
mod tests;

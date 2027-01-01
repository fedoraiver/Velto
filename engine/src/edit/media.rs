use super::{Edit, Text, quoted};
use crate::{
    api::{MediaAction, MediaEdit},
    media,
    model::{Project, media::Source},
};

// The path can contain // inside quotes. Only touch the quoted token, or
// the whole declaration when a duration changes or a reference is removed.
fn replace(text: &mut Text, source: &Source, path: Option<&str>, bound: Option<String>) {
    let line = source.line;
    let row = text.lines[line];
    let start = row.find('"').unwrap();
    let end = start + quoted(&source.path).len();
    let body_end = end + row[end..].split("//").next().unwrap().trim_end().len();
    let mut updated = row.to_owned();
    if let Some(path) = path {
        if let Some(bound) = bound {
            updated.replace_range(end..body_end, &format!(" {bound}"));
        }
        if path != source.path {
            updated.replace_range(start..end, &quoted(path));
        }
    } else if row[body_end..].contains("//") {
        updated.replace_range(row.len() - row.trim_start().len()..body_end, "");
    } else {
        updated.clear();
    }
    text.patches.push((line..line + 1, updated));
}

pub fn media(project: &Project, source: &str, e: MediaEdit) -> Result<Edit, String> {
    use MediaAction::*;
    if e.placement.is_some() {
        return Err("Placement requires a direct external media import.".into());
    }
    let mut text = Text::new(source, project);
    let previous = project.media.iter().find(|m| m.id == e.id);
    if !crate::format::identifier(&e.id) {
        return Err("Expected a valid media identifier.".into());
    }
    if e.action == Delete {
        if e.path.is_some()
            || e.duration_seconds.is_some()
            || e.sample_rate.is_some()
            || e.frames.is_some()
        {
            return Err("Delete accepts only a media ID.".into());
        }
        let old = previous.ok_or("Unknown media ID.")?;
        if project
            .tracks
            .iter()
            .flat_map(|t| t.all_clips())
            .any(|c| c.media.as_ref().is_some_and(|m| m.source == e.id))
        {
            return Err("Remove all placements before deleting a media reference.".into());
        }
        replace(&mut text, old, None, None);
    } else {
        let bound = match (e.frames, e.sample_rate, e.duration_seconds) {
            (None, None, Some(seconds))
                if previous
                    .is_some_and(|p| p.frames.is_none() && p.duration_seconds == Some(seconds)) =>
            {
                None
            }
            (None, None, seconds) => seconds.map(|n| n.to_string()),
            (Some(frames), Some(rate), None) => Some(format!("frames {frames} {rate}")),
            _ => return Err("Supply frames with sample_rate instead of duration_seconds.".into()),
        };
        let path = e.path.ok_or("Specify a media path.")?;
        media::validate_path(&path)?;
        if e.action == Add {
            if previous.is_some() {
                return Err("Media ID already exists.".into());
            }
            let seconds = bound.map_or(String::new(), |s| format!(" {s}"));
            text.insert(
                project.tracks[0].line,
                format!("media {} {}{seconds}{}", e.id, quoted(&path), text.newline),
            );
        } else {
            let previous = previous.ok_or("Unknown media ID.")?;
            if (path != previous.path || bound.is_some())
                && project
                    .tracks
                    .iter()
                    .flat_map(|t| t.all_clips())
                    .any(|clip| {
                        clip.media.as_ref().is_some_and(|region| {
                            region.source == e.id && region.edits.ara.is_some()
                        })
                    })
            {
                return Err("Remove ARA bindings before relinking their media source.".into());
            }
            replace(&mut text, previous, Some(&path), bound);
        }
    }
    Ok(text.finish(None))
}

pub(crate) fn batch_relink(
    project: &Project,
    source: &str,
    paths: &std::collections::BTreeMap<String, String>,
) -> Result<Edit, String> {
    if paths.is_empty() {
        return Err("Select at least one missing media reference.".into());
    }
    if project
        .tracks
        .iter()
        .flat_map(|t| t.all_clips())
        .any(|clip| {
            clip.media
                .as_ref()
                .is_some_and(|m| m.edits.ara.is_some() && paths.contains_key(&m.source))
        })
    {
        return Err("Remove ARA bindings before relinking their media source.".into());
    }
    let mut text = Text::new(source, project);
    for item in &project.media {
        if let Some(path) = paths.get(&item.id) {
            media::validate_path(path)?;
            if path == &item.path {
                return Err("The selected media path is unchanged.".into());
            }
            replace(&mut text, item, Some(path), None);
        }
    }
    if text.patches.len() != paths.len() {
        return Err("Unknown media ID.".into());
    }
    Ok(text.finish(None))
}

pub(crate) fn map_media(
    project: &Project,
    source: &str,
    map: impl Fn(&str) -> Result<Option<String>, String>,
) -> Result<String, String> {
    let mut text = Text::new(source, project);
    for m in &project.media {
        if let Some(path) = map(&m.path)? {
            replace(&mut text, m, Some(&path), None);
        }
    }
    Ok(text.finish(None).source)
}

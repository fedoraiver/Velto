//! Clone binding identities in two passes. Links can point forward, and a
//! moved placement can still have a different track in its origin UID.
use super::{Clip, HashMap, Project, Text, Track, code, fresh};
use crate::{
    edit::write_curves,
    model::{
        curves::{CurveInstance, Curves, Target},
        media::ClipParameter,
    },
};
use std::collections::HashSet;

fn owner(instance: &CurveInstance) -> Option<&str> {
    if let Some(note) = &instance.note_id {
        return note.rsplit_once(':').map(|(uid, _)| uid);
    }
    ClipParameter::parse(&instance.target).map(|(uid, _)| uid)
}

pub(super) fn remove(text: &mut Text, project: &Project, clips: &[Clip]) -> Result<(), String> {
    let uids: HashSet<_> = clips.iter().map(|clip| clip.uid.as_str()).collect();
    let removed = project
        .curves
        .instances
        .iter()
        .filter(|i| owner(i).is_some_and(|uid| uids.contains(uid)))
        .map(|i| i.id.as_str())
        .collect();
    remove_instances(text, project, removed, "version")
}

pub(in super::super) fn remove_track_bindings(
    text: &mut Text,
    project: &Project,
    track: &Track,
) -> Result<(), String> {
    let mut removed = HashSet::new();
    for instance in &project.curves.instances {
        // Plugin targets use instance IDs and moved clips keep their original UIDs.
        if project.curve_target(&instance.target)?.track() == track.id {
            removed.insert(instance.id.as_str());
        }
    }
    remove_instances(text, project, removed, "track")
}

fn remove_instances(
    text: &mut Text,
    project: &Project,
    removed: HashSet<&str>,
    owner: &str,
) -> Result<(), String> {
    if removed.is_empty() {
        return Ok(());
    }
    if project.curves.instances.iter().any(|i| {
        !removed.contains(i.id.as_str())
            && i.link
                .as_ref()
                .is_some_and(|link| removed.contains(link.driver.as_str()))
    }) {
        return Err(format!(
            "Unlink curves that depend on this {owner} before deleting it."
        ));
    }
    // Leave reusable shapes, patterns, media and archive resources alone.
    for line in 1..text.lines.len() {
        let mut words = code(text.lines[line]).split_whitespace();
        if words.next() == Some("curve_instance")
            && words.next().is_some_and(|id| removed.contains(id))
        {
            text.replace(line, "");
        }
    }
    Ok(())
}

pub(super) fn copy(
    text: &mut Text,
    project: &Project,
    uids: &HashMap<&str, String>,
    track_copy: Option<(&str, &str)>,
) -> Result<(), String> {
    let mut ids = HashMap::new();
    let mut copies = Curves::default();
    for original in &project.curves.instances {
        let mut next = if let Some(uid) = owner(original) {
            let Some(new_uid) = uids.get(uid) else {
                continue;
            };
            let mut next = original.clone();
            if let Some(note) = &original.note_id {
                // The repeat token is local to the placement and stays unchanged.
                next.note_id = Some(format!("{new_uid}{}", &note[uid.len()..]));
            } else if let Some((_, parameter)) = ClipParameter::parse(&original.target) {
                next.target = parameter.address(new_uid);
            }
            next
        } else {
            let Some((from, _)) = track_copy else {
                continue;
            };
            let Some(target) = Target::parse(&original.target) else {
                continue;
            };
            if target.track() != from {
                continue;
            }
            original.clone()
        };
        // Only a whole-track copy changes the target track. Unbound track
        // automation remains shared by all arrangements on the same track.
        if let Some((from, to)) = track_copy
            && !next.target.starts_with("clip:")
        {
            let mut parts = next.target.splitn(3, ':');
            let kind = parts.next().ok_or("Missing curve target.")?;
            if parts.next() != Some(from) {
                return Err("A note binding targets a different track.".into());
            }
            let key = parts.next().ok_or("Missing curve parameter.")?;
            next.target = format!("{kind}:{to}:{key}");
        }
        next.id = fresh("instance");
        next.transform.id = fresh("transform");
        ids.insert(original.id.as_str(), next.id.clone());
        copies.instances.push(next);
    }
    if copies.instances.is_empty() {
        return Ok(());
    }
    for copy in &mut copies.instances {
        let Some(link) = &mut copy.link else {
            continue;
        };
        if let Some(driver) = ids.get(link.driver.as_str()) {
            link.driver = driver.clone();
        } else if let Some((from, _)) = track_copy {
            // An external driver is a deliberate link. A driver owned by the
            // source track (for example a non-copied plug-in) must not leak back.
            let original = project
                .curves
                .instances
                .iter()
                .find(|i| i.id == link.driver)
                .ok_or("Missing curve driver.")?;
            if project.curve_target(&original.target)?.track() == from {
                return Err(
                    "Unlink curves driven by an uncopied device before duplicating this track."
                        .into(),
                );
            }
        }
    }
    let mut rows = String::new();
    write_curves(&mut rows, &copies);
    let finish = text
        .lines
        .iter()
        .position(|row| code(row) == "finish")
        .ok_or("Missing finish.")?;
    text.insert(finish, rows.replace('\n', text.newline));
    Ok(())
}

/// Called on the complete candidate after the ordinary track duplication edit.
/// The copied rows share their source IDs but never their placement UIDs.
pub(crate) fn duplicate_bindings(
    project: &Project,
    track: &Track,
    new_id: &str,
    source: &str,
) -> Result<String, String> {
    let mut text = Text::new(source, project);
    let first = text
        .lines
        .iter()
        .position(|row| {
            let mut words = code(row).split_whitespace();
            words.next() == Some("track") && words.next() == Some(new_id)
        })
        .ok_or("Missing duplicated track.")?;
    let originals: HashMap<_, _> = track
        .all_clips()
        .map(|clip| (clip.id.as_str(), clip.uid.as_str()))
        .collect();
    let mut uids = HashMap::new();
    for line in first + 1..text.end(first) {
        let body = code(text.lines[line]);
        let mut words = body.split_whitespace();
        let Some(kind @ ("clip" | "media_clip" | "frozen_clip" | "frozen_media_clip")) =
            words.next()
        else {
            continue;
        };
        let local = words.next().ok_or("Missing copied clip ID.")?;
        let &origin = originals.get(local).ok_or("Unknown copied clip ID.")?;
        // Read the actual candidate's identity. Most copies omit the UID and
        // therefore derive it from the new track and the unchanged local ID.
        let fixed = if kind.ends_with("media_clip") { 4 } else { 2 };
        let mut options = words.skip(fixed);
        let mut uid = format!("{new_id}:{local}");
        while let Some(key) = options.next() {
            let value = options.next().ok_or("Missing copied placement option.")?;
            if key == "uid" {
                uid = value.into();
            }
        }
        if uid == origin {
            return Err("A copied placement must have a new UID.".into());
        }
        uids.insert(origin, uid);
    }
    if uids.len() != originals.len() {
        return Err("Missing placements on the duplicated track.".into());
    }
    copy(&mut text, project, &uids, Some((&track.id, new_id)))?;
    Ok(text.finish(None).source)
}

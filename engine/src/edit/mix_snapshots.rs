//! Stage one source edit for a whole snapshot. Nothing here touches live controls.
use super::{Edit, Text, code, parameters, property, quoted};
use crate::model::{
    Project, identifier,
    mix_snapshots::{
        Action, Comparison, Edit as Request, MAX_SNAPSHOTS, MAX_TRACKS, Snapshot, Strip, valid_name,
    },
};
use std::{collections::HashSet, fmt::Write};

pub(crate) fn apply(project: &Project, source: &str, request: &Request) -> Result<Edit, String> {
    if !identifier(&request.id) {
        return Err("Use a valid mix snapshot ID.".into());
    }
    if request
        .name
        .as_deref()
        .is_some_and(|name| !valid_name(name))
    {
        return Err("Use a nonempty single-line name of at most 256 UTF-8 bytes.".into());
    }
    let saved = project.mix_snapshots.iter().find(|s| s.id == request.id);
    let mut text = Text::new(source, project);
    match (request.action, &request.name, &request.tracks) {
        (Action::Save, Some(name), tracks) => {
            if saved.is_some() {
                return Err(format!("Mix snapshot '{}' already exists.", request.id));
            }
            if project.mix_snapshots.len() >= MAX_SNAPSHOTS {
                return Err("Use at most 128 mix snapshots per project.".into());
            }
            capture(project, &mut text, &request.id, name, tracks.as_deref())?;
        }
        (Action::Recall, None, None) => {
            recall(project, &mut text, saved.ok_or("Unknown mix snapshot.")?)?;
        }
        (Action::Rename, Some(name), None) => {
            let snapshot = saved.ok_or("Unknown mix snapshot.")?;
            if snapshot.name != *name {
                let line = header(&text, &snapshot.id)?;
                let body = code(text.lines[line]);
                let start = body.find('"').ok_or("Missing mix snapshot name.")?;
                text.replace(line, &format!("{}{}", &body[..start], quoted(name)));
            }
        }
        (Action::Delete, None, None) => {
            let snapshot = saved.ok_or("Unknown mix snapshot.")?;
            let line = header(&text, &snapshot.id)?;
            text.replace(line, "");
            let mut remaining = snapshot.tracks.len();
            for i in line + 1..text.lines.len() {
                if text.lines[i]
                    .trim_start()
                    .starts_with(crate::model::network::PREFIX)
                {
                    continue;
                }
                let mut words = code(text.lines[i]).split_whitespace();
                match words.next() {
                    None => continue,
                    Some("mix_track") if words.next() == Some(snapshot.id.as_str()) => {
                        text.replace(i, "");
                        remaining -= 1;
                        if remaining == 0 {
                            break;
                        }
                    }
                    _ => break,
                }
            }
            if remaining != 0 {
                return Err("Incomplete mix snapshot.".into());
            }
        }
        _ => {
            return Err("Save requires a name and optional tracks. Rename requires only a name. Recall and delete accept neither.".into());
        }
    }
    Ok(text.finish(None))
}

fn header(text: &Text<'_>, id: &str) -> Result<usize, String> {
    text.lines
        .iter()
        .position(|line| {
            let mut words = code(line).split_whitespace();
            words.next() == Some("mix_snapshot") && words.next() == Some(id)
        })
        .ok_or_else(|| "Missing mix snapshot declaration.".into())
}

fn capture(
    project: &Project,
    text: &mut Text<'_>,
    id: &str,
    name: &str,
    tracks: Option<&[String]>,
) -> Result<(), String> {
    let mut selected: HashSet<_> = match tracks {
        None => project.tracks.iter().map(|t| &t.id).collect(),
        Some(ids) => {
            if !(1..=MAX_TRACKS).contains(&ids.len()) {
                return Err("Use 1 to 1024 tracks per mix snapshot.".into());
            }
            let selected: HashSet<_> = ids.iter().collect();
            if selected.len() != ids.len() {
                return Err("Select one or more distinct tracks.".into());
            }
            selected
        }
    };
    // Reserve historical UIDs too. A new track with the old ID must never inherit
    // its snapshots. Deterministic allocation keeps preview and commit identical.
    let reserved: HashSet<_> = project
        .tracks
        .iter()
        .filter_map(|t| t.mix_uid.as_deref())
        .chain(
            project
                .mix_snapshots
                .iter()
                .flat_map(|s| s.tracks.iter().map(|t| t.mix_uid.as_str())),
        )
        .collect();
    let mut ids = (1..).map(|n| format!("mix_{n}"));
    let mut snapshot = Snapshot {
        id: id.to_owned(),
        name: name.to_owned(),
        tracks: Vec::new(),
    };
    let nl = text.newline;
    for track in &project.tracks {
        if selected.remove(&track.id) {
            let uid = match &track.mix_uid {
                Some(uid) => uid.clone(),
                None => {
                    let uid = ids.find(|uid| !reserved.contains(uid.as_str())).unwrap();
                    text.insert(track.line + 1, format!("  mix_uid {uid}{nl}"));
                    uid
                }
            };
            snapshot.tracks.push(Strip::capture(track, uid));
        }
    }
    if !selected.is_empty() {
        return Err("Unknown track in mix snapshot selection.".into());
    }
    snapshot.validate()?;
    let mut block = format!(
        "mix_snapshot {id} {} {}{nl}",
        snapshot.tracks.len(),
        quoted(name)
    );
    for t in &snapshot.tracks {
        write!(
            block,
            "  mix_track {id} {} {} {} {} {} {}{nl}",
            t.track, t.mix_uid, t.gain_db, t.pan, t.mute, t.solo
        )
        .unwrap();
    }
    let finish = text
        .lines
        .iter()
        .position(|line| code(line) == "finish")
        .ok_or("Missing finish.")?;
    text.insert(finish, block);
    Ok(())
}

fn recall(project: &Project, text: &mut Text<'_>, snapshot: &Snapshot) -> Result<(), String> {
    snapshot.validate()?;
    let mut changes = Vec::new();
    for row in snapshot.compare(project) {
        match row {
            Comparison::Included(track, saved) => {
                if saved.changed(track) {
                    changes.push((track, saved));
                }
            }
            Comparison::Excluded(_) => {}
            Comparison::Missing(saved) | Comparison::Replaced(_, saved) => {
                return Err(format!(
                    "Track '{}' is missing or was replaced. No mix settings were recalled.",
                    saved.track
                ));
            }
        }
    }
    // Edit each changed strip once at its original coordinates. Do not rewrite
    // equivalent numeric spellings, insert defaults or sample automation.
    for (track, saved) in changes {
        let range = track.line..text.end(track.line) + 1;
        let mut block = text.lines[range.clone()].concat();
        if track.gain_db != saved.gain_db {
            property(&mut block, Some(1), "gain", &saved.gain_db.to_string());
        }
        if track.pan != saved.pan {
            property(&mut block, Some(1), "pan", &saved.pan.to_string());
        }
        if (track.mute, track.solo) != (saved.mute, saved.solo) {
            parameters::write_switches(&mut block, 1, (saved.mute, saved.solo));
        }
        text.patches.push((range, block));
    }
    Ok(())
}

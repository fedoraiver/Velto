//! Only differences known to be independent are omitted from the comparison.
//! Keep source rows in order, including plugin_state, unplaced patterns, routing,
//! time maps, curves, media and placement options absent from expanded notes.
use super::{Digest, Fingerprint, Outcome, Sha256, Value, conflict, objects::Evidence};
use crate::model::{Project, parameters::Parameter, track_groups::Link};
use std::collections::HashSet;

pub(super) struct Dependencies {
    input: Input,
    pub(super) new_patterns: Option<Fingerprint>,
}

enum Input {
    Ordinary(Fingerprint),
    Managed(Evidence),
}

impl Dependencies {
    pub(super) fn capture(
        project: &Project,
        source: &str,
        edits: &[Value],
        preview: &Value,
        managed: bool,
    ) -> Option<Self> {
        let input = if managed {
            Input::Managed(Evidence::read(project, source, edits)?)
        } else {
            Input::Ordinary(inputs(project, source, edits)?)
        };
        let staged = preview["source"].as_str()?;
        Some(Self {
            input,
            new_patterns: pattern_names(source, staged),
        })
    }

    pub(super) fn check(&self, project: &Project, source: &str, edits: &[Value]) -> Outcome<()> {
        match &self.input {
            Input::Managed(expected) => expected.check(project, source, edits),
            Input::Ordinary(input) if inputs(project, source, edits) != Some(*input) => {
                Err(conflict(
                    "A target track, placement, shared pattern or project dependency changed.",
                ))
            }
            Input::Ordinary(_) => Ok(()),
        }
    }
}

// The batch has already passed strict preview. Follow each requested base
// control once per group. Recording a point never reads a peer's base value.
pub(super) fn linked_targets<'a>(
    project: &'a Project,
    edits: &[Value],
    mut visit: impl FnMut(&'a str, Link),
) {
    if project.track_groups.is_empty() {
        return;
    }
    let mut seen = HashSet::new();
    let mut include = |track: &str, link: Link| {
        if let Some(group) = project.track_group(track)
            && group.links(link)
            && seen.insert((&group.id, link.key()))
        {
            for id in &group.tracks {
                visit(id, link);
            }
        }
    };
    for edit in edits {
        match edit["op"].as_str() {
            Some("set_track") => {
                if let Some(id) = edit["track"].as_str() {
                    for key in Parameter::ALL {
                        if !edit[key.key()].is_null() {
                            include(id, key.into());
                        }
                    }
                }
            }
            Some("set_parameter") if edit["record_at"].is_null() => {
                if let Some((track, key)) = edit["address"]
                    .as_str()
                    .and_then(|a| Parameter::resolve(project, a))
                {
                    include(&track.id, key.into());
                }
            }
            Some("edit_track") if edit["action"] == "update" && !edit["color"].is_null() => {
                if let Some(id) = edit["track"].as_str() {
                    include(id, Link::Color);
                }
            }
            _ => {}
        }
    }
}

// Keep the original, track-wide comparison in ordinary sessions.
fn targets<'a>(project: &'a Project, edits: &'a [Value]) -> Option<HashSet<&'a str>> {
    let mut tracks = HashSet::new();
    let mut adding_notes = false;
    for edit in edits {
        let op = edit["op"].as_str()?;
        let action = edit["action"].as_str();
        if op == "edit_note" && action == Some("add") {
            // New note IDs contain the revision. Only allow a suffix of adds,
            // so no later edit can depend on an ID from the original preview.
            adding_notes = true;
        } else if adding_notes {
            return None;
        }
        let id = match op {
            "set_track" | "set_midi_chain" | "edit_track_version" => edit["track"].as_str()?,
            "set_parameter" if edit["record_at"].is_null() => {
                let (track, _) = Parameter::resolve(project, edit["address"].as_str()?)?;
                &track.id
            }
            "edit_note"
                if adding_notes
                    || (matches!(action, Some("update" | "delete" | "quantize"))
                        && (!edit["note_id"].is_null() || !edit["note_ids"].is_null())) =>
            {
                edit["track"].as_str()?
            }
            "edit_clip"
                if matches!(
                    action,
                    Some(
                        "add"
                            | "update"
                            | "duplicate"
                            | "delete"
                            | "split"
                            | "trim"
                            | "slip"
                            | "crossfade"
                    )
                ) =>
            {
                if let Some(destination) = edit["target_track"].as_str() {
                    tracks.insert(destination);
                }
                edit["track"].as_str()?
            }
            _ => return None,
        };
        tracks.insert(id);
    }
    linked_targets(project, edits, |id, link| {
        if matches!(link, Link::Gain | Link::Pan) {
            tracks.insert(id);
        }
    });
    Some(tracks)
}

fn inputs(project: &Project, source: &str, edits: &[Value]) -> Option<Fingerprint> {
    let tracks = targets(project, edits)?;
    let patterns: HashSet<_> = project
        .tracks
        .iter()
        .filter(|t| tracks.contains(t.id.as_str()))
        .flat_map(|t| t.all_clips())
        .map(|c| c.pattern.as_str())
        .collect();
    // Linked curves can follow a note across tracks. Shared instrument parts
    // can also feed another track. Keep every placement and note in those cases.
    let separate = project.instrument_parts.is_empty()
        && project
            .curves
            .instances
            .iter()
            .all(|c| c.note_id.is_none() && c.link.is_none());
    let mut hash = Sha256::new();
    let mut other_track = false;
    let mut other_pattern = false;
    for line in source.split_inclusive('\n') {
        // On validated text the command and the identifiers used here are
        // unquoted tokens. Hash the original bytes for everything else.
        let mut words = line.split("//").next()?.split_whitespace();
        match words.next() {
            Some("track") => other_track = !tracks.contains(words.next()?),
            Some("pattern") => other_pattern = separate && !patterns.contains(words.next()?),
            Some("end") => {
                other_track = false;
                other_pattern = false;
            }
            Some("gain" | "pan") if other_track => continue,
            Some("note" | "step") if other_pattern => continue,
            Some("clip") if separate && other_track => {
                let id = words.next()?;
                let _position = words.next()?;
                let pattern = words.next()?;
                if !patterns.contains(pattern) {
                    // Allow a move in time only. Preserve ownership, order,
                    // repeat, transpose and UID even on unrelated tracks.
                    hash.update(format!("clip {id} * {pattern}"));
                    for option in words {
                        hash.update(b" ");
                        hash.update(option);
                    }
                    hash.update(b"\n");
                    continue;
                }
            }
            _ => {}
        }
        hash.update(line);
    }
    Some(hash.finalize().into())
}

fn declarations(source: &str) -> impl Iterator<Item = &str> {
    source.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        if words.next()? != "pattern" {
            return None;
        }
        words.next()
    })
}

pub(super) fn pattern_names(source: &str, staged: &str) -> Option<Fingerprint> {
    let existing: HashSet<_> = declarations(source).collect();
    let mut added = declarations(staged)
        .filter(|id| !existing.contains(*id))
        .peekable();
    added.peek()?;
    let mut hash = Sha256::new();
    for id in added {
        hash.update(id);
        hash.update(b"\n");
    }
    Some(hash.finalize().into())
}

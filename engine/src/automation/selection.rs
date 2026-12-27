//! Resolve a window or headless selection against exactly one project revision.
use super::{Outcome, Value, invalid, json};
use crate::api::Selection;
use crate::model::{BeatRange, Clip, MAX_PIANO_MARKS, Note, PianoMark, Project, Track};
use std::collections::HashSet;

pub(super) fn occurrence(t: &Track, c: &Clip, n: &Note) -> Value {
    json!({"id":n.id,"source_id":n.source_id,"track":t.id,"clip":c.id,"clip_uid":c.uid,
           "pattern":c.pattern,"start":n.start,"project_start":c.start+n.start,
           "length":n.length,"midi":n.midi,"velocity":n.velocity})
}

pub(super) const FIELDS: &[&str] = &["track", "clip", "tracks", "clip_uids", "note_ids", "range"];

pub(super) fn piano_marks(arguments: &Value, project: &Project) -> Outcome<Vec<PianoMark>> {
    let marks = arguments["marks"]
        .as_array()
        .filter(|v| v.len() <= MAX_PIANO_MARKS)
        .ok_or_else(|| invalid(format!("Expected up to {MAX_PIANO_MARKS} piano marks.")))?;
    marks
        .iter()
        .map(|row| {
            let mark: PianoMark =
                serde_json::from_value(row.clone()).map_err(|e| invalid(e.to_string()))?;
            let range = BeatRange {
                start: mark.start,
                end: mark.start + mark.length,
            };
            if mark.midi > 127 || !range.within(project.beats()) {
                return Err(invalid(
                    "Piano marks require pitch 0 to 127 and a positive span within the project.",
                ));
            }
            Ok(mark)
        })
        .collect()
}

fn unique<'a>(list: &'a [String], kind: &str) -> Outcome<HashSet<&'a str>> {
    let ids: HashSet<_> = list.iter().map(String::as_str).collect();
    if ids.len() != list.len() {
        return Err(invalid(format!("Duplicate {kind} in selection.")));
    }
    Ok(ids)
}

fn checked_tracks<'a>(project: &[Track], ids: &'a [String]) -> Outcome<HashSet<&'a str>> {
    let tracks = unique(ids, "track")?;
    if project
        .iter()
        .filter(|t| tracks.contains(t.id.as_str()))
        .count()
        != tracks.len()
    {
        return Err(invalid("Unknown selected track."));
    }
    Ok(tracks)
}

fn check_range(range: Option<BeatRange>, length: f64) -> Outcome<()> {
    if range.is_some_and(|r| !r.within(length)) {
        return Err(invalid(
            "Expected 0 <= range.start < range.end <= project length in beats.",
        ));
    }
    Ok(())
}

pub(super) fn resolve(
    project: Option<&Project>,
    explicit: Option<Value>,
    view: &Value,
) -> Outcome<Value> {
    // A focused clip can be outside a multi-track marquee. Only legacy single-clip
    // selections use focus as a constraint on the selected occurrences.
    let input = explicit.unwrap_or_else(|| {
        FIELDS
            .iter()
            .filter_map(|&k| view.get(k).map(|v| (k.to_owned(), v.clone())))
            .collect()
    });
    let sel: Selection = serde_json::from_value(input).map_err(|e| invalid(e.to_string()))?;
    let project_tracks = project.map_or(&[][..], |p| p.tracks.as_slice());
    check_range(sel.range, project.map_or(0., Project::beats))?;
    let focus = sel
        .track
        .as_ref()
        .map(|id| {
            project_tracks
                .iter()
                .find(|t| t.id == *id)
                .ok_or_else(|| invalid("Unknown selected track."))
        })
        .transpose()?;
    let clip = sel
        .clip
        .as_ref()
        .map(|id| {
            focus
                .and_then(|t| t.clips.iter().find(|c| c.id == *id || c.uid == *id))
                .ok_or_else(|| invalid("Unknown selected clip. Supply its track and ID or UID."))
        })
        .transpose()?;
    let tracks = checked_tracks(project_tracks, sel.tracks.as_deref().unwrap_or_default())?;
    let mut clips = unique(sel.clip_uids.as_deref().unwrap_or_default(), "clip UID")?;
    let mut wanted = unique(sel.note_ids.as_deref().unwrap_or_default(), "note ID")?;
    let multi = sel.tracks.is_some() || sel.clip_uids.is_some();
    let by_range = sel.note_ids.is_none() && sel.range.is_some();
    let mut notes = Vec::new();
    let mut track_ids = Vec::new();
    let mut clip_uids = Vec::new();
    for t in project_tracks {
        if sel.tracks.is_some() && !tracks.contains(t.id.as_str())
            || !multi && focus.is_some_and(|f| f.id != t.id)
        {
            continue;
        }
        let before = clip_uids.len();
        for c in &t.clips {
            if !multi && clip.is_some_and(|f| c.uid != f.uid)
                || sel.range.is_some_and(|r| !r.overlaps(c.start, c.length))
                || sel.clip_uids.is_some() && !clips.remove(c.uid.as_str())
            {
                continue;
            }
            let count = notes.len();
            if by_range || !wanted.is_empty() {
                for n in &c.notes {
                    if sel
                        .range
                        .is_none_or(|r| r.overlaps(c.start + n.start, n.length))
                        && (by_range || wanted.remove(n.id.as_str()))
                    {
                        notes.push(occurrence(t, c, n));
                    }
                }
            }
            if count != notes.len()
                || sel.clip_uids.is_some()
                || by_range
                || (!multi && clip.is_some())
            {
                clip_uids.push(&c.uid);
            }
        }
        if before != clip_uids.len()
            || sel.tracks.is_some()
            || !multi && focus.is_some()
            || by_range && sel.clip_uids.is_none()
        {
            track_ids.push(&t.id);
        }
    }
    if !wanted.is_empty() || !clips.is_empty() {
        return Err(invalid(
            "A selected occurrence or clip is missing or outside its scope.",
        ));
    }
    Ok(
        json!({"track":sel.track,"clip":clip.map(|c|&c.id),"tracks":track_ids,"clip_uids":clip_uids,
        "note_ids":notes.iter().map(|n|&n["id"]).collect::<Vec<_>>(),"notes":notes,"range":sel.range}),
    )
}

#[derive(Default)]
pub(super) struct QueryScope {
    pub tracks: Option<HashSet<String>>,
    pub clip_uids: Option<HashSet<String>>,
    pub range: Option<BeatRange>,
}

impl QueryScope {
    pub fn take(filter: &mut Value, project: &Project) -> Outcome<Self> {
        let fields = filter
            .as_object_mut()
            .ok_or_else(|| invalid("Expected a filter object."))?;
        let tracks = fields
            .remove("tracks")
            .map(|v| -> Outcome<_> {
                let ids: Vec<String> =
                    serde_json::from_value(v).map_err(|e| invalid(e.to_string()))?;
                checked_tracks(&project.tracks, &ids)?;
                Ok(ids.into_iter().collect())
            })
            .transpose()?;
        let clip_uids = fields
            .remove("clip_uids")
            .map(|v| -> Outcome<_> {
                let ids: Vec<String> =
                    serde_json::from_value(v).map_err(|e| invalid(e.to_string()))?;
                let selected = unique(&ids, "clip UID")?;
                if project
                    .tracks
                    .iter()
                    .flat_map(|t| &t.clips)
                    .filter(|c| selected.contains(c.uid.as_str()))
                    .count()
                    != ids.len()
                {
                    return Err(invalid("Unknown clip UID."));
                }
                Ok(ids.into_iter().collect())
            })
            .transpose()?;
        let range = fields
            .remove("range")
            .map(|v| serde_json::from_value(v).map_err(|e| invalid(e.to_string())))
            .transpose()?;
        check_range(range, project.beats())?;
        Ok(Self {
            tracks,
            clip_uids,
            range,
        })
    }
}

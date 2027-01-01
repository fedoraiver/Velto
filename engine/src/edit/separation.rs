//! Translate one reviewed handoff to the same ordered edits as Arrangement.
//! No resource is published while building this list.
use super::new_id;
use crate::model::{BeatRange, Clip, Project, Track, media::ClipParameter};
use serde_json::{Value, json};
use velto_protocol::separation::Stem;

pub(crate) fn can_mute(project: &Project, clip: &Clip, range: BeatRange) -> bool {
    let left = !BeatRange::same_beat(range.start, clip.start);
    let right = !BeatRange::same_beat(range.end, clip.start + clip.length);
    if clip
        .media
        .as_ref()
        .is_none_or(|r| r.edits.ara.is_some() || r.edits.muted)
    {
        return false;
    }
    if !left && !right {
        return true;
    }
    // A split forks the right UID and clears fades on the cut edges. Do
    // not silently detach automation or change a fade outside the muted part.
    let Some(region) = &clip.media else {
        return false;
    };
    let edits = &region.edits;
    let start = project.seconds_at(clip.start);
    let end = start + region.output_seconds();
    let safe_cut = |beat| {
        let time = project.seconds_at(beat);
        time >= start + edits.fade_in_seconds && time <= end - edits.fade_out_seconds
    };
    (!left || safe_cut(range.start))
        && (!right || safe_cut(range.end))
        && !project.curves.instances.iter().any(|instance| {
            ClipParameter::parse(&instance.target).is_some_and(|(uid, _)| uid == clip.uid)
        })
}

fn mute(
    project: &Project,
    track: &Track,
    clip: &Clip,
    range: BeatRange,
    edits: &mut Vec<Value>,
) -> Result<(), String> {
    if !can_mute(project, clip, range) {
        return Err("Keep the original audible to preserve its fades and automation.".into());
    }
    let mut id = clip.id.clone();
    if !BeatRange::same_beat(range.start, clip.start) {
        edits.push(json!({"op":"edit_clip","action":"split","track":track.id,
            "clip":id,"at":range.start}));
        id = super::clips::clip_id(project, track);
    }
    if !BeatRange::same_beat(range.end, clip.start + clip.length) {
        edits.push(json!({"op":"edit_clip","action":"split","track":track.id,
            "clip":id,"at":range.end}));
    }
    edits.push(json!({"op":"edit_clip","action":"update","track":track.id,
        "clip":id,"muted":true}));
    Ok(())
}

pub(crate) fn edits(
    project: &Project,
    clip_uid: &str,
    range: BeatRange,
    results: &[(Stem, &crate::model::media::Source)],
    group: bool,
    mute_original: bool,
) -> Result<Vec<Value>, String> {
    let (index, track, clip) = project
        .tracks
        .iter()
        .enumerate()
        .find_map(|(i, t)| {
            let c = t.clips.iter().find(|c| c.uid == clip_uid)?;
            Some((i, t, c))
        })
        .ok_or("Unknown media clip.")?;
    if results.is_empty()
        || clip.media.is_none()
        || !range.within(project.beats())
        || range.start < clip.start
        || range.end > clip.start + clip.length
    {
        return Err("Choose stems for a range inside the original clip.".into());
    }
    let mut edits = Vec::new();
    if mute_original {
        mute(project, track, clip, range, &mut edits)?;
    }
    let mut tracks = Vec::<String>::new();
    let seconds = project.seconds_at(range.end) - project.seconds_at(range.start);
    for (stem, source) in results {
        let origins = project
            .tracks
            .iter()
            .flat_map(|t| t.all_clips())
            .filter_map(|c| c.uid.split_once(':').map(|p| p.0));
        let reserved = project.tracks.iter().map(|t| t.id.as_str()).chain(origins);
        let id = new_id("track", reserved.chain(tracks.iter().map(String::as_str)));
        let duration = seconds.min(source.duration_seconds.ok_or("Missing stem duration.")?);
        edits.push(json!({"op":"edit_media","action":"add","id":source.id,
            "path":source.path,"frames":source.frames,"sample_rate":source.sample_rate}));
        edits.push(json!({"op":"edit_track","action":"add","name":stem.label(),
            "position":index + 1 + tracks.len()}));
        edits.push(json!({"op":"edit_clip","action":"add","track":id,
            "media_id":source.id,"start":range.start,"duration_seconds":duration}));
        tracks.push(id);
    }
    if group && tracks.len() > 1 {
        let id = format!("uvr_{:032x}", rand::random::<u128>());
        edits.push(json!({"op":"edit_track","action":"group","group":{
            "action":"create","id":id,"tracks":tracks,"links":[]}}));
    }
    Ok(edits)
}

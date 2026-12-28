//! Local media references. Loading, editing and copying projects never stat media.
use crate::model::Project;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(crate) mod access;

/// Admission and the export worker must agree on exactly what feeds the WAV.
pub(crate) fn isolate_selection(
    project: &mut Project,
    selection: &crate::model::Consolidation,
    start: f64,
    end: f64,
    sample_rate: u32,
) -> Result<(), String> {
    let Some(id) = &selection.freeze_track else {
        return isolate_clips(project, &selection.clips, start, end, sample_rate);
    };
    let track = project
        .tracks
        .iter()
        .find(|t| &t.id == id)
        .ok_or("Unknown track.")?;
    if !track.frozen_clips.is_empty() {
        return Err("This track is already frozen. Thaw it first.".into());
    }
    if !track.inserts.is_empty() {
        return Err("Freeze supports built-in instruments without inserts or plug-ins. Remove the inserts first.".into());
    }
    if track.output.is_some()
        || !track.sends.is_empty()
        || project.tracks.iter().any(|t| {
            t.output.as_ref() == Some(id)
                || t.sends
                    .iter()
                    .any(|s| s.target.split(':').next() == Some(id.as_str()))
        })
    {
        return Err(
            "Freeze requires a direct master output without sends, sidechains or incoming routes."
                .into(),
        );
    }
    if track.clips.iter().any(|c| c.media.is_some())
        || !track.clips.iter().any(|c| !c.notes.is_empty())
    {
        return Err("Freeze requires a track with instrument notes and no media clips.".into());
    }
    if start != 0.
        || end != project.beats()
        || !track.clips.iter().map(|c| &c.uid).eq(&selection.clips)
    {
        return Err("Freeze requires the complete track and project range.".into());
    }
    for instance in &project.curves.instances {
        let target = project.curve_target(&instance.target)?;
        if target.track() == id && !matches!(target, crate::model::curves::Target::Parameter { .. })
        {
            return Err("Freeze supports gain and pan automation only. Remove instrument, MIDI or note curves first.".into());
        }
    }
    project.tracks.retain(|t| &t.id == id);
    project.media.clear();
    neutralize_track(project);
    Ok(())
}

pub(crate) fn isolate_clips(
    project: &mut Project,
    clips: &[String],
    start: f64,
    end: f64,
    sample_rate: u32,
) -> Result<(), String> {
    use crate::model::{BeatRange, media::ClipParameter};
    use std::collections::HashSet;

    let selected: HashSet<_> = clips.iter().map(String::as_str).collect();
    if selected.is_empty() || selected.len() != clips.len() {
        return Err("Select distinct media clip UIDs.".into());
    }
    let requirements = crate::audio::media::Requirements::new(project);
    let mut track_id = None;
    let mut count = 0;
    for track in &project.tracks {
        for clip in track
            .clips
            .iter()
            .filter(|c| selected.contains(c.uid.as_str()))
        {
            let region = clip.media.as_ref().ok_or("Select only media clips.")?;
            if track_id
                .replace(track.id.as_str())
                .is_some_and(|id| id != track.id)
            {
                return Err("Consolidate clips from one track at a time.".into());
            }
            let last = clip.start + clip.length;
            if (clip.start < start && !BeatRange::same_beat(clip.start, start))
                || (last > end && !BeatRange::same_beat(last, end))
                || project.frame_at(clip.start, sample_rate.into())
                    >= project.frame_at(last, sample_rate.into())
            {
                return Err("Include each complete clip and at least one frame per clip.".into());
            }
            requirements.check(clip, region)?;
            if !region.edits.extensions.is_empty() {
                return Err("Consolidation cannot preserve unknown clip extensions.".into());
            }
            count += 1;
        }
    }
    if count != selected.len() {
        return Err("Unknown media clip UID.".into());
    }
    if project.curves.instances.iter().any(|instance| {
        ClipParameter::parse(&instance.target).is_some_and(|(uid, _)| selected.contains(uid))
    }) {
        return Err(
            "Remove shared curve bindings from the selected clips before consolidating.".into(),
        );
    }
    let id = track_id.unwrap().to_owned();
    project.tracks.retain(|t| t.id == id);
    if !project.tracks[0].frozen_clips.is_empty() {
        return Err("Thaw the track before consolidating its media clip.".into());
    }
    project.tracks[0]
        .clips
        .retain(|c| selected.contains(c.uid.as_str()));
    neutralize_track(project);
    Ok(())
}

/// Leave the original mix in the document so it is applied exactly once.
fn neutralize_track(project: &mut Project) {
    let track = &mut project.tracks[0];
    track.output = None;
    track.sends.clear();
    track.inserts.clear();
    track.automation.clear();
    track.gain_db = 0.;
    track.pan = 0.;
    track.mute = false;
    track.solo = false;
    project.curves = Default::default();
}

pub fn validate_path(path: &str) -> Result<(), String> {
    let normalized = path.replace('\\', "/");
    let rest = if normalized.as_bytes().get(1) == Some(&b':')
        && normalized.as_bytes()[0].is_ascii_alphabetic()
        && normalized.as_bytes().get(2) == Some(&b'/')
    {
        &normalized[2..]
    } else {
        &normalized
    };
    if path.trim().is_empty()
        || path.chars().any(char::is_control)
        || rest.contains(':')
        || rest.starts_with("//")
        || path.starts_with('\\')
        || normalized.ends_with('/')
        || Path::new(path).file_name().is_none()
    {
        return Err("Use a nonempty local file path without URLs, network shares, device prefixes or file streams.".into());
    }
    Ok(())
}

/// Keep foreign absolute paths inert when a project moves between operating systems.
fn foreign(path: &str) -> bool {
    if cfg!(windows) {
        path.starts_with('/')
    } else {
        path.as_bytes().get(1) == Some(&b':')
    }
}

pub fn resolve(project: &Path, path: &str) -> Option<PathBuf> {
    if foreign(path) {
        return None;
    }
    let local = path.replace('\\', "/");
    Some(project.with_file_name(local))
}

/// Rebase without canonicalizing the target, which may be offline. Project
/// paths on Windows often have a verbatim prefix after opening a project.
pub fn for_copy(project: &Path, destination: &Path, path: &str) -> Result<Option<String>, String> {
    if project.parent() == destination.parent() || is_anchored(path) {
        return Ok(None);
    }
    anchored(project, path).map(Some)
}

pub fn is_anchored(path: &str) -> bool {
    Path::new(path).is_absolute() || foreign(path)
}

/// Freeze the location of an offline reference before it can outlive the
/// original document. A backup, template or copy may live in another folder.
pub fn anchored(project: &Path, path: &str) -> Result<String, String> {
    if is_anchored(path) {
        return Ok(path.to_owned());
    }
    let target = resolve(project, path).ok_or("Cannot resolve media path.")?;
    let absolute = std::path::absolute(target).map_err(|e| e.to_string())?;
    let name = absolute.to_str().ok_or("Expected a UTF-8 media path.")?;
    let name = name
        .strip_prefix(r"\\?\")
        .unwrap_or(name)
        .replace('\\', "/");
    validate_path(&name)?;
    Ok(name)
}

pub fn check(project: &Path, p: &Project, id: Option<&str>) -> Result<Vec<Value>, String> {
    let mut items = Vec::new();
    for source in &p.media {
        if id.is_some_and(|id| id != source.id) {
            continue;
        }
        let state = match resolve(project, &source.path).map(std::fs::metadata) {
            Some(Ok(m)) if m.is_file() => "available",
            Some(Ok(_)) => "not_file",
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => "inaccessible",
            _ => "missing",
        };
        items.push(json!({"id":source.id,"state":state}));
    }
    if id.is_some() && items.is_empty() {
        return Err("Unknown media ID.".into());
    }
    Ok(items)
}

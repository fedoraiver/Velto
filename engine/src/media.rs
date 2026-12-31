//! Local media references. Parsing project source never opens media files.
use crate::model::Project;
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
    let index = project
        .tracks
        .iter()
        .position(|t| &t.id == id)
        .ok_or("Unknown track.")?;
    let track = &project.tracks[index];
    if !track.frozen_clips.is_empty() {
        return Err("This track is already frozen. Thaw it first.".into());
    }
    if start != 0.
        || end != project.beats()
        || !track.clips.iter().map(|c| &c.uid).eq(&selection.clips)
    {
        return Err("Freeze requires the complete track and project range.".into());
    }
    if track.inserts.iter().any(|slot| slot.device.is_some()) {
        return isolate_plugin_track(project, index);
    }
    if !track.inserts.is_empty() {
        return Err("Remove empty inserts before freezing a built-in instrument.".into());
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

/// Render the strip after its last insert and before its fader. The source
/// document keeps the fader, main output, sends and all sidechain addresses.
fn isolate_plugin_track(project: &mut Project, index: usize) -> Result<(), String> {
    use crate::model::routing::Tap;

    let track = &project.tracks[index];
    let id = &track.id;
    if !track
        .clips
        .iter()
        .any(|clip| clip.media.is_some() || !clip.notes.is_empty())
    {
        return Err("Freeze requires notes or media on the selected track.".into());
    }
    if project
        .instrument_parts
        .iter()
        .any(|part| &part.track == id)
        || track
            .sends
            .iter()
            .any(|send| matches!(send.tap, Tap::Output { .. }))
    {
        return Err(
            "A stereo freeze cannot preserve shared instrument parts or separate plug-in outputs."
                .into(),
        );
    }
    for t in &mut project.tracks {
        t.solo = false;
    }
    let target = &mut project.tracks[index];
    target.output = None;
    target.sends.clear();
    target.mute = false;

    // Keep the original indices and bus layout for the offline host. Only
    // sources admitted by the isolated stem can contribute media to the file.
    let mut route = project.routing().map_err(|(_, reason)| reason)?;
    for edge in route
        .edges
        .iter()
        .flatten()
        .filter(|e| e.target == Some(index))
    {
        // A main feed would play in the file and again through the live
        // connection. A key can be disconnected by bypassing its processor.
        let Some(slot) = edge.sidechain else {
            return Err("Freeze a source track without incoming main outputs or sends. Sidechain inputs are supported.".into());
        };
        if project.tracks[index].inserts[slot].device.is_none() {
            return Err("Connect sidechain inputs to placed devices before freezing.".into());
        }
    }
    route.isolate(&project.tracks, index, false);
    for (source, required) in project.tracks.iter().zip(route.sources) {
        if !required {
            continue;
        }
        for region in source.clips.iter().filter_map(|clip| clip.media.as_ref()) {
            if region.edits.ara.as_ref().is_some_and(|ara| !ara.bypassed) {
                return Err("Bypass active ARA processing before freezing this track or its sidechain inputs.".into());
            }
            if !region.edits.extensions.is_empty() {
                return Err("Freeze cannot render unknown media clip extensions.".into());
            }
        }
    }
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

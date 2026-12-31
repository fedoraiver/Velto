//! Candidate document edits only. The session pins the approved source and processor,
//! checks the revision, stores immutable archives and commits the proposed text.
use super::{Edit, Text, code};
use crate::{
    audio::media::ara::Info,
    model::{
        Clip, Project, Track,
        media::{AraBinding, AraPlayback, Region},
    },
};
use std::ops::Range;

#[cfg(test)]
mod tests;

fn modification_id() -> String {
    format!("m_{:032x}", rand::random::<u128>())
}

pub(crate) fn new_binding(
    module_id: &str,
    class_id: &str,
    fingerprint: &str,
    info: &Info,
) -> Result<AraBinding, String> {
    let sample_rate = info.source_rate as u32;
    if !crate::model::identifier(&info.media_id) || f64::from(sample_rate) != info.source_rate {
        return Err("Expected a media ID and a whole native sample rate.".into());
    }
    let binding = AraBinding {
        module_id: module_id.to_ascii_lowercase(),
        class_id: class_id.to_ascii_uppercase(),
        fingerprint: fingerprint.to_ascii_lowercase(),
        source_id: AraBinding::source_id(&info.media_id, &info.fingerprint),
        source_fingerprint: info.fingerprint.clone(),
        sample_rate,
        source_frames: info.source_frames,
        channels: info.channels,
        modification_id: modification_id(),
        archive_digest: None,
        bypassed: false,
    };
    binding.validate()?;
    Ok(binding)
}

/// The new document restores the original archive into its own modification.
pub(super) fn fork(binding: &mut AraBinding) {
    binding.modification_id = modification_id();
}

fn placement<'a>(
    project: &'a Project,
    clip_uid: &str,
) -> Result<(&'a Track, &'a Clip, &'a Region), String> {
    let (track, clip) = project
        .tracks
        .iter()
        .find_map(|track| {
            let clip = track.clips.iter().find(|c| c.uid == clip_uid)?;
            Some((track, clip))
        })
        .ok_or("Unknown clip UID.")?;
    let region = clip
        .media
        .as_ref()
        .ok_or("ARA requires a media clip UID.")?;
    Ok((track, clip, region))
}

pub(crate) fn playback(
    project: &Project,
    clip_uid: &str,
    info: &Info,
) -> Result<AraPlayback, String> {
    let (_, clip, region) = placement(project, clip_uid)?;
    let binding = region
        .edits
        .ara
        .as_ref()
        .ok_or("Clip has no ARA binding.")?;
    if region.source != info.media_id
        || binding.source_fingerprint != info.fingerprint
        || f64::from(binding.sample_rate) != info.source_rate
        || binding.source_frames != info.source_frames
        || binding.channels != info.channels
    {
        return Err("The prepared media does not match the original ARA source.".into());
    }
    region.edits.validate()?;
    let frames = region.ara_frames()?;
    Ok(AraPlayback {
        source_rate: info.source_rate,
        source_frames: info.source_frames,
        channels: info.channels,
        start_frame: frames.start,
        frame_count: frames.end - frames.start,
        playback_start: project.seconds_at(clip.start),
        playback_duration: region.output_seconds(),
    })
}

/// Locate the option by key, even when a media ID or an extension value is "ara".
/// Keep all surrounding text, including the UID, decimal spelling and comments.
fn option(body: &str) -> Option<(Range<usize>, Range<usize>)> {
    let mut offset = 0;
    let mut token = || {
        let rest = body[offset..].trim_start();
        let start = body.len() - rest.len();
        offset = start + rest.split_whitespace().next()?.len();
        Some(start..offset)
    };
    for _ in 0..6 {
        token()?;
    }
    while let Some(key) = token() {
        let value = token()?;
        if &body[key.clone()] == "ara" {
            return Some((key, value));
        }
    }
    None
}

pub(super) fn fork_row(body: &mut String) {
    if let Some((_, value)) = option(body)
        && let Ok(mut binding) = body[value.clone()].parse::<AraBinding>()
    {
        fork(&mut binding);
        body.replace_range(value, &binding.to_string());
    }
}

fn change(
    project: &Project,
    source: &str,
    clip_uid: &str,
    update: impl FnOnce(&mut Option<AraBinding>) -> Result<(), String>,
) -> Result<Edit, String> {
    let (track, clip, region) = placement(project, clip_uid)?;
    let mut next = region.clone();
    update(&mut next.edits.ara)?;
    next.validate()?;
    let media = project
        .media
        .iter()
        .find(|m| m.id == next.source)
        .ok_or("Unknown media ID.")?;
    if !next.within(media) {
        return Err("ARA clip does not match the declared media bounds.".into());
    }
    let mut text = Text::new(source, project);
    if next.edits.ara != region.edits.ara {
        let mut body = code(text.lines[clip.line]).to_owned();
        match (option(&body), &next.edits.ara) {
            (None, Some(binding)) => body.push_str(&format!(" ara {binding}")),
            (Some((_, value)), Some(binding)) => body.replace_range(value, &binding.to_string()),
            (Some((key, value)), None) => {
                let start = body[..key.start].trim_end().len();
                body.replace_range(start..value.end, "");
            }
            (None, None) => return Err("Missing ARA option in the project text.".into()),
        }
        text.replace(clip.line, &body);
    }
    Ok(text.finish(Some((track.id.clone(), Some(clip.id.clone())))))
}

pub(crate) fn bind(
    project: &Project,
    source: &str,
    clip_uid: &str,
    binding: AraBinding,
) -> Result<Edit, String> {
    change(project, source, clip_uid, |slot| {
        if slot.is_some() {
            return Err("Remove the existing ARA binding before binding another processor.".into());
        }
        *slot = Some(binding);
        Ok(())
    })
}

pub(crate) fn set_bypassed(
    project: &Project,
    source: &str,
    clip_uid: &str,
    bypassed: bool,
) -> Result<Edit, String> {
    change(project, source, clip_uid, |slot| {
        slot.as_mut().ok_or("Clip has no ARA binding.")?.bypassed = bypassed;
        Ok(())
    })
}

pub(crate) fn set_archive(
    project: &Project,
    source: &str,
    clip_uid: &str,
    digest: &str,
) -> Result<Edit, String> {
    let mut edit = change(project, source, clip_uid, |slot| {
        let binding = slot.as_mut().ok_or("Clip has no ARA binding.")?;
        binding.archive_digest = Some(digest.into());
        Ok(())
    })?;
    // An asynchronous capture must not move the user's selection.
    edit.select = None;
    Ok(edit)
}

pub(crate) fn remove(project: &Project, source: &str, clip_uid: &str) -> Result<Edit, String> {
    change(project, source, clip_uid, |slot| {
        slot.take().ok_or("Clip has no ARA binding.")?;
        Ok(())
    })
}

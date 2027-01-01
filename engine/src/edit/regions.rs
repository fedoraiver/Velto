//! Edits are scoped to one placement. The project parser checks the full result,
//! including source bounds and all references, before it can be published.
pub(super) mod parameters;
mod warp;
use super::{Edit, Text, clips::uid_suffix, find_clip, project_position};
use crate::{
    api::{ClipAction, ClipEdit},
    model::{
        BeatRange, Clip, Project, Track,
        media::{FadeShape, Region, Source},
        parameters::Curve,
    },
};
use std::fmt::Write;

pub(super) fn row(project: &Project, id: &str, start: f64, region: &Region) -> String {
    let mut result = format!(
        "media_clip {id} {} {} {} {}",
        project_position(project, start),
        region.source,
        region.offset_seconds,
        region.duration_seconds
    );
    let e = &region.edits;
    for (key, value) in [
        ("gain_db", e.gain_db),
        ("pitch_semitones", e.pitch_semitones),
        ("fade_in_seconds", e.fade_in_seconds),
        ("fade_out_seconds", e.fade_out_seconds),
    ] {
        if value != 0. {
            write!(result, " {key} {value}").unwrap()
        }
    }
    for (key, value) in [
        ("fade_in_shape", e.fade_in_shape),
        ("fade_out_shape", e.fade_out_shape),
    ] {
        let shape = match value {
            FadeShape::Linear => continue,
            FadeShape::EqualPower => "equal_power",
            FadeShape::SCurve => "s_curve",
        };
        write!(result, " {key} {shape}").unwrap();
    }
    if e.muted {
        result.push_str(" muted true")
    }
    if e.reverse {
        result.push_str(" reverse true")
    }
    if e.stretch_ratio != 1. {
        write!(result, " stretch_ratio {}", e.stretch_ratio).unwrap();
    }
    for (i, p) in e.warp.iter().enumerate() {
        result.push_str(if i == 0 { " warp " } else { "," });
        write!(result, "{}:{}:{}", p.id, p.seconds, p.source_seconds).unwrap();
    }
    for (i, p) in e.envelope.iter().enumerate() {
        result.push_str(if i == 0 { " envelope " } else { "," });
        let curve = match p.curve {
            Curve::Linear => "linear",
            Curve::Hold => "hold",
        };
        write!(result, "{}:{}:{}:{curve}", p.id, p.seconds, p.gain_db).unwrap();
    }
    if let Some(binding) = &e.ara {
        write!(result, " ara {binding}").unwrap();
    }
    for (key, value) in &e.extensions {
        write!(result, " {key} {value}").unwrap();
    }
    result
}

pub(super) fn replace(
    text: &mut Text,
    project: &Project,
    track: &Track,
    clip: &Clip,
    region: &Region,
) -> Result<(), String> {
    if clip.media.as_ref() != Some(region) {
        region.validate()?;
        let mut body = row(project, &clip.id, clip.start, region);
        body.push_str(&uid_suffix(clip, track, &clip.id));
        text.replace(clip.line, &body);
    }
    Ok(())
}

pub(super) fn slice(
    project: &Project,
    clip: &Clip,
    start: f64,
    end: f64,
    id: &str,
    split: bool,
) -> Result<String, String> {
    let mut region = clip
        .media
        .as_ref()
        .unwrap()
        .trimmed(project, clip.start, BeatRange { start, end })
        .ok_or("Media interval is too short or outside the project.")?;
    if split {
        // A cut does not create a fade at the two new edges.
        if id == clip.id {
            region.edits.fade_out_seconds = 0.;
            region.edits.fade_out_shape = FadeShape::Linear;
        } else {
            if let Some(binding) = &mut region.edits.ara {
                super::ara::fork(binding);
            }
            region.edits.fade_in_seconds = 0.;
            region.edits.fade_in_shape = FadeShape::Linear;
        }
    }
    if region.edits.ara.is_some() {
        region.validate()?;
    }
    Ok(row(project, id, start, &region))
}

pub(super) fn frames(e: &mut ClipEdit, source: &Source) -> Result<(), String> {
    if let Some(frames) = e.offset_frames {
        if e.offset_seconds.is_some() {
            return Err("Supply only one source offset.".into());
        }
        e.offset_seconds = Some(source.seconds(frames)?);
    }
    if let Some(frames) = e.duration_frames {
        e.duration_seconds = Some(source.seconds(frames)?);
    }
    Ok(())
}

pub(super) fn check(e: &ClipEdit, media: bool) -> Result<(), String> {
    use ClipAction::*;
    let properties = e.gain_db.is_some()
        || e.pitch_semitones.is_some()
        || e.stretch_ratio.is_some()
        || e.warp.is_some()
        || e.warp_edit.is_some()
        || e.reverse.is_some()
        || e.muted.is_some()
        || e.envelope.is_some()
        || e.fade_in_seconds.is_some()
        || e.fade_in_shape.is_some()
        || e.fade_out_seconds.is_some()
        || e.fade_out_shape.is_some();
    if (properties
        || e.offset_frames.is_some()
        || e.duration_frames.is_some()
        || matches!(e.action, Slip | Crossfade))
        && !media
    {
        return Err("Media options require a media placement.".into());
    }
    if properties && !matches!(e.action, Add | Update | Duplicate) {
        return Err("Only media add, update and duplicate accept clip properties.".into());
    }
    if e.warp_edit.is_some() && (e.action != Update || e.warp.is_some()) {
        return Err("Use warp_edit only on update, without warp.".into());
    }
    if e.action != Crossfade && (e.other_clip.is_some() || e.shape.is_some()) {
        return Err("Only crossfade accepts other_clip and shape.".into());
    }
    if e.action == Slip
        && (e.start.is_some()
            || e.length.is_some()
            || e.bars.is_some()
            || e.duration_seconds.is_some()
            || e.duration_frames.is_some()
            || (e.offset_seconds.is_none() && e.offset_frames.is_none()))
    {
        return Err("Slip requires only an absolute source offset.".into());
    }
    if e.action == Crossfade && (e.start.is_some() || e.length.is_some() || e.bars.is_some()) {
        return Err("Crossfade uses the existing overlap.".into());
    }
    Ok(())
}

// Points outside a trimmed window remain addressable. Reading an envelope
// and writing it back must not lose those points or mint new hidden ones.
fn set_envelope(
    region: &mut Region,
    points: Vec<crate::model::media::EnvelopePoint>,
) -> Result<(), String> {
    let hidden = |time: f64| !(0.0..=region.output_seconds()).contains(&time);
    let retained: std::collections::HashMap<_, _> = region
        .edits
        .envelope
        .iter()
        .filter(|p| hidden(p.seconds))
        .map(|p| (p.id.as_str(), p.seconds))
        .collect();
    if points
        .iter()
        .any(|p| hidden(p.seconds) && retained.get(p.id.as_str()) != Some(&p.seconds))
    {
        return Err("New envelope points must lie within the clip in local seconds.".into());
    }
    region.edits.envelope = points;
    Ok(())
}

pub(super) fn apply(
    project: &Project,
    start: f64,
    source: &Source,
    e: &ClipEdit,
    region: &mut Region,
) -> Result<(), String> {
    if let Some(ratio) = e.stretch_ratio {
        region.edits.stretch(ratio);
    }
    if let Some(muted) = e.muted {
        region.edits.muted = muted;
    }
    if let Some(reverse) = e.reverse {
        region.edits.reverse = reverse;
    }
    if let Some(points) = &e.warp {
        warp::replace(region, points.clone())?;
    }
    if let Some(change) = &e.warp_edit {
        warp::edit(project, start, source, region, change)?;
    }
    if let Some(points) = &e.envelope {
        set_envelope(region, points.clone())?;
    }
    let props = &mut region.edits;
    props.gain_db = e.gain_db.unwrap_or(props.gain_db);
    props.pitch_semitones = e.pitch_semitones.unwrap_or(props.pitch_semitones);
    props.fade_in_seconds = e.fade_in_seconds.unwrap_or(props.fade_in_seconds);
    props.fade_out_seconds = e.fade_out_seconds.unwrap_or(props.fade_out_seconds);
    props.fade_in_shape = e.fade_in_shape.unwrap_or(props.fade_in_shape);
    props.fade_out_shape = e.fade_out_shape.unwrap_or(props.fade_out_shape);
    region.validate()
}

pub(super) fn crossfade(
    mut text: Text,
    project: &Project,
    track: &Track,
    left: &Clip,
    e: &ClipEdit,
) -> Result<Edit, String> {
    let right = find_clip(track, e.other_clip.as_deref().ok_or("Specify other_clip.")?)?;
    let mut a = left.media.clone().ok_or("Expected a left media clip.")?;
    let mut b = right.media.clone().ok_or("Expected a right media clip.")?;
    let end = left.start + left.length;
    if !(left.start < right.start && right.start < end && end < right.start + right.length)
        || BeatRange::same_beat(end, right.start)
    {
        return Err(
            "Crossfade requires a left and right media clip with a partial overlap.".into(),
        );
    }
    let overlap = project.seconds_at(end) - project.seconds_at(right.start);
    let shape = e.shape.unwrap_or(FadeShape::EqualPower);
    a.edits.fade_out_seconds = overlap;
    a.edits.fade_out_shape = shape;
    b.edits.fade_in_seconds = overlap;
    b.edits.fade_in_shape = shape;
    replace(&mut text, project, track, left, &a)?;
    replace(&mut text, project, track, right, &b)?;
    Ok(text.finish(Some((track.id.clone(), Some(left.id.clone())))))
}

use super::*;
use crate::{
    api::{AutomationEdit, ParameterValue, PointAction},
    edit::new_id,
    model::media::{ClipParameter, EnvelopePoint},
};

fn seconds(project: &Project, clip: &Clip, beat: f64) -> Result<f64, String> {
    if BeatRange::same_beat(beat, clip.start) {
        return Ok(0.);
    }
    if BeatRange::same_beat(beat, clip.start + clip.length) {
        return Ok(clip.media.as_ref().unwrap().output_seconds());
    }
    if !(clip.start..clip.start + clip.length).contains(&beat) {
        return Err("Automation beat must be inside the media placement.".into());
    }
    Ok(project.seconds_at(beat) - project.seconds_at(clip.start))
}

fn commit(
    project: &Project,
    source: &str,
    track: &Track,
    clip: &Clip,
    region: &Region,
) -> Result<Edit, String> {
    let mut text = Text::new(source, project);
    replace(&mut text, project, track, clip, region)?;
    Ok(text.finish(None))
}

pub(crate) fn set(
    project: &Project,
    source: &str,
    revision: u64,
    address: String,
    value: ParameterValue,
    record_at: Option<f64>,
) -> Result<Edit, String> {
    use ClipParameter::*;
    use ParameterValue::*;
    let (track, clip, key) =
        ClipParameter::resolve(project, &address).ok_or("Unknown clip parameter address.")?;
    let mut region = clip.media.clone().unwrap();
    let e = &mut region.edits;
    if let Some(beat) = record_at {
        let (Gain, Some(value)) = (key, value.number()) else {
            return Err("Only clip gain accepts record_at.".into());
        };
        let time = seconds(project, clip, beat)?;
        let point = e
            .envelope
            .iter()
            .find(|p| BeatRange::same_beat(p.seconds, time));
        return automation(
            project,
            source,
            AutomationEdit {
                address,
                revision,
                action: if point.is_some() {
                    PointAction::Update
                } else {
                    PointAction::Add
                },
                point_id: point.map(|p| p.id.clone()),
                beat: point.is_none().then_some(beat),
                value: Some(value),
                curve: None,
            },
        );
    }
    let value = match value {
        Integer(n) => Number(n as f64),
        other => other,
    };
    match (key, value) {
        (Gain, Number(v)) => e.gain_db = v,
        (FadeIn, Number(v)) => e.fade_in_seconds = v,
        (FadeOut, Number(v)) => e.fade_out_seconds = v,
        (FadeInShape | FadeOutShape, Text(name)) => {
            let shape = serde_json::from_value(serde_json::Value::String(name))
                .map_err(|_| "Unknown fade shape.")?;
            if key == FadeInShape {
                e.fade_in_shape = shape;
            } else {
                e.fade_out_shape = shape;
            }
        }
        (Reverse, Switch(v)) => e.reverse = v,
        (Pitch, Number(v)) => e.pitch_semitones = v,
        (Stretch, Number(v)) => e.stretch(v),
        (ClipParameter::Warp, Points(points)) if points.is_empty() => e.warp.clear(),
        (ClipParameter::Warp, ParameterValue::Warp(points)) => warp::replace(&mut region, points)?,
        (Offset, Number(v)) => region.offset_seconds = v,
        (Duration, Number(v)) => region.duration_seconds = v,
        // Empty arrays deserialize as the first untagged list variant.
        (ClipParameter::Envelope, Points(points)) if points.is_empty() => {
            set_envelope(&mut region, vec![])?
        }
        (ClipParameter::Envelope, ParameterValue::Envelope(points)) => {
            set_envelope(&mut region, points)?;
        }
        _ => return Err(format!("Invalid value type for {}.", key.key())),
    }
    commit(project, source, track, clip, &region)
}

pub(crate) fn automation(
    project: &Project,
    source: &str,
    edit: AutomationEdit,
) -> Result<Edit, String> {
    use PointAction::*;
    let Some((track, clip, ClipParameter::Gain)) = ClipParameter::resolve(project, &edit.address)
    else {
        return Err("Use the clip gain_db address for local automation.".into());
    };
    let mut region = clip.media.clone().unwrap();
    let points = &mut region.edits.envelope;
    let time = edit
        .beat
        .map(|beat| seconds(project, clip, beat))
        .transpose()?;
    let changed = time.is_some() || edit.value.is_some() || edit.curve.is_some();
    if edit.action == Add {
        let id = edit.point_id.unwrap_or_else(|| {
            new_id(
                &format!("p{}_", edit.revision),
                points.iter().map(|p| p.id.as_str()),
            )
        });
        points.push(EnvelopePoint {
            id,
            seconds: time.ok_or("Specify a point beat.")?,
            gain_db: edit.value.ok_or("Specify a point value.")?,
            curve: edit.curve.unwrap_or_default(),
        });
    } else {
        let id = edit.point_id.ok_or("Specify point_id.")?;
        let index = points
            .iter()
            .position(|p| p.id == id)
            .ok_or("Unknown point ID.")?;
        if edit.action == Delete {
            if changed {
                return Err("Delete only accepts the point ID and address.".into());
            }
            points.remove(index);
        } else {
            if !changed {
                return Err("Specify a beat, value or curve to update.".into());
            }
            let p = &mut points[index];
            p.seconds = time.unwrap_or(p.seconds);
            p.gain_db = edit.value.unwrap_or(p.gain_db);
            p.curve = edit.curve.unwrap_or(p.curve);
        }
    }
    points.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    commit(project, source, track, clip, &region)
}

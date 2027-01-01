//! Base parameter edits and beat-addressed automation share the existing save and transaction paths.
use super::{Edit, Text, code, find_track, new_id, property, property_range};
use crate::{
    api::{AutomationEdit, ParameterValue, PointAction},
    format::identifier,
    model::{
        BeatRange, Project, Track,
        parameters::{Curve, Parameter, Point},
    },
};

fn resolve<'a>(project: &'a Project, address: &str) -> Result<(&'a Track, Parameter), String> {
    Parameter::resolve(project, address).ok_or_else(|| "Unknown parameter address.".into())
}

pub(crate) fn declares_solo(source: &str, track: &Track) -> bool {
    track.solo
        || (track.mute && &source[property_range(source, Some(track.line), "solo")] == "true")
}

fn switches(
    source: &mut String,
    track: &Track,
    mute: Option<bool>,
    solo: Option<bool>,
) -> Result<(), String> {
    let next = match (mute, solo) {
        (Some(true), Some(true)) => return Err("Cannot enable mute and solo together.".into()),
        (Some(true), _) => (true, false),
        (_, Some(true)) => (false, true),
        _ => (mute.unwrap_or(track.mute), solo.unwrap_or(track.solo)),
    };
    if next != (track.mute, track.solo) {
        write_switches(source, track.line, next);
    }
    Ok(())
}

pub(super) fn write_switches(source: &mut String, line: usize, next: (bool, bool)) {
    for (key, enabled) in [("mute", next.0), ("solo", next.1)] {
        if enabled {
            property(source, Some(line), key, "true");
        } else {
            // Clear even a solo hidden by mute in older text. Never insert a default.
            let range = property_range(source, Some(line), key);
            if !range.is_empty() {
                source.replace_range(range, "false");
            }
        }
    }
}

pub(crate) fn clear_switches(
    project: &Project,
    source: &str,
    tracks: &[&str],
) -> Result<Edit, String> {
    let mut targets: std::collections::HashSet<_> = tracks.iter().copied().collect();
    let mut text = Text::new(source, project);
    for track in &project.tracks {
        if targets.remove(track.id.as_str()) && (track.mute || track.solo) {
            let range = track.line..text.end(track.line) + 1;
            let mut block = text.lines[range.clone()].concat();
            write_switches(&mut block, 1, (false, false));
            text.patches.push((range, block));
        }
    }
    if !targets.is_empty() {
        return Err("Unknown track.".into());
    }
    Ok(text.finish(None))
}

fn base(
    source: &mut String,
    track: &Track,
    parameter: Parameter,
    value: ParameterValue,
) -> Result<(), String> {
    if !parameter.definition().accepts(&value) {
        return Err(format!("Invalid type or range for {}.", parameter.key()));
    }
    let text = match value {
        ParameterValue::Number(_) | ParameterValue::Integer(_) => {
            let n = value.number().unwrap() as f32;
            if parameter.value(track).as_f64() == Some(f64::from(n)) {
                return Ok(());
            }
            n.to_string()
        }
        ParameterValue::Switch(b) if parameter == Parameter::Mute => {
            return switches(source, track, Some(b), None);
        }
        ParameterValue::Switch(b) if parameter == Parameter::Solo => {
            return switches(source, track, None, Some(b));
        }
        _ => return Err(format!("Invalid type or range for {}.", parameter.key())),
    };
    property(source, Some(track.line), parameter.key(), &text);
    Ok(())
}

pub fn mix(
    project: &Project,
    source: &str,
    track: &str,
    mute: Option<bool>,
    solo: Option<bool>,
    gain: Option<f32>,
    pan: Option<f32>,
) -> Result<Edit, String> {
    let track = find_track(project, track)?;
    if mute.is_none() && solo.is_none() && gain.is_none() && pan.is_none() {
        return Err("Specify at least one mix parameter.".into());
    }
    let mut source = source.to_owned();
    switches(&mut source, track, mute, solo)?;
    for (parameter, value) in [
        (
            Parameter::Gain,
            gain.map(|n| ParameterValue::Number(n.into())),
        ),
        (
            Parameter::Pan,
            pan.map(|n| ParameterValue::Number(n.into())),
        ),
    ] {
        if let Some(value) = value {
            base(&mut source, track, parameter, value)?;
        }
    }
    Ok(Edit {
        source,
        select: None,
    })
}

pub fn set(
    project: &Project,
    source: &str,
    revision: u64,
    address: String,
    value: ParameterValue,
    record_at: Option<f64>,
) -> Result<Edit, String> {
    if address.starts_with("clip:") {
        return super::regions::parameters::set(
            project, source, revision, address, value, record_at,
        );
    }
    if let Some((track, send)) = crate::model::routing::SendRoute::resolve(project, &address) {
        let (Some(value), None) = (value.number(), record_at) else {
            return Err("Send gain accepts a numeric base value without record_at.".into());
        };
        return super::routing(
            project,
            source,
            crate::api::RoutingEdit {
                revision,
                track: track.id.clone(),
                action: PointAction::Update,
                kind: crate::api::RouteKind::Send,
                id: Some(send.id.clone()),
                gain_db: Some(value),
                target: None,
                tap: None,
                position: None,
                latency_frames: None,
            },
        );
    }
    let (track, parameter) = resolve(project, &address)?;
    if let Some(beat) = record_at {
        let Some(value) = value.number() else {
            return Err("Record a numeric gain or pan value.".into());
        };
        if !(0.0..=project.beats()).contains(&beat) {
            return Err("Recording beat out of range.".into());
        }
        let existing = parameter
            .points(track)
            .iter()
            .find(|p| BeatRange::same_beat(p.beat, beat));
        return automation(
            project,
            source,
            AutomationEdit {
                revision,
                address,
                action: if existing.is_some() {
                    PointAction::Update
                } else {
                    PointAction::Add
                },
                point_id: existing.map(|p| p.id.clone()),
                beat: existing.is_none().then_some(beat),
                value: Some(value),
                curve: None,
            },
        );
    }
    let mut source = source.to_owned();
    base(&mut source, track, parameter, value)?;
    Ok(Edit {
        source,
        select: None,
    })
}

pub fn automation(project: &Project, source: &str, edit: AutomationEdit) -> Result<Edit, String> {
    if edit.address.starts_with("clip:") {
        return super::regions::parameters::automation(project, source, edit);
    }
    use PointAction::*;
    let (track, parameter) = resolve(project, &edit.address)?;
    let range = parameter
        .range()
        .ok_or("Only gain and pan support automation.")?;
    let points = parameter.points(track);
    let mut text = Text::new(source, project);
    let (point, line) = if edit.action == Add {
        let id = edit.point_id.unwrap_or_else(|| {
            new_id(
                &format!("p{}_", edit.revision),
                points.iter().map(|p| p.id.as_str()),
            )
        });
        if !identifier(&id) || points.iter().any(|p| p.id == id) {
            return Err("Use a new point identifier for this parameter.".into());
        }
        (
            Point {
                parameter,
                id,
                beat: edit.beat.ok_or("Specify a point beat.")?,
                value: edit.value.ok_or("Specify a point value.")?,
                curve: edit.curve.unwrap_or(Curve::Linear),
            },
            None,
        )
    } else {
        let id = edit.point_id.ok_or("Specify point_id.")?;
        let original = points
            .iter()
            .find(|p| p.id == id)
            .ok_or("Unknown point ID.")?;
        let line = (track.line + 1..text.end(track.line))
            .find(|&i| {
                let mut words = code(text.lines[i]).split_whitespace();
                words.next() == Some("point")
                    && words.next() == Some(parameter.key())
                    && words.next() == Some(id.as_str())
            })
            .ok_or("Point missing from source.")?;
        let changed = edit.beat.is_some() || edit.value.is_some() || edit.curve.is_some();
        if edit.action == Delete {
            if changed {
                return Err("Delete only accepts the point ID and address.".into());
            }
            text.replace(line, "");
            return Ok(text.finish(None));
        }
        if !changed {
            return Err("Specify a beat, value or curve to update.".into());
        }
        let mut point = original.clone();
        point.beat = edit.beat.unwrap_or(point.beat);
        point.value = edit.value.unwrap_or(point.value);
        point.curve = edit.curve.unwrap_or(point.curve);
        if point == *original {
            return Ok(text.finish(None));
        }
        (point, Some(line))
    };
    if !(0.0..=project.beats()).contains(&point.beat) || !range.contains(&point.value) {
        return Err("Automation beat or value out of range.".into());
    }
    if points
        .iter()
        .any(|p| p.id != point.id && BeatRange::same_beat(p.beat, point.beat))
    {
        return Err("A point already exists at this beat.".into());
    }
    let curve = match point.curve {
        Curve::Linear => "linear",
        Curve::Hold => "hold",
    };
    let body = format!(
        "point {} {} {} {} {curve}",
        parameter.key(),
        point.id,
        point.beat,
        point.value
    );
    if let Some(line) = line {
        text.replace(line, &body);
    } else {
        text.insert(text.end(track.line), format!("  {body}{}", text.newline));
    }
    Ok(text.finish(None))
}

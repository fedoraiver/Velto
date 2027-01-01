//! VCA operations patch only the control block. Track routing, track faders,
//! edit groups and shared curve sources are independent.
use super::{Edit, Text, code, new_id, quoted};
use crate::{
    api::{AutomationEdit, PointAction, VcaAction, VcaRequest},
    format::identifier,
    model::{
        BeatRange, Project,
        parameters::{Curve, Parameter, ParameterValue, Point},
        vca::{self, MAX_DB, MAX_VCAS, MIN_DB, Vca, VcaEdit},
    },
};
use std::collections::HashSet;

pub(crate) fn validate<'a>(
    project: &Project,
    groups: impl IntoIterator<Item = &'a Vca>,
) -> Result<(), (usize, String)> {
    let mut groups = groups.into_iter().peekable();
    if groups.peek().is_none() {
        return Ok(());
    }
    let mut available: HashSet<_> = project.tracks.iter().map(|t| t.id.as_str()).collect();
    let mut ids = HashSet::new();
    for v in groups {
        let invalid = |message: &str| (v.line, message.to_owned());
        if !identifier(&v.id) || !ids.insert(&v.id) {
            return Err(invalid("Use a unique, valid VCA ID."));
        }
        if ids.len() > MAX_VCAS {
            return Err(invalid("A project can have at most 1,024 VCAs."));
        }
        if v.name.trim().is_empty() || v.name.contains(['\r', '\n']) {
            return Err(invalid("Use a nonempty, single-line VCA name."));
        }
        if !(MIN_DB..=MAX_DB).contains(&v.gain_db) {
            return Err(invalid("VCA gain must be between -90 and +12 dB."));
        }
        for track in &v.tracks {
            if !available.remove(track.as_str()) {
                return Err((
                    v.line,
                    format!("Unknown or repeated VCA member '{track}'. Use one VCA per track."),
                ));
            }
        }
        if v.automation
            .last()
            .is_some_and(|p| p.beat > project.beats())
        {
            return Err(invalid("VCA point exceeds the project length."));
        }
        if v.automation
            .windows(2)
            .any(|p| BeatRange::same_beat(p[0].beat, p[1].beat))
        {
            return Err(invalid("Use distinct beats for VCA gain points."));
        }
    }
    Ok(())
}

fn header(v: &Vca) -> Result<String, String> {
    let state = if v.paused { "paused" } else { "active" };
    let mute = if v.mute { "muted" } else { "live" };
    let name = quoted(&v.name);
    let body = format!("vca {} {name} {} {state} {mute}", v.id, v.gain_db);
    if body.len() > crate::model::source::MAX_LINE {
        return Err("VCA header exceeds 16 KiB.".into());
    }
    Ok(body)
}

fn remove_bindings(text: &mut Text, group: &Vca, remove: impl Fn(&str) -> bool) {
    for line in group.line + 1..text.end(group.line) {
        let mut words = code(text.lines[line]).split_whitespace();
        if words.next() == Some("member") && words.next().is_some_and(&remove) {
            text.replace(line, "");
        }
    }
}

pub(super) fn remove_member(text: &mut Text, project: &Project, id: &str) {
    if let Some(group) = project.vcas.iter().find(|v| v.contains(id)) {
        remove_bindings(text, group, |member| member == id);
    }
}

pub(crate) fn apply(project: &Project, source: &str, request: VcaRequest) -> Result<Edit, String> {
    let VcaRequest {
        action,
        id,
        name,
        tracks,
        gain_db,
        mute,
        paused,
        ..
    } = request;
    let change = match action {
        VcaAction::Create => VcaEdit::Create {
            id,
            name: name.ok_or("Specify a VCA name.")?,
            tracks: tracks.unwrap_or_default(),
            gain_db: gain_db.unwrap_or_default(),
            mute: mute.unwrap_or_default(),
            paused: paused.unwrap_or_default(),
        },
        VcaAction::Update => VcaEdit::Update {
            id,
            name,
            tracks,
            gain_db,
            mute,
            paused,
        },
        VcaAction::Delete => {
            if name.is_some()
                || tracks.is_some()
                || gain_db.is_some()
                || mute.is_some()
                || paused.is_some()
            {
                return Err("Delete only accepts the VCA ID.".into());
            }
            VcaEdit::Delete { id }
        }
    };
    edit(project, source, change)
}

pub(crate) fn edit(project: &Project, source: &str, change: VcaEdit) -> Result<Edit, String> {
    let mut text = Text::new(source, project);
    let find = |id: &str| {
        project
            .vcas
            .iter()
            .find(|v| v.id == id)
            .ok_or("Unknown VCA.")
    };
    let next = match change {
        VcaEdit::Delete { id } => {
            let v = find(&id)?;
            for line in v.line..=text.end(v.line) {
                // A network declaration is project metadata, even between members.
                if matches!(
                    code(text.lines[line]).split_whitespace().next(),
                    Some("vca" | "member" | "point" | "end")
                ) {
                    text.replace(line, "");
                }
            }
            return Ok(text.finish(None));
        }
        VcaEdit::Create {
            id,
            name,
            tracks,
            gain_db,
            mute,
            paused,
        } => Vca {
            id,
            name,
            tracks,
            gain_db,
            mute,
            paused,
            automation: Vec::new(),
            line: 0,
        },
        VcaEdit::Update {
            id,
            name,
            tracks,
            gain_db,
            mute,
            paused,
        } => {
            if name.is_none()
                && tracks.is_none()
                && gain_db.is_none()
                && mute.is_none()
                && paused.is_none()
            {
                return Err("Specify at least one VCA property.".into());
            }
            let mut v = find(&id)?.clone();
            if let Some(name) = name {
                v.name = name;
            }
            if let Some(tracks) = tracks {
                v.tracks = tracks;
            }
            v.gain_db = gain_db.unwrap_or(v.gain_db);
            v.mute = mute.unwrap_or(v.mute);
            v.paused = paused.unwrap_or(v.paused);
            v
        }
    };
    let others = project.vcas.iter().filter(|v| v.line != next.line);
    validate(project, others.chain([&next])).map_err(|(_, error)| error)?;
    let nl = text.newline;
    if next.line == 0 {
        let mut body = format!("{}{nl}", header(&next)?);
        for track in &next.tracks {
            body.push_str(&format!("  member {track}{nl}"));
        }
        body.push_str(&format!("end{nl}"));
        text.insert(project.tracks[0].line, body);
    } else {
        let old = find(&next.id)?;
        if next.name != old.name
            || next.gain_db != old.gain_db
            || next.mute != old.mute
            || next.paused != old.paused
        {
            text.replace(old.line, &header(&next)?);
        }
        if next.tracks != old.tracks {
            // Membership is a set. Retain unchanged rows and their comments in place.
            let wanted: HashSet<_> = next.tracks.iter().map(String::as_str).collect();
            let had: HashSet<_> = old.tracks.iter().collect();
            remove_bindings(&mut text, old, |id| !wanted.contains(id));
            let end = text.end(old.line);
            for track in &next.tracks {
                if !had.contains(track) {
                    text.insert(end, format!("  member {track}{nl}"));
                }
            }
        }
    }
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
    let Some(beat) = record_at else {
        return edit(
            project,
            source,
            vca::set_parameter(project, &address, &value)?,
        );
    };
    let Some((v, "gain")) = vca::resolve(project, &address) else {
        return Err("Only VCA gain supports automation.".into());
    };
    if !(0.0..=project.beats()).contains(&beat) {
        return Err("VCA recording beat out of range.".into());
    }
    let existing = v
        .automation
        .iter()
        .find(|p| BeatRange::same_beat(p.beat, beat));
    automation(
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
            value: Some(value.number().ok_or("Record a numeric VCA gain.")?),
            curve: None,
        },
    )
}

pub(crate) fn automation(
    project: &Project,
    source: &str,
    edit: AutomationEdit,
) -> Result<Edit, String> {
    use PointAction::*;
    let Some((v, "gain")) = vca::resolve(project, &edit.address) else {
        return Err("Only VCA gain supports automation.".into());
    };
    let mut text = Text::new(source, project);
    let points = &v.automation;
    let end = text.end(v.line);
    let (point, line) = if edit.action == Add {
        let id = edit.point_id.unwrap_or_else(|| {
            new_id(
                &format!("p{}_", edit.revision),
                points.iter().map(|p| p.id.as_str()),
            )
        });
        if !identifier(&id) || points.iter().any(|p| p.id == id) {
            return Err("Use a new VCA point identifier.".into());
        }
        (
            Point {
                parameter: Parameter::Gain,
                id,
                beat: edit.beat.ok_or("Specify a VCA point beat.")?,
                value: edit.value.ok_or("Specify a VCA point gain.")?,
                curve: edit.curve.unwrap_or(Curve::Linear),
            },
            None,
        )
    } else {
        let id = edit.point_id.ok_or("Specify a VCA point ID.")?;
        let old = points
            .iter()
            .find(|p| p.id == id)
            .ok_or("Unknown VCA point.")?;
        let line = (v.line + 1..end)
            .find(|&line| {
                let mut words = code(text.lines[line]).split_whitespace();
                words.next() == Some("point")
                    && words.next() == Some("gain")
                    && words.next() == Some(id.as_str())
            })
            .ok_or("VCA point missing from source.")?;
        let changed = edit.beat.is_some() || edit.value.is_some() || edit.curve.is_some();
        if edit.action == Delete {
            if changed {
                return Err("Delete only accepts the VCA point ID and address.".into());
            }
            text.replace(line, "");
            return Ok(text.finish(None));
        }
        if !changed {
            return Err("Specify a beat, gain or curve to update.".into());
        }
        let mut point = old.clone();
        point.beat = edit.beat.unwrap_or(point.beat);
        point.value = edit.value.unwrap_or(point.value);
        point.curve = edit.curve.unwrap_or(point.curve);
        if &point == old {
            return Ok(text.finish(None));
        }
        (point, Some(line))
    };
    if !(0.0..=project.beats()).contains(&point.beat) || !(MIN_DB..=MAX_DB).contains(&point.value) {
        return Err("VCA point beat or gain out of range.".into());
    }
    if points
        .iter()
        .any(|p| p.id != point.id && BeatRange::same_beat(p.beat, point.beat))
    {
        return Err("A VCA gain point already exists at this beat.".into());
    }
    let curve = match point.curve {
        Curve::Linear => "linear",
        Curve::Hold => "hold",
    };
    let body = format!(
        "point gain {} {} {} {curve}",
        point.id, point.beat, point.value
    );
    if let Some(line) = line {
        text.replace(line, &body);
    } else {
        text.insert(end, format!("  {body}{}", text.newline));
    }
    Ok(text.finish(None))
}

#[cfg(test)]
mod tests;

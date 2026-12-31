//! VCA blocks can precede the tracks and time map they reference.
use super::{Curve, Parameter, Parsed, Point, Project, Reader};
use crate::model::{
    curves::MAX_POINTS,
    vca::{MAX_DB, MAX_VCAS, MIN_DB, Vca},
};
use std::collections::HashSet;

pub(super) fn read(r: &mut Reader, project: &mut Project, point_count: &mut usize) -> Parsed<()> {
    if project.vcas.len() >= MAX_VCAS {
        return Err(format!("A project can have at most {MAX_VCAS} VCAs."));
    }
    let mut vca = Vca {
        line: r.at,
        id: r.id()?,
        name: r.text()?,
        gain_db: r.number("VCA gain (dB)", MIN_DB, MAX_DB)?,
        paused: match r.word("VCA state")? {
            "active" => false,
            "paused" => true,
            _ => return Err("Use active or paused for the VCA state.".into()),
        },
        mute: match r.word("VCA mute state")? {
            "live" => false,
            "muted" => true,
            _ => return Err("Use live or muted for the VCA mute state.".into()),
        },
        tracks: Vec::new(),
        automation: Vec::new(),
    };
    let mut ids = HashSet::new();
    loop {
        match r.next()? {
            Some("member") => {
                if vca.tracks.len() >= 1024 {
                    return Err("A VCA can have at most 1,024 member tracks.".into());
                }
                vca.tracks.push(r.id()?);
            }
            Some("point") => {
                *point_count += 1;
                if *point_count > MAX_POINTS {
                    return Err("Project exceeds the limit of 20,000 automation points.".into());
                }
                if r.word("VCA parameter")? != "gain" {
                    return Err("Only VCA gain supports automation.".into());
                }
                let id = r.id()?;
                if !ids.insert(id.clone()) {
                    return Err(format!("Duplicate VCA point ID '{id}'."));
                }
                vca.automation.push(Point {
                    parameter: Parameter::Gain,
                    id,
                    beat: r.number("VCA point beat", 0., f64::MAX)?,
                    value: r.number("VCA point gain (dB)", MIN_DB, MAX_DB)?,
                    curve: match r.word("VCA point curve")? {
                        "linear" => Curve::Linear,
                        "hold" => Curve::Hold,
                        _ => return Err("Choose linear or hold for the outgoing curve.".into()),
                    },
                });
            }
            Some("end") => break,
            _ => return Err("Expected member, point gain or end inside a VCA.".into()),
        }
    }
    vca.automation.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    project.vcas.push(vca);
    Ok(())
}

pub(super) fn validate(r: &mut Reader, project: &Project) -> Parsed<()> {
    if let Err((line, message)) = crate::edit::vca::validate(project, &project.vcas) {
        r.at = line;
        return Err(message);
    }
    Ok(())
}

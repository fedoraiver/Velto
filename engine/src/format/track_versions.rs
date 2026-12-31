//! Resolve ownership after normal placement parsing and before freeze validation.
use super::{Parsed, Reader, Track};
use crate::model::track_versions::{MAX_VERSIONS, TrackVersion};
use std::collections::HashMap;

pub(super) fn read(r: &mut Reader, track: &mut Track) -> Parsed<()> {
    if track.versions.len() >= MAX_VERSIONS {
        return Err(format!("A track can have at most {MAX_VERSIONS} versions."));
    }
    let id = r.id()?;
    if track.versions.iter().any(|v| v.id == id) {
        return Err(format!("Duplicate track version '{id}'."));
    }
    let active = match r.word("track version state")? {
        "active" => true,
        "inactive" => false,
        _ => return Err("Use active or inactive for a track version.".into()),
    };
    if active && track.active_version().is_some() {
        return Err("Choose only one active track version.".into());
    }
    let name = r.text()?;
    let selected = if r.more() {
        if active || r.word("version option")? != "selected" {
            return Err("Only inactive versions accept a selected clip ID.".into());
        }
        Some(r.id()?)
    } else {
        None
    };
    track.versions.push(TrackVersion {
        id,
        name,
        active,
        selected,
        clips: Vec::new(),
        line: r.at,
    });
    Ok(())
}

pub(super) fn partition(
    r: &mut Reader,
    track: &mut Track,
    mut owners: HashMap<usize, String>,
) -> Parsed<()> {
    if !track.versions.is_empty() && track.active_version().is_none() {
        r.at = track.line;
        return Err("Choose one active track version.".into());
    }
    if !owners.is_empty() {
        let mut versions: HashMap<_, _> = track
            .versions
            .iter_mut()
            .filter(|v| !v.active)
            .map(|v| (v.id.clone(), v))
            .collect();
        // Keep order within each alternative, including interleaved source rows.
        let placements = std::mem::take(&mut track.clips);
        for clip in placements {
            if let Some(id) = owners.remove(&clip.line) {
                r.at = clip.line;
                let version = versions
                    .get_mut(&id)
                    .ok_or_else(|| format!("Expected an inactive track version, got '{id}'."))?;
                version.clips.push(clip);
            } else {
                track.clips.push(clip);
            }
        }
        if let Some(line) = owners.keys().min() {
            r.at = *line;
            return Err("A frozen placement cannot belong to an inactive version.".into());
        }
    }
    for version in &track.versions {
        if let Some(id) = &version.selected
            && !version.clips.iter().any(|clip| clip.id == *id)
        {
            r.at = version.line;
            return Err(format!("Selected clip '{id}' must belong to this version."));
        }
    }
    Ok(())
}

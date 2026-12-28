use super::{Project, Region, Source};
use crate::{
    api::{PointAction, WarpEdit},
    model::{BeatRange, media::WarpPoint},
};

fn interior(region: &Region, point: &WarpPoint) -> bool {
    let inside = |x, limit| {
        x > 0. && x < limit && !BeatRange::same_beat(x, 0.) && !BeatRange::same_beat(x, limit)
    };
    inside(point.seconds, region.output_seconds())
        && inside(point.source_seconds, region.duration_seconds)
}

pub(super) fn replace(region: &mut Region, points: Vec<WarpPoint>) -> Result<(), String> {
    // A get/set round trip after trim may include retained points on or beyond an edge.
    let retained: std::collections::HashMap<_, _> = region
        .edits
        .warp
        .iter()
        .filter(|p| !interior(region, p))
        .map(|p| (p.id.as_str(), p))
        .collect();
    if points
        .iter()
        .any(|p| !interior(region, p) && retained.get(p.id.as_str()) != Some(&p))
    {
        return Err("New warp points must be strictly inside the placement on both axes.".into());
    }
    region.edits.warp = points;
    Ok(())
}

pub(super) fn edit(
    project: &Project,
    start: f64,
    source: &Source,
    region: &mut Region,
    change: &WarpEdit,
) -> Result<(), String> {
    use PointAction::*;
    let pos = region.edits.warp.iter().position(|p| p.id == change.id);
    let seconds = match (change.seconds, change.beat) {
        (None, Some(beat)) if (0. ..=project.beats()).contains(&beat) => {
            Some(project.seconds_at(beat) - project.seconds_at(start))
        }
        (time, None) => time,
        _ => return Err("Use local seconds or a valid project beat for a warp point.".into()),
    };
    let distance = match (change.source_seconds, change.source_frame) {
        (None, Some(frame)) => {
            Some(region.distance_from_source(region.seconds_at_frame(source, frame)?))
        }
        (time, None) => time,
        _ => return Err("Use either source_seconds or source_frame for a warp point.".into()),
    };
    let changed = seconds.is_some() || distance.is_some();
    let point = match change.action {
        Add => {
            if pos.is_some() {
                return Err("Duplicate warp point ID.".into());
            }
            WarpPoint {
                id: change.id.clone(),
                seconds: seconds.ok_or("Add requires seconds or beat.")?,
                source_seconds: distance.ok_or("Add requires source_seconds or source_frame.")?,
            }
        }
        Update => {
            if !changed {
                return Err("Specify a warp coordinate to update.".into());
            }
            let mut p = region
                .edits
                .warp
                .remove(pos.ok_or("Unknown warp point ID.")?);
            p.seconds = seconds.unwrap_or(p.seconds);
            p.source_seconds = distance.unwrap_or(p.source_seconds);
            p
        }
        Delete => {
            if changed {
                return Err("Delete only accepts the warp point ID.".into());
            }
            region
                .edits
                .warp
                .remove(pos.ok_or("Unknown warp point ID.")?);
            return Ok(());
        }
    };
    if !interior(region, &point) {
        return Err("Warp points must be strictly inside the placement on both axes.".into());
    }
    let index = region
        .edits
        .warp
        .partition_point(|p| p.seconds < point.seconds);
    region.edits.warp.insert(index, point);
    Ok(())
}

use super::{Project, Value, api::CurveQuery, json};
use crate::model::curves::Target;
#[cfg(test)]
#[path = "curves/tests.rs"]
mod tests;

pub(super) fn sample(project: &Project, revision: u64, query: CurveQuery) -> Result<Value, String> {
    let CurveQuery {
        address,
        beat,
        note_id,
    } = query;
    let target = project.curve_target(&address)?;
    let track = project
        .tracks
        .iter()
        .find(|t| t.id == target.track())
        .unwrap();
    let (beat, value) = match (target, beat, note_id.as_deref()) {
        (Target::Velocity { .. }, None, Some(id)) => {
            let (clip, note) = track
                .clips
                .iter()
                .find_map(|clip| {
                    clip.notes
                        .iter()
                        .find(|n| n.id == id)
                        .map(|note| (clip, note))
                })
                .ok_or("Unknown note occurrence on the specified track.")?;
            (
                clip.start + note.start,
                json!(project.note_velocity(track, clip, note)),
            )
        }
        (Target::Velocity { .. }, ..) => return Err("Supply only note_id for velocity.".into()),
        (_, Some(b), Some(id)) if (0.0..=project.beats()).contains(&b) => {
            if !track
                .clips
                .iter()
                .any(|c| c.notes.iter().any(|n| n.id == id))
            {
                return Err("Unknown note occurrence on the specified track.".into());
            }
            if matches!(target, Target::Parameter { .. }) {
                return Err("Omit note_id for track parameters.".into());
            }
            (b, json!(project.curves.at_for_note(&address, b, Some(id))))
        }
        (_, Some(b), None) if (0.0..=project.beats()).contains(&b) => {
            let value = match target {
                Target::Parameter { parameter, .. } => parameter.at_project(project, track, b),
                Target::Clip { parameter, .. } => {
                    let (_, clip, _) =
                        crate::model::media::ClipParameter::resolve(project, &address)
                            .ok_or("Unknown media clip.")?;
                    parameter
                        .at_project(project, clip, b)
                        .ok_or("Unknown clip parameter.")?
                }
                _ => json!(project.curves.at(&address, b)),
            };
            (b, value)
        }
        _ => return Err("Supply a beat inside the project and omit note_id.".into()),
    };
    let active = project
        .curves
        .active_for_note(&address, beat, note_id.as_deref());
    Ok(
        json!({"revision":revision,"address":address,"beat":beat,"seconds":project.seconds_at(beat),
        "note_id":note_id,"domain":target.domain(),"value":value,
        "instance":active.map(|(i,_)| &i.id),"source":active.map(|(_,s)| &s.id),
        "local_beat":active.map(|(i,s)| i.local_beat(s,beat))}),
    )
}

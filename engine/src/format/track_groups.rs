//! Top-level group declarations can precede all of their member tracks.
use super::{Parsed, Project, Reader};
use crate::model::track_groups::{Link, TrackGroup};

pub(super) fn read(r: &mut Reader, project: &mut Project) -> Parsed<()> {
    // At most 1,024 tracks belong to disjoint groups of two or more.
    if project.track_groups.len() >= 512 {
        return Err("A project can have at most 512 track groups.".into());
    }
    let id = r.id()?;
    let paused = match r.word("track group state")? {
        "active" => false,
        "paused" => true,
        _ => return Err("Use active or paused for the track group state.".into()),
    };
    let fields = r.word("track group links")?;
    let mut links = Vec::new();
    if fields != "none" {
        for key in fields.split(',') {
            let link = Link::ALL
                .into_iter()
                .find(|field| field.key() == key)
                .ok_or("Use gain, pan, color, mute, solo or none for track group links.")?;
            if links.contains(&link) {
                return Err(format!("Duplicate track group link '{key}'."));
            }
            links.push(link);
        }
    }
    let mut tracks = Vec::new();
    while r.more() {
        if tracks.len() >= 1024 {
            return Err("A track group can have at most 1,024 members.".into());
        }
        tracks.push(r.id()?);
    }
    project.track_groups.push(TrackGroup {
        line: r.at,
        id,
        tracks,
        paused,
        links,
    });
    Ok(())
}

pub(super) fn validate(r: &mut Reader, project: &Project) -> Parsed<()> {
    if let Err((line, message)) =
        crate::edit::track_groups::validate(project, &project.track_groups)
    {
        r.at = line;
        return Err(message);
    }
    Ok(())
}

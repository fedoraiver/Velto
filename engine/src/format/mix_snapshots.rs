//! Read a bounded group of mix rows without resolving it against today's track list.
use super::{HashSet, Parsed, Project, Reader};
use crate::model::mix_snapshots::{MAX_SNAPSHOTS, MAX_TRACKS, Snapshot, Strip};

pub(super) fn read(r: &mut Reader, snapshots: &mut Vec<Snapshot>) -> Parsed<()> {
    if snapshots.len() >= MAX_SNAPSHOTS {
        return Err("Use at most 128 mix snapshots per project.".into());
    }
    let id = r.id()?;
    if snapshots.iter().any(|snapshot| snapshot.id == id) {
        return Err(format!("Duplicate mix snapshot ID '{id}'."));
    }
    let count = r.number("Mix snapshot track count", 1, MAX_TRACKS)?;
    let name = r.text()?;
    let mut tracks = Vec::with_capacity(count);
    for _ in 0..count {
        if r.next()? != Some("mix_track") || r.id()? != id {
            return Err(format!("Expected a mix_track row for snapshot '{id}'."));
        }
        tracks.push(Strip {
            track: r.id()?,
            mix_uid: r.id()?,
            gain_db: r.number("Gain (dB)", -90., 12.)?,
            pan: r.number("Pan", -1., 1.)?,
            mute: r
                .word("mute")?
                .parse()
                .map_err(|_| "'mute' must be true or false.")?,
            solo: r
                .word("solo")?
                .parse()
                .map_err(|_| "'solo' must be true or false.")?,
        });
    }
    let snapshot = Snapshot { id, name, tracks };
    snapshot.validate()?;
    snapshots.push(snapshot);
    Ok(())
}

pub(super) fn validate(project: &Project) -> Parsed<()> {
    // A missing or replaced strip blocks recall, but must not block track deletion.
    let mut seen = HashSet::new();
    for track in &project.tracks {
        if let Some(uid) = &track.mix_uid
            && !seen.insert(uid)
        {
            return Err(format!("Duplicate track mix UID '{uid}'."));
        }
    }
    Ok(())
}

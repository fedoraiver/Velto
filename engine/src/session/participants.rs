//! Managed clients get a fresh identity per socket. Only the verified desktop
//! may change a grant, and only the managed dispatcher calls this gate.
use super::{Command, Document, Outcome, Project, Session, Value, invalid, json};
use crate::{
    api::{TrackAction, TrackEdit},
    model::{Track, parameters::Parameter},
};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
#[path = "participants/tests.rs"]
mod tests;

#[derive(Default)]
pub(super) struct Participants {
    connections: BTreeMap<u64, Participant>,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Read,
    Propose,
    Write,
}

struct Participant {
    actor_id: String,
    actor: String,
    session_id: String,
    following: bool,
    role: Role,
    tracks: BTreeSet<String>,
    project_id: Option<String>,
}

fn denied() -> (&'static str, String) {
    ("denied", "Participant permission denied.".into())
}

impl Participants {
    pub(super) fn len(&self) -> usize {
        self.connections.len()
    }

    pub(super) fn reconcile(&mut self, project: &Project) {
        if self.connections.is_empty() {
            return;
        }
        let tracks: BTreeSet<_> = project.tracks.iter().map(|t| t.id.as_str()).collect();
        for participant in self.connections.values_mut() {
            let scoped = !participant.tracks.is_empty();
            participant.tracks.retain(|id| tracks.contains(id.as_str()));
            // Only an explicitly empty proposal scope may cover the whole project.
            if participant.project_id.as_ref() != Some(&project.id)
                || (scoped && participant.tracks.is_empty())
            {
                participant.role = Role::Read;
                participant.tracks.clear();
                participant.project_id = None;
            }
        }
    }

    fn bind(&mut self, connection: u64, session_id: &str, actor: &str) -> Outcome<&Participant> {
        let actor = actor.trim();
        if actor.is_empty() || actor.chars().any(char::is_control) {
            return Err(invalid("Specify a nonempty participant display name."));
        }
        let std::collections::btree_map::Entry::Vacant(entry) = self.connections.entry(connection)
        else {
            return Err(("denied", "This connection is already bound.".into()));
        };
        Ok(entry.insert(Participant {
            actor_id: format!("actor_{:032x}", rand::random::<u128>()),
            actor: actor.to_owned(),
            session_id: session_id.to_owned(),
            following: false,
            role: Role::Read,
            tracks: BTreeSet::new(),
            project_id: None,
        }))
    }

    fn check(&self, connection: u64, doc: &Document, command: &Command) -> Outcome<()> {
        use Command::*;
        if matches!(command, Describe {} | Status {}) {
            return Ok(());
        }
        let participant = self.connections.get(&connection).ok_or_else(denied)?;
        match command {
            Get {}
            | Source {}
            | Sync { view: None, .. }
            | GetContext { .. }
            | Select { .. }
            | ConvertTime(_)
            | ListCapabilities {}
            | ListChanges {}
            | ListProposals {} => Ok(()),
            Query { entity, filter, .. } if readable_query(entity, filter.as_ref()) => Ok(()),
            GetParameter { address, .. }
                if doc
                    .project
                    .as_ref()
                    .is_some_and(|p| Parameter::resolve(p, address).is_some()) =>
            {
                Ok(())
            }
            PreviewTransaction { edits, .. } | ProposeTransaction { edits, .. } => {
                participant.check_edits(doc, edits)
            }
            _ if participant.role != Role::Write => Err(denied()),
            UndoChange { actor, .. }
                if actor.as_deref().is_none_or(|id| id == participant.actor_id) =>
            {
                Ok(())
            }
            Transaction { edits, .. } | MergeTransaction { edits, .. } => {
                participant.check_edits(doc, edits)
            }
            _ => participant.check_edit(participant.project(doc)?, command),
        }
    }
}

fn readable_query(entity: &str, filter: Option<&Value>) -> bool {
    match entity {
        "tracks" | "clips" | "patterns" | "notes" | "nodes" | "automation" | "media"
        | "curve_sources" | "curve_instances" | "curve_points" | "curve_presets" => true,
        // Unfiltered parameter queries can reach a live plug-in adapter.
        "parameters" => filter.is_some_and(|f| f.get("track").is_some_and(Value::is_string)),
        _ => false,
    }
}

impl Participant {
    fn view(&self, doc: &Document) -> Value {
        json!({
            "actor_id": self.actor_id, "actor": self.actor, "session_id": self.session_id,
            "project": doc.file, "role": self.role, "tracks": self.tracks,
            "following": self.following
        })
    }

    fn grant(&mut self, doc: &Document, role: &str, tracks: &[String]) -> Outcome<()> {
        let role = match role {
            "read" => Role::Read,
            "propose" => Role::Propose,
            "write" if !tracks.is_empty() => Role::Write,
            "write" => return Err(invalid("Write access requires at least one track ID.")),
            _ => return Err(invalid("Choose read, propose or write.")),
        };
        let mut scope = BTreeSet::new();
        let project_id = if role == Role::Read && tracks.is_empty() {
            // Revocation must work even after an invalid external save.
            None
        } else {
            let project = doc
                .project
                .as_ref()
                .filter(|_| doc.error.is_none())
                .ok_or_else(|| invalid("Fix the project before granting access."))?;
            for id in tracks {
                if !project.tracks.iter().any(|t| t.id == *id) || !scope.insert(id.clone()) {
                    return Err(invalid("Specify unique, existing track IDs."));
                }
            }
            Some(project.id.clone())
        };
        self.project_id = project_id;
        self.role = role;
        self.tracks = scope;
        Ok(())
    }

    fn project<'a>(&self, doc: &'a Document) -> Outcome<&'a Project> {
        doc.project
            .as_ref()
            .filter(|p| {
                self.role != Role::Read
                    && doc.error.is_none()
                    && self.project_id.as_ref() == Some(&p.id)
            })
            .ok_or_else(denied)
    }

    fn covers(&self, track: &str) -> bool {
        (self.role == Role::Propose && self.tracks.is_empty()) || self.tracks.contains(track)
    }

    fn track<'a>(&self, project: &'a Project, id: &str) -> Outcome<&'a Track> {
        if !self.covers(id) {
            return Err(denied());
        }
        project
            .tracks
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(denied)
    }

    fn check_edits(&self, doc: &Document, edits: &[Value]) -> Outcome<()> {
        let project = self.project(doc)?;
        if !(1..=8192).contains(&edits.len()) {
            return Err(invalid("Use 1 to 8192 edits per transaction."));
        }
        for edit in edits {
            // Decode like transaction::decode, then admit only leaf operations.
            // A nested wrapper cannot inherit the outer request's permissions.
            let mut edit = edit.clone();
            let fields = edit.as_object_mut().ok_or_else(denied)?;
            if fields
                .insert("revision".into(), doc.revision.into())
                .is_some()
            {
                return Err(denied());
            }
            let command = serde_json::from_value(edit).map_err(|_| denied())?;
            self.check_edit(project, &command)?;
        }
        Ok(())
    }

    fn check_inverse_scope<'a>(
        &self,
        doc: &Document,
        actor_id: &str,
        addresses: impl Iterator<Item = &'a String>,
    ) -> Outcome<()> {
        let project = self.project(doc)?;
        if self.role != Role::Write || self.actor_id != actor_id {
            return Err(denied());
        }
        for key in addresses {
            let Some((track, Parameter::Gain | Parameter::Pan)) = Parameter::resolve(project, key)
            else {
                return Err(denied());
            };
            self.track(project, &track.id)?;
        }
        Ok(())
    }

    // No admitted edit can move a clip, introduce a shared reference, change
    // routing or reorder tracks. Checking all targets on the base is therefore
    // conservative even when an earlier instance edit detaches a pattern.
    fn check_edit(&self, project: &Project, command: &Command) -> Outcome<()> {
        match command {
            Command::EditNote(e) => {
                let track = self.track(project, &e.track)?;
                let clip = track
                    .clips
                    .iter()
                    .find(|c| c.id == e.clip || c.uid == e.clip)
                    .filter(|c| c.media.is_none())
                    .ok_or_else(denied)?;
                match e.scope.as_deref() {
                    None | Some("instance") => {}
                    Some("pattern")
                        if !project.tracks.iter().any(|t| {
                            !self.covers(&t.id)
                                && t.all_clips().any(|c| c.pattern_line == clip.pattern_line)
                        }) => {}
                    _ => return Err(denied()),
                }
            }
            Command::EditTrack(TrackEdit {
                revision: _,
                track: Some(track),
                action: TrackAction::Update,
                name,
                color,
                sound,
                position: None,
                output: None,
            }) if name.is_some() || color.is_some() || sound.is_some() => {
                self.track(project, track)?;
            }
            Command::SetTrack {
                revision: _,
                track,
                mute,
                gain,
                pan,
                solo: None,
            } if mute.is_some() || gain.is_some() || pan.is_some() => {
                self.track(project, track)?;
            }
            Command::SetParameter {
                revision: _,
                address,
                value: _,
                record_at: None,
            } => {
                let Some((track, Parameter::Gain | Parameter::Pan | Parameter::Mute)) =
                    Parameter::resolve(project, address)
                else {
                    return Err(denied());
                };
                if !self.covers(&track.id) {
                    return Err(denied());
                }
            }
            _ => return Err(denied()),
        }
        Ok(())
    }
}

impl Session {
    pub(super) fn bind_session(
        &mut self,
        connection: u64,
        session_id: &str,
        actor: &str,
    ) -> Outcome<Value> {
        Ok(self
            .participants
            .bind(connection, session_id, actor)?
            .view(&self.doc))
    }

    pub(super) fn participants_view(&self, session_id: &str) -> Outcome<Value> {
        let rows: Vec<_> = self
            .participants
            .connections
            .values()
            .map(|p| p.view(&self.doc))
            .collect();
        Ok(json!({"session_id": session_id, "participants": rows}))
    }

    pub(super) fn set_participant(
        &mut self,
        actor_id: &str,
        role: &str,
        tracks: &[String],
    ) -> Outcome<Value> {
        let participant = self
            .participants
            .connections
            .values_mut()
            .find(|p| p.actor_id == actor_id)
            .ok_or_else(|| invalid("Unknown participant."))?;
        participant.grant(&self.doc, role, tracks)?;
        Ok(participant.view(&self.doc))
    }

    pub(super) fn check_participant(&self, connection: u64, command: &Command) -> Outcome<()> {
        self.participants.check(connection, &self.doc, command)
    }

    pub(super) fn check_inverse_scope<'a>(
        &self,
        addresses: impl Iterator<Item = &'a String>,
    ) -> Outcome<()> {
        let Some(connection) = self.contexts.connection() else {
            return Ok(());
        };
        self.participants
            .connections
            .get(&connection)
            .ok_or_else(denied)?
            .check_inverse_scope(&self.doc, &self.actor_id, addresses)
    }

    pub(super) fn check_proposal_scope(&self, actor_id: &str, edits: &[Value]) -> Outcome<()> {
        self.participants
            .connections
            .values()
            .find(|p| p.actor_id == actor_id)
            .ok_or_else(denied)?
            .check_edits(&self.doc, edits)
    }

    pub(super) fn set_participant_following(
        &mut self,
        connection: u64,
        follow: bool,
    ) -> Outcome<()> {
        self.participants
            .connections
            .get_mut(&connection)
            .ok_or_else(denied)?
            .following = follow;
        Ok(())
    }

    pub(super) fn drop_participant(&mut self, connection: u64) {
        self.participants.connections.remove(&connection);
    }

    pub(super) fn participant_actor(&self, connection: u64) -> Option<&str> {
        self.participants
            .connections
            .get(&connection)
            .map(|p| p.actor_id.as_str())
    }
}

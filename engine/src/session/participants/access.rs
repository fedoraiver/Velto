//! One allowlist for direct edits, previews, proposals, reviews and commits.
use super::*;
use crate::{
    api::{TrackAction, TrackEdit},
    model::{media::ClipParameter, parameters::Parameter, routing::SendRoute},
};

fn readable_query(entity: &str, filter: Option<&Value>) -> bool {
    match entity {
        "tracks" | "clips" | "patterns" | "notes" | "nodes" | "automation" | "media"
        | "curve_sources" | "curve_instances" | "curve_points" | "curve_presets" => true,
        // An unfiltered parameter query can reach a live plug-in adapter.
        "parameters" => filter.is_some_and(|f| f.get("track").is_some_and(Value::is_string)),
        _ => false,
    }
}

fn project_parameter(project: &Project, address: &str) -> bool {
    Parameter::resolve(project, address).is_some()
        || ClipParameter::resolve(project, address).is_some()
        || SendRoute::resolve(project, address).is_some()
}

impl Participant {
    pub(super) fn check(&self, doc: &Document, command: &Command) -> Outcome<()> {
        use Command::*;
        let grant = &self.grant;
        require(grant.role != "revoked")?;
        match command {
            Describe {}
            | Status {}
            | Get {}
            | Source {}
            | Sync { .. }
            | GetContext { .. }
            | Select { .. }
            | ConvertTime(_)
            | ListCapabilities {}
            | ListChanges {}
            | ListProposals {}
            | ListParticipants {}
            | FollowSelection { .. }
            | Validate { .. }
            | PreviewCurveTransform { .. }
            | SampleCurve(_) => Ok(()),
            Query { entity, filter, .. } if readable_query(entity, filter.as_ref()) => Ok(()),
            GetParameter { address, .. }
                if doc
                    .project
                    .as_ref()
                    .is_some_and(|p| project_parameter(p, address)) =>
            {
                Ok(())
            }
            SetParticipant {
                role,
                tracks,
                capabilities,
                ..
            } => {
                require(grant.global() && grant.has("manage"))?;
                grant.may_grant(&Grant::new(doc, role, tracks, capabilities.as_deref())?)
            }
            ResolveProposal { .. } => require(grant.has("review")),
            UndoChange { actor, .. } => require(
                grant.has("undo")
                    && grant.has("edit")
                    && (actor.as_deref().is_none_or(|id| id == self.actor_id)
                        || grant.has("manage")),
            ),
            // A global snapshot carries no actor filter. Keep contributors on
            // selective undo, where the author and the exact delta are known.
            Undo { .. } | Redo { .. } => require(
                grant.global() && grant.has("undo") && grant.has("edit") && grant.has("structure"),
            ),
            ProposeTransaction { edits, .. } => {
                require(grant.has("propose"))?;
                grant.check_edits(doc, edits)
            }
            PreviewTransaction { edits, .. } => {
                require(grant.has("propose") || grant.has("edit"))?;
                grant.check_edits(doc, edits)
            }
            Transaction { edits, .. } | MergeTransaction { edits, .. } => {
                require(grant.has("edit"))?;
                grant.check_edits(doc, edits)
            }
            Apply { .. } | Replace { .. } => {
                require(grant.has("edit") && grant.global() && grant.has("structure"))
            }
            _ => {
                require(grant.has("edit"))?;
                grant.check_edit(grant.project(doc)?, command)
            }
        }
    }
}

impl Grant {
    pub(super) fn check_edits(&self, doc: &Document, edits: &[Value]) -> Outcome<()> {
        let project = self.project(doc)?;
        if !(1..=8192).contains(&edits.len()) {
            return Err(invalid("Use 1 to 8192 edits per transaction."));
        }
        let mut placements_changed = false;
        let mut curves_changed = false;
        let mut track_deleted = false;
        for edit in edits {
            // Match transaction::decode. Wrappers and non-project operations
            // cannot acquire authority by appearing inside another request.
            let mut edit = edit.clone();
            let fields = edit.as_object_mut().ok_or_else(denied)?;
            if fields
                .insert("revision".into(), doc.revision.into())
                .is_some()
            {
                return Err(denied());
            }
            let command: Command = serde_json::from_value(edit).map_err(|_| denied())?;
            match &command {
                Command::EditTrack(e) => match e.action {
                    TrackAction::Delete => track_deleted = true,
                    // The allocator can reuse a deleted ID. A single final
                    // installation cannot distinguish that from the old track.
                    TrackAction::Add | TrackAction::Duplicate if track_deleted => {
                        return Err(invalid(
                            "Commit track deletions before allocating new track IDs.",
                        ));
                    }
                    _ => {}
                },
                Command::EditClip(_) => placements_changed = true,
                // A local clip name may identify a different shared source after a move.
                Command::EditNote(e)
                    if placements_changed && e.scope.as_deref() == Some("pattern") =>
                {
                    require(self.global())?;
                }
                Command::EditCurves { .. } => {
                    // A previous curve batch can retarget instances or add links.
                    require(!curves_changed || (self.global() && self.has("plugins")))?;
                    curves_changed = true;
                }
                _ => {}
            }
            self.check_edit(project, &command)?;
        }
        Ok(())
    }

    fn parameter(&self, project: &Project, address: &str) -> Outcome<()> {
        if let Some((track, parameter)) = Parameter::resolve(project, address) {
            return require(
                self.covers(&track.id) && (parameter != Parameter::Solo || self.global()),
            );
        }
        if let Some((track, _, _)) = ClipParameter::resolve(project, address) {
            // UIDs retain their original track prefix even after moving.
            return require(self.covers(&track.id));
        }
        if let Some((track, send)) = SendRoute::resolve(project, address) {
            return require(
                self.covers(&track.id)
                    && self.covers(send.target.split(':').next().unwrap_or_default()),
            );
        }
        // Only the actual transaction knows the IDs allocated by earlier adds.
        require(
            self.global()
                && (address.starts_with("track:")
                    || address.starts_with("clip:")
                    || address.starts_with("send:")),
        )
    }

    fn check_edit(&self, project: &Project, command: &Command) -> Outcome<()> {
        use Command::*;
        match command {
            EditNote(e) => {
                require(self.covers(&e.track))?;
                match e.scope.as_deref() {
                    None | Some("instance") => Ok(()),
                    Some("pattern") if self.global() => Ok(()),
                    Some("pattern") => {
                        let clip = project
                            .tracks
                            .iter()
                            .find(|t| t.id == e.track)
                            .and_then(|t| {
                                t.clips.iter().find(|c| c.id == e.clip || c.uid == e.clip)
                            })
                            .filter(|c| c.media.is_none())
                            .ok_or_else(denied)?;
                        require(!project.tracks.iter().any(|t| {
                            !self.covers(&t.id)
                                && t.all_clips().any(|c| c.pattern_line == clip.pattern_line)
                        }))
                    }
                    _ => Err(denied()),
                }
            }
            EditClip(e) => require(
                self.covers(&e.track) && e.target_track.as_deref().is_none_or(|id| self.covers(id)),
            ),
            EditTrack(TrackEdit {
                action: TrackAction::Update,
                track: Some(track),
                position: None,
                output: None,
                ..
            })
            | SetKeyMap { track, .. } => require(self.covers(track)),
            SetTrack { track, solo, .. } => {
                require(self.covers(track) && (solo.is_none() || self.global()))
            }
            SetParameter { address, .. } => self.parameter(project, address),
            EditAutomation(e) => self.parameter(project, &e.address),
            EditCurves { changes, .. } => self.check_curves(project, changes),
            EditTrack(e) => {
                require(self.global() && self.has("structure"))?;
                if matches!(e.action, TrackAction::Delete | TrackAction::Duplicate)
                    && let Some(track) = project
                        .tracks
                        .iter()
                        .find(|t| Some(&t.id) == e.track.as_ref())
                    && track.inserts.iter().any(|i| i.device.is_some())
                {
                    require(self.has("plugins"))?;
                }
                Ok(())
            }
            SetTempo { .. } | EditTimeMap { .. } | PersistProjectId { .. } | EditRouting(_) => {
                require(self.global() && self.has("structure"))
            }
            EditMedia(_) => require(self.global() && self.has("structure") && self.has("files")),
            SetInstrumentParts { .. } => {
                require(self.global() && self.has("structure") && self.has("plugins"))
            }
            _ => Err(denied()),
        }
    }
}

impl Session {
    pub(in crate::session) fn check_participant(
        &self,
        connection: u64,
        command: &Command,
    ) -> Outcome<()> {
        if matches!(command, Command::Describe {} | Command::Status {}) {
            return Ok(());
        }
        let participant = self.participant(connection).ok_or_else(denied)?;
        participant.check(&self.doc, command)?;
        match command {
            Command::Undo { .. }
            | Command::Redo { .. }
            | Command::Apply { .. }
            | Command::Replace { .. } => self.check_source_change(&participant.grant, command),
            _ => Ok(()),
        }
    }

    pub(in crate::session) fn check_proposal_scope(
        &self,
        actor_id: &str,
        edits: &[Value],
    ) -> Outcome<()> {
        require(!self.participants.reconciliation_failed)?;
        let identity = self.actor_lookup(actor_id)?;
        let grant = Grant::from_identity(&self.doc, &identity)?;
        require(grant.has("propose"))?;
        grant.check_edits(&self.doc, edits)
    }

    pub(in crate::session) fn check_review_scope(
        &self,
        connection: u64,
        edits: &[Value],
    ) -> Outcome<()> {
        let grant = &self.participant(connection).ok_or_else(denied)?.grant;
        require(grant.has("review"))?;
        grant.check_edits(&self.doc, edits)
    }
}

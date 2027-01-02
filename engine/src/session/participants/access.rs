//! One allowlist for direct edits, previews, proposals, reviews and commits.
use super::*;
use crate::{
    api::{TrackAction, TrackEdit},
    model::{
        media::ClipParameter,
        parameter_macros::{ParameterMacro, project_definition},
        parameters::Parameter,
        routing::SendRoute,
    },
};

fn readable_query(entity: &str, filter: Option<&Value>) -> bool {
    match entity {
        "tracks" | "clips" | "patterns" | "notes" | "nodes" | "automation" | "media"
        | "curve_sources" | "curve_instances" | "curve_points" | "curve_presets" => true,
        // An unfiltered parameter query can reach a live plug-in adapter.
        "parameters" => filter.is_some_and(|f| {
            f.get("track").is_some_and(Value::is_string)
                || f["address"]
                    .as_str()
                    .is_some_and(|a| a.starts_with("macro:") || mixer_parameter(a))
        }),
        _ => false,
    }
}

fn mixer_parameter(address: &str) -> bool {
    address.starts_with("vca:")
        || address.starts_with("modulator:")
        || address.starts_with("modulation:")
}

fn project_parameter(project: &Project, address: &str) -> bool {
    ParameterMacro::resolve(project, address).is_some()
        || Parameter::resolve(project, address).is_some()
        || ClipParameter::resolve(project, address).is_some()
        || SendRoute::resolve(project, address).is_some()
        || mixer_parameter(address)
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
            | RealtimeStatus {}
            | Validate { .. }
            | SourceLanguage { .. }
            | PreviewCurveTransform { .. }
            | SampleCurve(_) => Ok(()),
            // Play is handled separately because it may open an output.
            Pause {}
            | Stop {}
            | StopSounds { .. }
            | Seek { .. }
            | Loop { .. }
            | SetTransport { .. }
            | ResetLevels { .. } => require(grant.global() && grant.has("transport")),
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
                grant.check_batch(doc, edits, self.desktop() && grant.has("edit"))
            }
            Transaction { edits, .. } | MergeTransaction { edits, .. } => {
                require(grant.has("edit"))?;
                grant.check_batch(doc, edits, self.desktop())
            }
            Apply { .. } | Replace { .. } => {
                require(grant.has("edit") && grant.global() && grant.has("structure"))
            }
            SavePackage { .. } => {
                require(grant.global() && grant.has("files") && grant.has("edit"))
            }
            ThawTrack { track, .. } => require(grant.has("edit") && grant.covers(track)),
            _ if self.desktop() => grant.check_local(doc, command),
            _ => grant.direct_edit(doc, command, false),
        }
    }
}

impl Grant {
    pub(super) fn direct_edit(
        &self,
        doc: &Document,
        command: &Command,
        desktop: bool,
    ) -> Outcome<()> {
        require(self.has("edit"))?;
        self.check_edit(self.project(doc)?, &doc.source, command, desktop)
    }

    pub(super) fn check_edits(&self, doc: &Document, edits: &[Value]) -> Outcome<()> {
        // Proposals never carry the author's private desktop verification
        // into the reviewer's preview or the eventual transaction.
        self.check_batch(doc, edits, false)
    }

    fn check_batch(&self, doc: &Document, edits: &[Value], desktop: bool) -> Outcome<()> {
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
                Command::EditTrackVersion(_) => {
                    placements_changed = true;
                    curves_changed = true;
                }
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
            self.check_edit(project, &doc.source, &command, desktop)?;
        }
        Ok(())
    }

    pub(super) fn parameter(&self, project: &Project, address: &str) -> Outcome<()> {
        if mixer_parameter(address) {
            return require(self.global() && self.has("edit"));
        }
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

    fn check_edit(
        &self,
        project: &Project,
        source: &str,
        command: &Command,
        desktop: bool,
    ) -> Outcome<()> {
        use Command::*;
        require(crate::edit::track_groups::permitted(
            project,
            source,
            command,
            self.global(),
            |id| self.covers(id),
        ))?;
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
            EditTrackVersion(e) => require(self.covers(&e.track)),
            EditClip(e) => require(
                self.covers(&e.track) && e.target_track.as_deref().is_none_or(|id| self.covers(id)),
            ),
            EditTrack(TrackEdit {
                action: TrackAction::Update,
                track: Some(track),
                position: None,
                output: None,
                ..
            }) => require(self.covers(track)),
            SetMidiChain { track, .. } => require(self.covers(track)),
            SetKeyMap {
                track, instance, ..
            } => require(self.covers(track) && (instance.is_none() || self.has("plugins"))),
            SetTrack {
                track, solo, mute, ..
            } => {
                let clears_solo = project.tracks.iter().any(|t| {
                    t.id == *track
                        && mute.is_some_and(|v| v != t.mute)
                        && crate::edit::parameters::declares_solo(source, t)
                });
                require(self.covers(track) && (self.global() || solo.is_none() && !clears_solo))
            }
            SetParameter {
                address,
                value: crate::api::ParameterValue::Switch(value),
                ..
            } if Parameter::resolve(project, address).is_some_and(|(track, param)| {
                param == Parameter::Mute
                    && *value != track.mute
                    && crate::edit::parameters::declares_solo(source, track)
            }) =>
            {
                require(self.global() && self.has("edit"))
            }
            EditParameterMacro { change, .. } => {
                require(self.global() && self.has("structure"))?;
                let plugins = change.address().is_some_and(|a| a.starts_with("plugin:"))
                    || project
                        .parameter_macros
                        .iter()
                        .any(|m| m.id == change.id() && m.uses_plugins());
                require(!plugins || desktop && self.has("plugins"))
            }
            SetParameter {
                revision,
                address,
                value,
                record_at,
            } if address.starts_with("macro:") => {
                let control = ParameterMacro::resolve(project, address).ok_or_else(denied)?;
                let position = value.number().ok_or_else(denied)?;
                require(record_at.is_none() && (self.global() || !control.targets.is_empty()))?;
                // Reuse the ordinary gate with the actual mapped switch value. This
                // also checks linked peers and any solo cleared by a mute write.
                for target in &control.targets {
                    if target.address.starts_with("plugin:") {
                        require(desktop && self.global() && self.has("plugins"))?;
                        continue;
                    }
                    let field = project_definition(project, &target.address).ok_or_else(denied)?;
                    let edit = SetParameter {
                        revision: *revision,
                        address: target.address.clone(),
                        value: target.map(&field, position).map_err(invalid)?,
                        record_at: None,
                    };
                    self.check_edit(project, source, &edit, desktop)?;
                }
                Ok(())
            }
            SetParameter { address, .. } if address.starts_with("plugin:") => {
                require(desktop && self.global() && self.has("plugins"))
            }
            EditPluginParameter { .. } => require(desktop && self.global() && self.has("plugins")),
            EditPluginDevice(_) => {
                require(desktop && self.global() && self.has("plugins") && self.has("structure"))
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
            EditMixSnapshot(_) | EditModulation { .. } | EditVca(_) => {
                require(self.global() && self.has("edit") && self.has("structure"))
            }
            SetTempo { .. } | EditTimeMap { .. } | PersistProjectId { .. } | EditRouting(_) => {
                require(self.global() && self.has("structure"))
            }
            EditMedia(_) => require(self.global() && self.has("structure") && self.has("files")),
            EditNetwork { .. } | SetInstrumentParts { .. } => {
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
        if let Command::ExecuteAction { id, arguments, .. } = command {
            require(participant.desktop() && self.is_following(connection).is_none())?;
            let info = self.automation.describe(id, false)?;
            if let Some(inner) =
                participant
                    .grant
                    .action_command(&info, arguments.as_ref(), self.doc.revision)?
            {
                // Only built-in leaves can be resolved here, never another wrapper.
                require(!matches!(inner, Command::ExecuteAction { .. }))?;
                return self.check_participant(connection, &inner);
            }
            return Ok(());
        }
        if self.package_path.is_some() {
            participant.check_draft_command(&self.doc, command)?;
        } else {
            participant.check(&self.doc, command)?;
        }
        match command {
            Command::RetryExport { job, .. } if self.export.needs_hosts(*job) => {
                require(participant.grant.has("plugins"))
            }
            Command::Undo { .. }
            | Command::Redo { .. }
            | Command::Apply { .. }
            | Command::Replace { .. } => {
                self.check_source_change(connection, &participant.grant, command)
            }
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
        grant.check_edits(self.shared_document(), edits)
    }
}

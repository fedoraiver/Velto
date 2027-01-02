//! A managed engine owns exactly one project. Permissions belong to verified actors. Selection belongs to each socket.
use super::*;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[cfg(test)]
#[path = "managed/direct_save_tests.rs"]
mod direct_save_tests;
#[cfg(test)]
#[path = "managed/last_client_tests.rs"]
mod last_client_tests;
#[cfg(target_os = "macos")]
#[path = "managed/macos.rs"]
pub(super) mod macos;

const HEADLESS_IDLE: Duration = Duration::from_secs(300);
const EXIT_RETRY: Duration = Duration::from_secs(1);

pub(crate) struct Creation {
    file: std::fs::File,
    source: String,
}

pub(super) struct Managed {
    id: String,
    token: String,
    project: PathBuf,
    port: u16,
    idle_since: Instant,
    desktop_closed: Arc<AtomicBool>,
    retry_at: Option<Instant>,
    closing: Option<Instant>,
    creation: Option<Creation>,
}

impl Managed {
    // The group dispatch fixture installs in-memory participants directly.
    // Do not attach a package, acquire a lease or enroll an actor.
    #[cfg(test)]
    pub(super) fn for_track_group_tests(project: PathBuf) -> Self {
        Self {
            id: "groups".into(),
            token: String::new(),
            project,
            port: 0,
            idle_since: Instant::now(),
            desktop_closed: Arc::default(),
            retry_at: None,
            closing: None,
            creation: None,
        }
    }

    fn reset_idle(&mut self) {
        self.idle_since = Instant::now();
        self.retry_at = None;
    }
}

/// The worker never publishes into a private workspace. Keep the previous
/// project and index recoverable until the entire package has been replaced.
pub(super) struct PackageFreeze<'a> {
    members: Vec<(&'a str, &'a [u8])>,
    bom: bool,
    pub(super) index: crate::resource_pool::FreezeIndex,
}

impl<'a> PackageFreeze<'a> {
    pub(super) fn stage(
        session: &Session,
        outputs: &'a [crate::audio::wav::FreezeOutput],
        next: (&Project, &str, &crate::plugin_state::Index),
        recording: Option<&str>,
    ) -> Outcome<Option<Self>> {
        if outputs.is_empty() {
            return Ok(None);
        }
        let mut members = Vec::with_capacity(outputs.len());
        for output in outputs {
            let crate::audio::wav::FreezeTarget::Package(bytes) = &output.target else {
                if outputs.len() == 1 {
                    return Ok(None);
                }
                return Err(invalid("Expected package members."));
            };
            members.push((output.loaded.native.path.as_str(), bytes.as_slice()));
        }
        let bom = std::fs::metadata(&session.path).map_err(io_error)?.len()
            == session.doc.source.len() as u64 + 3;
        let index = session
            .resource_pool()?
            .retain_package_media(&session.path, session.project()?, next, recording, || {
                session.verify_resource_source()
            })
            .map_err(io_error)?;
        Ok(Some(Self {
            members,
            bom,
            index,
        }))
    }

    pub(super) fn finish(
        self,
        session: &mut Session,
        text: &str,
        publication: Outcome<()>,
    ) -> Outcome<()> {
        let replaced = publication.is_ok();
        let result = publication.and_then(|()| {
            let workspace = session.workspace.as_mut().ok_or_else(conflict)?;
            match self.members.as_slice() {
                [(path, bytes)] => workspace.save_freeze(path, bytes, text, self.index.stamp()),
                members => workspace.save_freezes(members, text, self.index.stamp()),
            }
            .map_err(|e| ("conflict", e))
        });
        let Err((code, reason)) = result else {
            return Ok(());
        };
        let rollback = if replaced {
            session.rollback_freeze_text(text, self.bom)
        } else {
            Ok(())
        };
        if let Err((_, error)) = rollback.and_then(|()| self.index.rollback().map_err(io_error)) {
            let message = format!("{reason} Could not restore the package workspace. {error}");
            session.package_dirty = true;
            session.package_error = Some(message.clone());
            session.watcher.reset();
            return Err((code, message));
        }
        Err((code, reason))
    }
}

fn denied() -> (&'static str, String) {
    (
        "denied",
        "This operation requires a bound participant or the verified desktop.".into(),
    )
}

impl Session {
    pub(super) fn output_base(&self) -> &Path {
        self.package_path.as_deref().unwrap_or(&self.path)
    }

    pub(super) fn check_package_media(&self, project: &Project) -> Outcome<()> {
        self.check_package_media_except(project, &[])
    }

    pub(super) fn check_package_media_except(
        &self,
        project: &Project,
        new_ids: &[&str],
    ) -> Outcome<()> {
        let Some(workspace) = self.workspace.as_ref() else {
            return Ok(());
        };
        if self
            .doc
            .project
            .as_ref()
            .is_some_and(|old| old.id != project.id)
        {
            return Err(invalid("The project ID cannot change inside a package."));
        }
        if !project.id_persisted && self.project_id_persisted() {
            return Err(invalid(
                "A saved project ID cannot be removed from a package.",
            ));
        }
        // History can retain a media path even when the user immediately undoes the edit.
        // Only fresh IDs of this engine-owned publication may be absent.
        if project.media.iter().any(|source| {
            !new_ids.contains(&source.id.as_str())
                && !workspace.contains_media(&source.path)
                && !self.package_links.contains(&source.path)
        }) {
            return Err(invalid(
                "Import media with edit_media or use relink_media_link to repair a linked file.",
            ));
        }
        Ok(())
    }

    pub(crate) fn create_managed(path: &Path) -> Result<Creation, String> {
        let source = identity::independent(files::EMPTY);
        let file = files::write_package(path, &source, None, || Ok(())).map_err(|e| e.1)?;
        // The package reader denies write sharing on Windows. Retain a read-only
        // receipt for this exact file before releasing the publishing handle.
        let file =
            crate::package_workspace::creation_receipt(file, path).map_err(|e| e.to_string())?;
        Ok(Creation { file, source })
    }

    fn matches_creation(&self, creation: &Creation) -> bool {
        self.doc.error.is_none()
            && self.doc.source == creation.source
            && self
                .workspace
                .as_ref()
                .is_some_and(|w| w.verify_original().is_ok())
            && crate::media::access::check_handle(&creation.file, self.output_base()).is_ok()
    }

    pub(crate) fn verify_creation(
        &mut self,
        creation: Creation,
        claim: bool,
    ) -> Result<(), String> {
        if !self.matches_creation(&creation) {
            return Err("The new package changed before the session opened.".into());
        }
        if claim {
            self.managed
                .as_mut()
                .ok_or("An owner claim requires a managed session.")?
                .creation = Some(creation);
        }
        Ok(())
    }

    pub(crate) fn attach_project(
        &mut self,
        path: PathBuf,
        lease: crate::project_lock::ProjectLock,
        workspace: Option<crate::package_workspace::Workspace>,
        credentials: Option<(String, String)>,
        port: u16,
    ) {
        self.separation.clear();
        self.lease = Some(lease);
        self.package_path = workspace.as_ref().map(|_| path.clone());
        self.workspace = workspace;
        self.refresh_links();
        self.restore_package_freezes();
        // A stream bound before a session changed its trust domain is private
        // to the old connection, even if a later port has the same name.
        self.retrospective = Default::default();
        self.retrospective
            .configure(self.settings.retrospective_midi());
        self.managed = credentials.map(|(id, token)| Managed {
            id,
            token,
            project: path,
            port,
            idle_since: Instant::now(),
            desktop_closed: Arc::default(),
            retry_at: None,
            closing: None,
            creation: None,
        });
        self.reconcile_attached_participants();
        self.begin_drafts();
    }

    pub(super) fn refresh_links(&mut self) {
        if self
            .workspace
            .as_ref()
            .is_some_and(|w| w.mode() == "symlink")
        {
            self.package_links = self.link_targets().unwrap_or_default();
            self.media_relink.link_error = self.restore_media_links().err().map(|e| e.1);
        }
    }

    fn rollback_freeze_text(&self, proposed: &str, bom: bool) -> Outcome<()> {
        let mut bytes = Vec::new();
        if bom {
            bytes.extend_from_slice(b"\xef\xbb\xbf");
        }
        bytes.extend_from_slice(self.doc.source.as_bytes());
        let (temp, staged) =
            crate::package_workspace::Staging::prepare(&self.path, &bytes).map_err(io_error)?;
        reload::replace(
            temp,
            &self.path,
            || {
                staged.verify(&self.path).map_err(io_error)?;
                let meta = self.path.symlink_metadata().map_err(io_error)?;
                if !meta.is_file()
                    || crate::plugin_state::resources::linked(&meta)
                    || meta.len() != proposed.len() as u64
                    || self.read().as_deref() != Ok(proposed)
                {
                    return Err(conflict());
                }
                Ok(())
            },
            io_error,
        )?;
        self.watcher.saved(&self.doc.source);
        Ok(())
    }

    pub(super) fn package_view(&self) -> Value {
        self.workspace.as_ref().map_or(Value::Null, |w| {
            json!({
                "path":self.package_path, "media_mode":w.mode(), "dirty":self.package_dirty,
                "managed":self.private_view(), "error":self.relink_package_error(),
                "links":self.package_links, "recovery":self.recovery_offer()
            })
        })
    }

    #[cfg(test)]
    pub(super) fn save_package(&mut self, revision: u64) -> Outcome<Value> {
        self.save_package_named(revision, None)
    }
    pub(super) fn save_package_named(
        &mut self,
        revision: u64,
        message: Option<&str>,
    ) -> Outcome<Value> {
        self.check(revision)?;
        self.verify_source()?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let workspace = self
            .workspace
            .as_ref()
            .ok_or_else(|| invalid("Open a package first."))?;
        #[cfg(test)]
        direct_save_tests::after_source_check(&self.path);
        // Re-encoding a clean standalone project would strip an optional
        // protected history member and manufacture a content-free commit.
        let commit = if !self.project_id_persisted() {
            self.save_first_identity(message)?
        } else if !workspace.dirty() {
            workspace.verify_original().map_err(|e| ("conflict", e))?;
            self.verify_source()?;
            Value::Null
        } else {
            let (before, after) = workspace
                .preview_save(&self.doc.source)
                .map_err(|e| ("conflict", e))?;
            let pending = self.prepare_version(&before, &after, None, message)?;
            self.workspace
                .as_mut()
                .unwrap()
                .save_previewed(&after)
                .map_err(|e| ("conflict", e))?;
            self.complete_version(pending)
        };
        self.drafts.pending = Default::default();
        self.package_dirty = false;
        Ok(
            json!({"revision":self.doc.revision,"path":self.package_path,"package":self.package_view(),"saved":true,"commit":commit}),
        )
    }

    pub(super) fn managed_id(&self) -> Option<&str> {
        self.managed.as_ref().map(|m| m.id.as_str())
    }

    pub(crate) fn managed_row(&self) -> Option<Value> {
        let m = self.managed.as_ref()?;
        let participants = self.participants.len();
        let active = self.managed_busy().is_some() || self.unshelved();
        let doc = self.shared_document();
        let project_id = doc
            .project
            .as_ref()
            .filter(|p| p.id_persisted && doc.error.is_none())
            .map(|p| &p.id);
        Some(
            json!({"session_id":m.id,"project":m.project,"project_id":project_id,"desktop_pid":self.managed_desktop_pid(),"build":crate::model::build_info(),"port":m.port,"pid":std::process::id(),"desktop":self.managed_desktop_open(),"idle":!active && participants==0,"participants":participants,"active":active}),
        )
    }

    pub(super) fn track_desktop_exit(&mut self, closed: Arc<AtomicBool>) {
        if let Some(m) = &mut self.managed {
            // Each launch has its own receipt. A previous desktop can no
            // longer authorize shutdown after the project has been reopened.
            m.desktop_closed = closed;
            m.reset_idle();
        }
    }

    pub(super) fn managed_participant_left(&mut self) {
        // The connection gate can skip exit checks throughout a long session.
        if let Some(m) = &mut self.managed {
            m.reset_idle();
        }
    }

    pub(crate) fn managed_exit(&mut self) -> bool {
        let Some(m) = self.managed.as_ref() else {
            return false;
        };
        // Give the requesting socket time to deliver its final response. No new work is admitted.
        if let Some(closing) = m.closing {
            return closing.elapsed() >= Duration::from_millis(200);
        }
        // A CLI may use a new connection for each request. Only a normal
        // desktop exit allows reclamation without the headless idle period.
        let closed = m.creation.is_none() && m.desktop_closed.load(Ordering::Acquire);
        let blocked = if closed {
            self.managed_release_blocked()
        } else {
            self.managed_idle_blocked()
        };
        if self.participants.len() != 0 || blocked || self.unshelved() {
            self.managed.as_mut().unwrap().reset_idle();
            return false;
        }
        if !closed && (m.idle_since.elapsed() < HEADLESS_IDLE || self.managed_busy().is_some()) {
            return false;
        }
        if m.retry_at.is_some_and(|at| Instant::now() < at) {
            return false;
        }
        // Tree verification reads media too. Throttle failed attempts, but
        // never delay the first check after the last participant or job.
        if self.try_managed_exit(closed) {
            return true;
        }
        self.managed.as_mut().unwrap().retry_at = Some(Instant::now() + EXIT_RETRY);
        false
    }

    fn try_managed_exit(&mut self, closed: bool) -> bool {
        if self.shared_workspace().is_some_and(|w| w.dirty()) {
            if !self.private_view() {
                self.package_dirty = true;
            }
            return false;
        }
        if !closed {
            return true;
        }
        // A locally retained draft can depend on the exact original package.
        if self.package_dirty
            && self
                .shared_workspace()
                .is_some_and(|w| w.verify_original().is_err())
        {
            return false;
        }
        // The watcher may not yet have reported a change to the checkout.
        self.verify_source().is_ok() && self.release_idle_hosts() && self.release_idle_midi_ports()
    }

    pub(super) fn realtime_view(&self) -> Value {
        let mut view = self.realtime_status();
        if self.participants.len() != 0 {
            view["can_sleep"] = json!(false);
            view["sleep_blocked_by"] = json!("Other clients are connected.");
        }
        view
    }

    fn control_managed(&mut self, id: &str, token: &str, action: &str) -> Outcome<Value> {
        let m = self.managed.as_ref().ok_or_else(denied)?;
        if id != m.id || token != m.token {
            return Err(denied());
        }
        match action {
            "status" => {}
            "claim_owner" => {
                // Consume the exclusive publication receipt even on failure. A path,
                // an empty actor store or a repeated management call cannot recreate it.
                let creation = self
                    .managed
                    .as_mut()
                    .unwrap()
                    .creation
                    .take()
                    .ok_or_else(denied)?;
                if !self.matches_creation(&creation) {
                    return Err(conflict());
                }
                let owner = self.actor_login("Creator", None, true)?;
                return Ok(json!({"credential":owner.credential.ok_or_else(denied)?}));
            }
            "validate_package" => {
                self.shared_workspace()
                    .ok_or_else(|| invalid("Expected a package session."))?
                    .verify_original()
                    .map_err(|e| {
                        (
                            "conflict",
                            format!("{e} Show the existing session to recover your edits."),
                        )
                    })?;
            }
            "show" => self.managed_show(m.port).map_err(|e| ("desktop", e))?,
            "close" => {
                if self.participants.len() != 0
                    || self.managed_busy().is_some()
                    || self.unshelved()
                    || self.shared_workspace().is_some_and(|w| w.dirty())
                {
                    return Err(("busy","Close the desktop, save any package changes and finish outstanding work first.".into()));
                }
                self.managed.as_mut().unwrap().closing = Some(Instant::now());
            }
            _ => return Err(invalid("Unknown management action.")),
        }
        self.managed_row().ok_or_else(denied)
    }

    pub(super) fn dispatch_scoped(
        &mut self,
        connection: u64,
        command: Command,
        source: &'static str,
        desktop: bool,
        keyboard: bool,
    ) -> Outcome<Value> {
        use Command::*;
        let Some(m) = self.managed.as_ref() else {
            return self.run_command(command, source);
        };
        if m.closing.is_some() {
            return Err(("closing", "This project session is closing.".into()));
        }
        if let ManageSession {
            session_id,
            token,
            action,
        } = &command
        {
            return self.control_managed(session_id, token, action);
        }
        let id = m.id.clone();
        if matches!(&command, Describe {}) && !desktop {
            let mut value = api::describe();
            value["session_id"] = json!(id);
            value["project"] = json!(m.project);
            value["tools"].as_array_mut().unwrap().retain(|tool| {
                matches!(
                    tool["name"].as_str(),
                    Some(
                        "describe"
                            | "status"
                            | "get"
                            | "source"
                            | "sync"
                            | "get_context"
                            | "query"
                            | "get_parameter"
                            | "select"
                            | "convert_time"
                            | "list_capabilities"
                            | "list_changes"
                            | "undo_change"
                            | "list_proposals"
                            | "list_participants"
                            | "set_participant"
                            | "follow_selection"
                            | "propose_transaction"
                            | "preview_transaction"
                            | "merge_transaction"
                            | "transaction"
                            | "edit_note"
                            | "edit_track"
                            | "edit_mix_snapshot"
                            | "edit_track_version"
                            | "edit_parameter_macro"
                            | "edit_modulation"
                            | "edit_vca"
                            | "set_track"
                            | "set_parameter"
                            | "resolve_proposal"
                            | "edit_clip"
                            | "edit_media"
                            | "edit_routing"
                            | "edit_network"
                            | "edit_automation"
                            | "edit_curves"
                            | "sample_curve"
                            | "preview_curve_transform"
                            | "set_tempo"
                            | "edit_time_map"
                            | "set_key_map"
                            | "set_midi_chain"
                            | "validate"
                            | "source_language"
                            | "undo"
                            | "redo"
                            | "apply"
                            | "replace"
                            | "realtime_status"
                            | "save_package"
                            | "draft_status"
                            | "shared_snapshot"
                            | "keep_draft"
                            | "discard_draft"
                            | "submit_draft"
                            | "update_draft_proposal"
                            | "withdraw_draft_proposal"
                            | "sync_workspace"
                            | "list_transactions"
                            | "list_commits"
                            | "revert_transaction"
                            | "revert_commit"
                            | "set_snapshot_tag"
                            | "restore_snapshot"
                            | "seek"
                            | "loop"
                            | "set_transport"
                            | "reset_levels"
                            | "pause"
                            | "stop"
                            | "stop_sounds"
                    )
                )
            });
            return Ok(value);
        }
        self.ensure_draft_engine()?;
        if m.creation.is_some() {
            return Err((
                "busy",
                "The creator has not finished opening this project.".into(),
            ));
        }
        if let BindSession {
            session_id,
            actor,
            credential,
            workspace,
        } = &command
        {
            if desktop || keyboard {
                return Err(denied());
            }
            if session_id != &id {
                return Err(("stale_session", "Select the intended session again.".into()));
            }
            if !matches!(workspace.as_deref(), None | Some("shared" | "independent")) {
                return Err(invalid("Choose shared or independent workspace."));
            }
            let mut bound = self.with_published_document(|s| {
                s.bind_session(connection, session_id, actor, credential.as_deref())
            })?;
            self.use_independent(connection, workspace.as_deref() == Some("independent"));
            if self.private_view() {
                bound["workspace"] = json!(if self.shares_workspace(connection) {
                    "shared"
                } else {
                    "independent"
                });
            }
            return Ok(bound);
        }
        if desktop {
            // Reading the catalog proves no ongoing right to act as this desktop.
            if matches!(command, Describe {}) {
                return self.run_command(command, source);
            }
            self.with_published_document(|s| s.register_desktop(connection, &id))?;
            if !self.has_capability(connection, "devices") {
                self.trusted_device_request = false;
            }
        }
        if keyboard && matches!(&command, MidiInput(_) | MidiRecording(_)) {
            // A keyboard pipe is a separate socket of the verified desktop.
            let owner = self.desktop_connection.ok_or_else(denied)?;
            self.check_participant(owner, &command)?;
            let actor = self.participant_actor(owner).ok_or_else(denied)?.to_owned();
            let previous = std::mem::replace(&mut self.actor_id, actor);
            let result = self.run_command(command, source);
            self.actor_id = previous;
            return result;
        }
        if matches!(command, Status {}) && self.participant_actor(connection).is_none() {
            if self.private_view() {
                return Ok(
                    json!({"engine_pid":std::process::id(),"build":crate::model::build_info(),"revision":self.shared_document().revision,"session_id":id,"project":self.output_base()}),
                );
            }
            return self.run_command(command, source);
        }
        let actor = self
            .participant_actor(connection)
            .ok_or_else(denied)?
            .to_owned();
        if self.desktop_connection == Some(connection) && !desktop {
            return Err(denied());
        }
        if let SetParticipant {
            actor_id,
            role,
            tracks,
            capabilities,
        } = &command
        {
            return self.with_published_document(|s| {
                s.check_participant(connection, &command)?;
                s.set_participant(actor_id, role, tracks, capabilities.as_deref())
            });
        }
        if self.private_view() {
            match &command {
                Undo {
                    transaction_id: None,
                    ..
                }
                | Redo {
                    transaction_id: None,
                    ..
                } if !desktop => {
                    return Err(invalid("Supply the expected workspace transaction_id."));
                }
                DiscardDraft { .. }
                    if self.shares_workspace(connection)
                        && !self.has_capability(connection, "manage") =>
                {
                    return Err(denied());
                }
                _ => {}
            }
        }
        let workspace = if self.shares_workspace(connection) {
            super::actors::DESKTOP_ID
        } else {
            &actor
        };
        self.in_actor_view(workspace, |s| {
            s.run_bound(connection, command, source, desktop, &id, &actor)
        })
    }

    fn run_bound(
        &mut self,
        connection: u64,
        command: Command,
        source: &'static str,
        desktop: bool,
        id: &str,
        actor: &str,
    ) -> Outcome<Value> {
        use Command::*;
        if matches!(&command, ResolveWorkspaceRecovery { .. }) {
            if !desktop || self.recovery_offer().is_none() {
                return Err(denied());
            }
        } else {
            self.check_participant(connection, &command)?;
        }
        match &command {
            ListParticipants {} => return self.participants_view(id),
            FollowSelection { follow, client_id } => {
                let target = if !follow {
                    None
                } else if let Some(client_id) = client_id {
                    Some(self.participant_connection(client_id)?)
                } else {
                    Some(
                        self.desktop_connection
                            .ok_or_else(|| invalid("No desktop is connected."))?,
                    )
                };
                return self.follow_client(connection, target);
            }
            _ => {}
        }
        let snapshot = matches!(command, Get {} | Sync { .. });
        let previous = std::mem::replace(&mut self.actor_id, actor.to_owned());
        let context = (!desktop || self.is_following(connection).is_some())
            .then(|| self.enter_client_context(connection));
        let result = self.run_command(command, source);
        if let Some(context) = context {
            self.leave_client_context(connection, context);
        }
        self.actor_id = previous;
        let mut result = result?;
        if snapshot && desktop && !self.desktop_media_access(connection) {
            // Invalidate cached peaks even when only the desktop grant changed.
            result["media_generation"] = Value::Null;
        }
        if snapshot && !desktop {
            // Per-user preferences and script registrations are not part of a project grant.
            if let Some(row) = result.as_object_mut() {
                if self.private_view() {
                    row.insert(
                        "package".into(),
                        json!({"path":self.output_base(),"dirty":self.package_dirty}),
                    );
                }
                let private = self.private_view();
                row.retain(|key, _| {
                    private && matches!(key.as_str(), "draft" | "package")
                        || matches!(
                            key.as_str(),
                            "build" | "session_id" | "revision" | "document" | "status" | "cursor"
                        )
                });
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::keyboard::editor::DesktopReply;

    fn request(s: &mut Session, connection: u64, mut body: Value) -> Value {
        if body.get("revision") == Some(&Value::Null) {
            body["revision"] = json!(s.doc.revision);
        }
        let command = serde_json::from_value(body).unwrap();
        serde_json::from_str(&s.dispatch_socket(
            connection,
            command,
            "gui",
            Some(connection as u128),
        ))
        .unwrap()
    }

    fn fixture() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.velto");
        std::fs::write(&file,"velto 1\ntitle \"Draft\"\ntempo 120\nmeter 4/4\nbars 2\ntrack a \"A\"\n  gain -2\nend\ntrack b \"B\"\n  gain -3\nend\nfinish\n").unwrap();
        let file = file.canonicalize().unwrap();
        let mut s = Session::open(file.clone(), dir.path().join("settings.json"));
        let lease = crate::project_lock::ProjectLock::acquire(&file).unwrap();
        s.attach_project(
            file,
            lease,
            None,
            Some(("test".into(), "private".into())),
            54001,
        );
        (dir, s)
    }

    #[test]
    fn managed_exit_requires_a_successful_exit_from_the_current_child() {
        let (_dir, mut s) = fixture();
        let pipe = s.simulated_desktop();
        let first = Arc::new(AtomicBool::new(false));
        s.track_desktop_exit(Arc::clone(&first));
        drop(pipe);
        s.poll_editor_bindings();
        assert!(
            !s.managed_exit(),
            "The pipe can fail before the child exits"
        );

        // An unsuccessful exit leaves no receipt. A subsequent launch
        // replaces the receipt even if an old completion arrives late.
        let pipe = s.simulated_desktop();
        let current = Arc::new(AtomicBool::new(false));
        s.track_desktop_exit(Arc::clone(&current));
        first.store(true, Ordering::Release);
        drop(pipe);
        s.poll_editor_bindings();
        assert!(!s.managed_exit());
        current.store(true, Ordering::Release);
        assert!(s.managed_exit(), "No additional socket event is needed");
    }

    #[test]
    fn managed_exit_rechecks_the_checkout_after_a_throttled_failure() {
        let (_dir, mut s) = fixture();
        drop(s.simulated_desktop());
        s.poll_editor_bindings();
        // Race the watcher without polling it or waiting on the wall clock.
        std::fs::write(&s.path, "external edit").unwrap();
        assert!(!s.managed_exit());
        assert!(s.managed.as_ref().unwrap().retry_at.is_some());
        std::fs::write(&s.path, &s.doc.source).unwrap();
        s.managed.as_mut().unwrap().retry_at = Some(Instant::now() + HEADLESS_IDLE);
        assert!(!s.managed_exit());
        s.managed.as_mut().unwrap().retry_at = Some(Instant::now());
        assert!(s.managed_exit());
    }

    #[test]
    fn managed_exit_resets_idle_and_retry_only_for_a_registered_departure() {
        let (_dir, mut s) = fixture();
        let bind = json!({"op":"bind_session","session_id":"test","actor":"Agent"});
        assert_eq!(request(&mut s, 2, bind)["ok"], true);
        let before = s.managed.as_ref().unwrap().idle_since;
        s.managed.as_mut().unwrap().retry_at = Some(Instant::now() + EXIT_RETRY);
        s.disconnect(3);
        assert_eq!(s.managed.as_ref().unwrap().idle_since, before);
        assert!(s.managed.as_ref().unwrap().retry_at.is_some());
        let leaving = Instant::now();
        s.disconnect(2);
        assert!(s.managed.as_ref().unwrap().idle_since >= leaving);
        assert!(s.managed.as_ref().unwrap().retry_at.is_none());
        assert!(!s.managed_exit(), "Headless CLI requests may reconnect");
    }

    #[test]
    fn desktop_snapshots_distinguish_global_input_and_recording_access() {
        let (_dir, mut s) = fixture();
        let pipe = s.simulated_desktop();
        pipe.send(Ok(DesktopReply::Connected(1))).unwrap();
        s.poll_editor_bindings();
        let initial = request(&mut s, 1, json!({"op":"get"}));
        assert_eq!(
            initial["result"]["status"]["devices"]["recording_allowed"],
            true
        );
        let bind = json!({"op":"bind_session","session_id":"test","actor":"Producer"});
        let actor = request(&mut s, 2, bind)["result"]["actor_id"].clone();
        let owner = json!({"op":"set_participant","actor_id":actor,"role":"owner"});
        assert_eq!(request(&mut s, 1, owner)["ok"], true);
        for (scope, caps, input, recording) in [
            (
                json!(["a"]),
                json!(["devices", "files", "edit"]),
                false,
                false,
            ),
            (json!([]), json!(["edit", "files"]), false, false),
            (json!([]), json!(["devices", "edit"]), true, false),
            (json!([]), json!(["devices", "files"]), true, false),
            (json!([]), json!(["devices", "files", "edit"]), true, true),
        ] {
            let update = json!({"op":"set_participant","actor_id":"desktop","role":"owner",
                "tracks":scope,"capabilities":caps});
            assert_eq!(request(&mut s, 2, update)["ok"], true);
            for (query, path) in [
                (json!({"op":"sync"}), "/result/status/devices"),
                (
                    json!({"op":"get_context","fields":["transport"]}),
                    "/result/transport/devices",
                ),
            ] {
                let reply = request(&mut s, 1, query);
                let devices = reply.pointer(path).unwrap_or_else(|| panic!("{reply}"));
                assert_eq!(devices["input_allowed"], input);
                assert_eq!(devices["recording_allowed"], recording);
            }
            let status = request(&mut s, 1, json!({"op":"audio_recording","action":"status"}));
            if input {
                assert_eq!(status["result"]["allowed"], recording);
            } else {
                assert_eq!(status["code"], "denied");
            }
            assert!(!s.state.devices.input_allowed && !s.state.devices.recording_allowed);
            assert!(s.capture.is_none() && s.take.is_none());
        }
    }

    #[test]
    fn waveform_generation_tracks_desktop_file_access_without_an_edit() {
        let (_dir, mut s) = fixture();
        let pipe = s.simulated_desktop();
        pipe.send(Ok(DesktopReply::Connected(1))).unwrap();
        s.poll_editor_bindings();
        let initial = request(&mut s, 1, json!({"op":"get"}));
        let revision = &initial["result"]["revision"];
        let generation = &initial["result"]["media_generation"];
        assert!(revision.is_u64() && generation.is_u64());
        let bind = json!({"op":"bind_session","session_id":"test","actor":"Producer"});
        let actor = request(&mut s, 2, bind)["result"]["actor_id"].clone();
        let owner = json!({"op":"set_participant","actor_id":actor,"role":"owner"});
        assert_eq!(request(&mut s, 1, owner)["ok"], true);
        let sync = json!({"op":"sync","since":revision});
        let peaks = json!({"op":"read_media_peaks","revision":revision,
            "clip_uid":"absent","start":0,"end":1,"columns":1});
        for (tracks, capabilities, allowed) in [
            (json!([]), json!([]), false),
            (json!(["a"]), json!(["files"]), false),
            (json!([]), json!(["files"]), true),
        ] {
            let update = json!({"op":"set_participant","actor_id":"desktop","role":"owner",
                "tracks":tracks,"capabilities":capabilities});
            assert_eq!(request(&mut s, 2, update)["ok"], true);
            let reply = request(&mut s, 1, sync.clone());
            assert_eq!(reply["result"]["revision"], *revision);
            assert!(reply["result"]["document"].is_null());
            let current = &reply["result"]["media_generation"];
            if allowed {
                assert_eq!(current, generation);
            } else {
                assert!(current.is_null());
            }
            // Only an authorized request reaches placement lookup.
            assert_eq!(
                request(&mut s, 1, peaks.clone())["code"],
                if allowed { "invalid" } else { "denied" }
            );
            assert!(request(&mut s, 2, sync.clone())["result"]["media_generation"].is_null());
        }
    }

    #[test]
    fn startup_discovery_rechecks_files_after_a_desktop_catalog_read() {
        let (dir, mut s) = fixture();
        s.discovery.set_roots(vec![(
            dir.path().to_owned(),
            crate::model::plugins::PluginFormat::Clap,
        )]);
        let pipe = s.simulated_desktop();
        pipe.send(Ok(DesktopReply::Connected(1))).unwrap();
        s.poll_editor_bindings();
        let list = json!({"op":"list_plugins"});
        let page = request(&mut s, 1, list.clone());
        assert_eq!(page["result"]["can_discover"], crate::plugins::SUPPORTED);
        assert_eq!(page["result"]["audio_unit_registry"], false);
        let version = page["result"]["paths_version"].as_str().unwrap();
        let bound = request(
            &mut s,
            2,
            json!({"op":"bind_session","session_id":"test","actor":"Producer"}),
        );
        let actor = bound["result"]["actor_id"].as_str().unwrap();
        let grant = json!({"op":"set_participant","actor_id":actor,"role":"owner"});
        assert_eq!(request(&mut s, 1, grant)["ok"], true);
        assert_eq!(request(&mut s, 2, list.clone())["code"], "denied");
        let restrict = json!({"op":"set_participant","actor_id":"desktop","role":"owner","capabilities":["plugins"]});
        assert_eq!(request(&mut s, 2, restrict)["ok"], true);
        let current = request(&mut s, 1, list);
        assert_eq!(current["result"]["paths_version"], version);
        assert_eq!(current["result"]["can_discover"], false);
        let refresh = json!({"op":"discover_plugins","paths_version":version});
        assert_eq!(request(&mut s, 1, refresh)["code"], "denied");
        let startup = json!({"op":"discover_plugins","startup":true,"paths_version":version});
        assert_eq!(request(&mut s, 1, startup)["code"], "denied");
        let update = json!({
            "op":"set_plugin_paths","paths_version":version,"paths":[],"check_on_startup":true
        });
        assert_eq!(request(&mut s, 1, update)["code"], "denied");
        assert!(!s.discovery.busy());
    }

    #[test]
    fn direct_verified_grants_and_author_review_preserve_scope_and_history() {
        let (_dir, mut s) = fixture();
        let pipe = s.simulated_desktop();
        pipe.send(Ok(DesktopReply::Connected(1))).unwrap();
        s.poll_editor_bindings();
        let bind = json!({"op":"bind_session","session_id":"test","actor":"Agent"});
        let actor = request(&mut s, 2, bind.clone())["result"]["actor_id"].clone();
        assert!(actor.is_string());
        let grant =
            json!({"op":"set_participant","actor_id":actor,"role":"contributor","tracks":["a"]});
        assert_eq!(request(&mut s, 2, grant.clone())["code"], "denied");
        let r = request(&mut s, 1, grant.clone());
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(
            request(
                &mut s,
                2,
                json!({"op":"set_track","track":"b","gain":-9,"revision":null})
            )["code"],
            "denied"
        );
        let proposal = request(
            &mut s,
            2,
            json!({"op":"propose_transaction","revision":null,"title":"Adjust A","edits":[{"op":"set_track","track":"a","gain":-8}]}),
        );
        assert_eq!(proposal["ok"], true, "{proposal}");
        let accept = json!({"op":"resolve_proposal","revision":null,"proposal_id":proposal["result"]["proposal_id"],"accept":true});
        assert_ne!(request(&mut s, 2, accept.clone())["ok"], true);
        let r = request(&mut s, 1, accept);
        assert_eq!(r["ok"], true, "{r}");
        let changes = request(&mut s, 2, json!({"op":"list_changes"}));
        let row = &changes["result"]["changes"][0];
        assert_eq!(row["actor"], actor, "{changes}");
        let undo =
            json!({"op":"undo_change","revision":null,"transaction_id":row["transaction_id"]});
        assert_eq!(
            request(
                &mut s,
                1,
                json!({"op":"set_participant","actor_id":actor,"role":"contributor","tracks":["b"]})
            )["ok"],
            true
        );
        assert_eq!(request(&mut s, 2, undo.clone())["code"], "denied");
        assert_eq!(request(&mut s, 1, grant)["ok"], true);
        let r = request(&mut s, 2, undo);
        assert_eq!(r["ok"], true, "{r}");
        assert!(s.doc.source.contains("gain -2"));
        assert_eq!(s.actor_id, "local");
        s.disconnect(2);
        let fresh = request(&mut s, 2, bind);
        assert_ne!(fresh["result"]["actor_id"], actor);
        assert_eq!(fresh["result"]["role"], "viewer");
    }

    #[test]
    fn stop_sounds_is_discoverable_but_requires_global_transport_on_each_call() {
        let (_dir, mut s) = fixture();
        let pipe = s.simulated_desktop();
        pipe.send(Ok(DesktopReply::Connected(1))).unwrap();
        s.poll_editor_bindings();
        let catalog = mcp(&mut s, 2, json!({"op":"describe"}));
        assert!(
            catalog["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == "stop_sounds")
        );
        let bound = mcp(
            &mut s,
            2,
            json!({"op":"bind_session","session_id":"test","actor":"Agent"}),
        );
        let actor = &bound["result"]["actor_id"];
        let all = json!({"op":"stop_sounds"});
        let track = json!({"op":"stop_sounds","track":"a"});
        let action = json!({"op":"execute_action","id":"velto.stop_sounds","arguments":{"track":"a"},"origin":"gui"});
        assert_eq!(mcp(&mut s, 2, all.clone())["code"], "denied");
        for (tracks, allowed) in [(json!([]), true), (json!(["a"]), false)] {
            let grant = json!({"op":"set_participant","actor_id":actor,"role":"owner",
                "capabilities":["transport"],"tracks":tracks});
            assert_eq!(request(&mut s, 1, grant)["ok"], true);
            for cmd in [all.clone(), track.clone()] {
                let reply = mcp(&mut s, 2, cmd);
                assert_eq!(reply["ok"], allowed, "{reply}");
                if !allowed {
                    assert_eq!(reply["code"], "denied");
                }
            }
            assert_eq!(mcp(&mut s, 2, action.clone())["code"], "denied");
        }
        assert_eq!(request(&mut s, 1, action)["ok"], true);
        assert!(s.audio.is_none() && s.undo.is_empty());
    }

    #[test]
    fn manager_only_lifecycle_is_not_a_business_command() {
        let (_dir, mut s) = fixture();
        let control =
            json!({"op":"manage_session","session_id":"test","token":"private","action":"close"});
        let mut bad = control.clone();
        bad["token"] = json!("invalid");
        assert_eq!(request(&mut s, 1, bad)["code"], "denied");
        let tools = request(&mut s, 2, json!({"op":"describe"}));
        assert!(!tools.to_string().contains("manage_session"));
        assert_eq!(
            request(
                &mut s,
                2,
                json!({"op":"bind_session","session_id":"test","actor":"Agent"})
            )["ok"],
            true
        );
        let snapshot = request(&mut s, 2, json!({"op":"get"}));
        assert!(snapshot["result"].get("settings").is_none());
        assert_eq!(snapshot["result"]["session_id"], "test");
        assert_eq!(request(&mut s, 1, control.clone())["code"], "busy");
        s.disconnect(2);
        assert_eq!(request(&mut s, 1, control)["ok"], true);
        assert_eq!(
            request(
                &mut s,
                2,
                json!({"op":"bind_session","session_id":"test","actor":"Agent"})
            )["code"],
            "closing"
        );
    }

    fn open_managed_package(path: &Path, id: &str) -> Session {
        let path = path.canonicalize().unwrap();
        let lease = crate::project_lock::ProjectLock::acquire(&path).unwrap();
        let workspace = crate::package_workspace::Workspace::open(&path).unwrap();
        let mut s = Session::open(
            workspace.project().to_owned(),
            path.with_extension("settings.json"),
        );
        s.attach_project(
            path,
            lease,
            Some(workspace),
            Some((id.into(), "private".into())),
            54001,
        );
        s
    }

    #[test]
    fn managed_exit_protects_a_kept_draft_when_the_original_was_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Untitled.veltopack");
        files::write_package(&path, files::EMPTY, None, || Ok(())).unwrap();
        let mut s = open_managed_package(&path, "first");
        let pipe = s.simulated_desktop();
        pipe.send(Ok(DesktopReply::Connected(1))).unwrap();
        s.poll_editor_bindings();
        let edit = json!({"op":"set_tempo","revision":null,"tempo":123});
        let keep = json!({"op":"keep_draft","revision":null});
        assert_eq!(request(&mut s, 1, edit)["ok"], true);
        assert_eq!(request(&mut s, 1, keep.clone())["ok"], true);

        // An identical replacement cannot recover this unpinned draft.
        let original = path.with_extension("original");
        std::fs::rename(&path, &original).unwrap();
        std::fs::copy(&original, &path).unwrap();
        assert_eq!(request(&mut s, 1, keep)["code"], "conflict");
        drop(pipe);
        s.poll_editor_bindings();
        s.disconnect(1);
        assert!(s.package_dirty && !s.unshelved());
        assert!(!s.managed_exit());
        assert!(!s.undo.is_empty());
    }

    fn mcp(s: &mut Session, connection: u64, mut body: Value) -> Value {
        if body.get("revision") == Some(&Value::Null) {
            // Use the snapshot visible to this bound client, including its private edits.
            let snapshot = mcp(s, connection, json!({"op":"get"}));
            body["revision"] = json!(snapshot["result"]["revision"].as_u64().unwrap());
        }
        serde_json::from_str(&s.dispatch_socket(
            connection,
            serde_json::from_value(body).unwrap(),
            "mcp",
            None,
        ))
        .unwrap()
    }

    #[test]
    fn creator_claim_is_private_once_and_survives_a_package_reopen() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("New.veltopack");
        let created = Session::create_managed(&path).unwrap();
        assert!(Session::create_managed(&path).is_err());
        let mut s = open_managed_package(&path, "first");
        s.verify_creation(created, true).unwrap();
        let claim = json!({"op":"manage_session","session_id":"first","token":"private","action":"claim_owner"});
        let bind = json!({"op":"bind_session","session_id":"first","actor":"Creator"});
        assert_eq!(mcp(&mut s, 2, bind.clone())["code"], "busy");
        let claim_reply = request(&mut s, 1, claim.clone());
        let key = claim_reply["result"]["credential"].as_str().unwrap();
        assert_eq!(key.len(), 64);
        assert_eq!(request(&mut s, 1, claim)["code"], "denied");
        let endpoint = mcp(&mut s, 2, json!({"op":"describe"}));
        assert_eq!(endpoint["result"]["session_id"], "first");
        assert_eq!(
            endpoint["result"]["project"],
            json!(path.canonicalize().unwrap())
        );
        let mut resume = bind.clone();
        resume["credential"] = json!(key);
        let owner = mcp(&mut s, 2, resume.clone());
        assert_eq!(owner["result"]["role"], "owner");
        assert!(owner["result"].get("credential").is_none());
        let guest = mcp(&mut s, 3, bind);
        assert_eq!(guest["result"]["role"], "viewer");
        assert_ne!(owner["result"]["actor_id"], guest["result"]["actor_id"]);
        let edit = json!({"op":"transaction","revision":null,"edits":[
            {"op":"edit_track","action":"add","name":"New Track"},
            {"op":"edit_clip","action":"add","track":"track1","start":0,"bars":1},
            {"op":"edit_note","action":"add","track":"track1","clip":"clip1","start":0,"midi":64,"velocity":88,"length":1}
        ]});
        assert_eq!(mcp(&mut s, 3, edit.clone())["code"], "denied");
        let result = mcp(&mut s, 2, edit);
        assert_eq!(result["ok"], true, "{result}");
        let save = json!({"op":"save_package","revision":null});
        assert_eq!(mcp(&mut s, 3, save.clone())["code"], "denied");
        let saved = mcp(&mut s, 2, save);
        assert_eq!(saved["result"]["saved"], true, "{saved}");
        let doc = mcp(&mut s, 3, json!({"op":"get"}));
        assert_eq!(
            doc["result"]["document"]["file"],
            endpoint["result"]["project"]
        );
        let text = doc["result"]["document"]["source"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(text.contains("New Track"));
        assert!(!text.contains(key));
        assert!(!s.managed_row().unwrap().to_string().contains(key));
        drop(s);
        let mut s = open_managed_package(&path, "again");
        assert_eq!(text, s.doc.source);
        resume["session_id"] = json!("again");
        let rebound = mcp(&mut s, 4, resume);
        assert_eq!(rebound["result"]["actor_id"], owner["result"]["actor_id"]);
        assert_eq!(rebound["result"]["role"], "owner");
        assert_ne!(rebound["result"]["client_id"], owner["result"]["client_id"]);
    }

    #[test]
    fn moving_another_package_over_a_new_path_invalidates_the_creation_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("New.veltopack");
        let created = Session::create_managed(&path).unwrap();
        let moved = path.with_extension("old");
        std::fs::rename(&path, &moved).unwrap();
        std::fs::copy(&moved, &path).unwrap();
        let mut s = open_managed_package(&path, "first");
        assert!(s.verify_creation(created, true).is_err());
        assert!(
            s.control_managed("first", "private", "claim_owner")
                .is_err()
        );
    }
}

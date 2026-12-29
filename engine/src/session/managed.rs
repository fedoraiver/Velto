//! A managed engine owns exactly one project. A socket holds one temporary grant.
use super::*;
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(super) struct Managed {
    id: String,
    token: String,
    project: PathBuf,
    port: u16,
    idle_since: Instant,
    closing: Option<Instant>,
}

/// The worker never publishes into a private workspace. Keep the previous
/// project and index recoverable until the entire package has been replaced.
pub(super) struct PackageFreeze<'a> {
    path: &'a str,
    bytes: &'a [u8],
    bom: bool,
    index: crate::resource_pool::FreezeIndex,
}

impl<'a> PackageFreeze<'a> {
    pub(super) fn stage(
        session: &Session,
        output: Option<&'a crate::audio::wav::FreezeOutput>,
    ) -> Outcome<Option<Self>> {
        let Some(output) = output else {
            return Ok(None);
        };
        let crate::audio::wav::FreezeTarget::Package(bytes) = &output.target else {
            return Ok(None);
        };
        let source = &output.loaded.native;
        let bom = std::fs::metadata(&session.path).map_err(io_error)?.len()
            == session.doc.source.len() as u64 + 3;
        let index = session
            .resource_pool()?
            .retain_freeze(source, || session.verify_resource_source())
            .map_err(io_error)?;
        Ok(Some(Self {
            path: &source.path,
            bytes,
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
            session
                .workspace
                .as_mut()
                .ok_or_else(conflict)?
                .save_freeze(self.path, self.bytes, text, self.index.stamp())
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
        self.check_package_media_except(project, None)
    }

    pub(super) fn check_package_media_except(
        &self,
        project: &Project,
        new_freeze: Option<&str>,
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
        // History can retain a media path even when the user immediately undoes the edit.
        // The sole exception is the fresh ID of this engine-owned publication.
        if project.media.iter().any(|source| {
            Some(source.id.as_str()) != new_freeze
                && !workspace.contains_media(&source.path)
                && !self.package_links.contains(&source.path)
        }) {
            return Err(invalid(
                "Collect a direct copy into a folder before adding or changing media. Use relink_media_link to repair a linked file.",
            ));
        }
        Ok(())
    }

    pub(crate) fn create_managed(path: &Path) -> Result<(), String> {
        files::project_extension(path).map_err(|e| e.1)?;
        files::write_new(path, &identity::independent(files::EMPTY), None, || Ok(()))
            .map_err(|e| e.1)
    }

    pub(crate) fn attach_project(
        &mut self,
        path: PathBuf,
        lease: crate::project_lock::ProjectLock,
        workspace: Option<crate::package_workspace::Workspace>,
        credentials: Option<(String, String)>,
        port: u16,
    ) {
        self.lease = Some(lease);
        self.package_path = workspace.as_ref().map(|_| path.clone());
        self.workspace = workspace;
        self.refresh_links();
        self.restore_package_freezes();
        self.managed = credentials.map(|(id, token)| Managed {
            id,
            token,
            project: path,
            port,
            idle_since: Instant::now(),
            closing: None,
        });
    }

    pub(super) fn refresh_links(&mut self) {
        if self
            .workspace
            .as_ref()
            .is_some_and(|w| w.mode() == "symlink")
        {
            self.package_links = self.link_targets().unwrap_or_default();
            self.package_error = self.restore_media_links().err().map(|e| e.1);
        }
    }

    fn rollback_freeze_text(&self, proposed: &str, bom: bool) -> Outcome<()> {
        let mut temp = NamedTempFile::new_in(self.path.parent().unwrap()).map_err(io_error)?;
        if bom {
            temp.write_all(b"\xef\xbb\xbf").map_err(io_error)?;
        }
        temp.write_all(self.doc.source.as_bytes())
            .map_err(io_error)?;
        temp.as_file().sync_all().map_err(io_error)?;
        reload::replace(
            temp,
            &self.path,
            || {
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
        self.workspace.as_ref().map_or(Value::Null,|w|json!({"path":self.package_path,"media_mode":w.mode(),"dirty":self.package_dirty,"error":self.package_error,"links":self.package_links}))
    }

    pub(super) fn save_package(&mut self, revision: u64) -> Outcome<Value> {
        self.check(revision)?;
        self.verify_source()?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let workspace = self
            .workspace
            .as_mut()
            .ok_or_else(|| invalid("Open a package first."))?;
        workspace.save_force().map_err(|e| ("conflict", e))?;
        self.package_dirty = false;
        Ok(
            json!({"revision":revision,"path":self.package_path,"package":self.package_view(),"saved":true}),
        )
    }

    pub(super) fn managed_id(&self) -> Option<&str> {
        self.managed.as_ref().map(|m| m.id.as_str())
    }

    pub(crate) fn managed_row(&self) -> Option<Value> {
        let m = self.managed.as_ref()?;
        let participants = self.participants.len();
        let active = self.managed_busy().is_some() || self.package_dirty;
        Some(
            json!({"session_id":m.id,"project":m.project,"build":crate::model::build_info(),"port":m.port,"pid":std::process::id(),"desktop":self.managed_desktop_open(),"idle":!active && participants==0,"participants":participants,"active":active}),
        )
    }

    pub(crate) fn managed_exit(&mut self) -> bool {
        let Some(m) = self.managed.as_ref() else {
            return false;
        };
        // Give the requesting socket time to deliver its final response. No new work is admitted.
        if let Some(closing) = m.closing {
            return closing.elapsed() >= Duration::from_millis(200);
        }
        let elapsed = m.idle_since.elapsed();
        if self.participants.len() != 0 || self.managed_idle_blocked() || self.package_dirty {
            self.managed.as_mut().unwrap().idle_since = Instant::now();
            return false;
        }
        if elapsed < Duration::from_secs(300) || self.managed_busy().is_some() {
            return false;
        }
        if self.workspace.as_ref().is_some_and(|w| w.dirty()) {
            self.package_dirty = true;
            return false;
        }
        true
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
            "validate_package" => {
                self.workspace
                    .as_ref()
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
                    || self.package_dirty
                    || self.workspace.as_ref().is_some_and(|w| w.dirty())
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
        let bound = self.participant_actor(connection).is_some();
        match &command {
            ManageSession {
                session_id,
                token,
                action,
            } => return self.control_managed(session_id, token, action),
            BindSession { session_id, actor } if !desktop && !keyboard => {
                if session_id != &m.id {
                    return Err(("stale_session", "Select the intended session again.".into()));
                }
                let project = m.project.clone();
                let mut reply = self.bind_session(connection, session_id, actor)?;
                reply["project"] = json!(project);
                return Ok(reply);
            }
            ListParticipants {} if desktop || bound => return self.participants_view(&m.id),
            SetParticipant {
                actor_id,
                role,
                tracks,
            } if desktop => return self.set_participant(actor_id, role, tracks),
            FollowSelection { follow } if bound => {
                let reply = self.follow_selection(connection, *follow)?;
                self.set_participant_following(connection, *follow)?;
                return Ok(reply);
            }
            _ => {}
        }
        if desktop || (keyboard && matches!(command, MidiInput(_) | MidiRecording(_))) {
            return self.run_command(command, source);
        }
        if matches!(command, Describe {}) {
            let mut value = api::describe();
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
                            | "follow_selection"
                            | "propose_transaction"
                            | "preview_transaction"
                            | "merge_transaction"
                            | "transaction"
                            | "edit_note"
                            | "edit_track"
                            | "set_track"
                            | "set_parameter"
                    )
                )
            });
            return Ok(value);
        }
        self.check_participant(connection, &command)?;
        if !bound {
            return self.run_command(command, source);
        }
        let selected = matches!(command, Select { .. });
        let snapshot = matches!(command, Get {} | Sync { .. });
        self.actor_id = self
            .participant_actor(connection)
            .ok_or_else(denied)?
            .to_owned();
        let original = self.enter_client_context(connection);
        let result = self.run_command(command, source);
        self.leave_client_context(connection, original);
        self.actor_id = "local".into();
        if selected && result.is_ok() {
            self.set_participant_following(connection, false)?;
        }
        let mut result = result?;
        if snapshot {
            // Per-user preferences and script registrations are not part of a project grant.
            if let Some(row) = result.as_object_mut() {
                row.retain(|key, _| {
                    matches!(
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
    fn direct_verified_grants_and_author_review_preserve_scope_and_history() {
        let (_dir, mut s) = fixture();
        let pipe = s.simulated_desktop();
        pipe.send(Ok(DesktopReply::Connected(1))).unwrap();
        s.poll_editor_bindings();
        let bind = json!({"op":"bind_session","session_id":"test","actor":"Agent"});
        let actor = request(&mut s, 2, bind.clone())["result"]["actor_id"].clone();
        assert!(actor.is_string());
        let grant = json!({"op":"set_participant","actor_id":actor,"role":"write","tracks":["a"]});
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
                json!({"op":"set_participant","actor_id":actor,"role":"write","tracks":["b"]})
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
        assert_eq!(fresh["result"]["role"], "read");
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
}

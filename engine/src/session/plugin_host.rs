//! Session control only. Client labels can suppress prompts but cannot
//! approve code. No host command participates in a transaction or preview.
use super::{Outcome, Session, Value, actors::DESKTOP_ID, invalid, plugin_editor::EditorOrigin};
use crate::{
    api::{Command, PluginHostAction},
    plugin_state::resources::Store,
    plugins::host::SaveMode,
};

#[path = "plugin_host/signal.rs"]
mod signal;

#[cfg(all(test, windows, target_arch = "x86_64"))]
#[path = "plugin_host/state_tests.rs"]
mod state_tests;

fn denied() -> (&'static str, String) {
    (
        "denied",
        "The desktop is no longer authorized for this plugin request.".into(),
    )
}

// An inspection and a start are separate requests. These races are safe to
// recheck only before requesting permission or reserving a worker.
fn check_launch_slot(action: PluginHostAction, running: bool, catalog_busy: bool) -> Outcome<()> {
    if matches!(action, PluginHostAction::Start) && running {
        return Err(("busy", "Plugin instance already hosted".into()));
    }
    if catalog_busy {
        return Err(("busy", "A plug-in discovery job is already running".into()));
    }
    Ok(())
}

// A worker can report gestures without a window. Bind the entire chain to
// the grant that started it, including the interval before its first reply.
#[derive(Default)]
pub(super) struct NativeGrants {
    starting: Option<HostGrant>,
    running: Vec<(u64, HostGrant)>,
}

struct HostGrant {
    instance: String,
    desktop: Option<u64>,
    epoch: u64,
    editor: Option<EditorOrigin>,
}

impl HostGrant {
    fn current(&self, instance: &str, desktop: Option<u64>) -> bool {
        self.instance == instance && self.desktop.is_none_or(|owner| Some(owner) == desktop)
    }
}

impl NativeGrants {
    fn start_allowed(&self, current: Option<u64>) -> bool {
        current == Some(self.starting.as_ref().map_or(0, |grant| grant.epoch))
    }

    fn ready(&mut self, generation: u64, current: Option<u64>) -> Outcome<()> {
        let grant = self.starting.take().ok_or_else(denied)?;
        if Some(grant.epoch) != current {
            return Err(denied());
        }
        self.running.push((generation, grant));
        Ok(())
    }

    pub(super) fn allows(&self, generation: u64, epoch: Option<u64>) -> bool {
        epoch == Some(0)
            || self
                .running
                .iter()
                .any(|(id, grant)| *id == generation && Some(grant.epoch) == epoch)
    }

    fn launched(&self, instance: &str, generation: u64) -> Option<&HostGrant> {
        self.running.iter().find_map(|(id, grant)| {
            (*id == generation && grant.instance == instance).then_some(grant)
        })
    }

    pub(super) fn editor_origin(&self, instance: &str, generation: u64) -> Option<&EditorOrigin> {
        self.launched(instance, generation)?.editor.as_ref()
    }
}

fn desktop_owner<'a>(
    connection: Option<u64>,
    actor: impl FnOnce(u64) -> Option<&'a str>,
) -> Outcome<u64> {
    connection
        .filter(|&id| actor(id) == Some(DESKTOP_ID))
        .ok_or_else(denied)
}

impl Session {
    pub(super) fn plugin_trust_settings(&self) -> Option<&std::path::Path> {
        self.local_plugin_request.then(|| self.settings.path())
    }

    pub(super) fn check_native_desktop(&self, command: &Command) -> Outcome<()> {
        let connection = desktop_owner(self.desktop_connection, |id| self.participant_actor(id))?;
        self.check_participant(connection, command)
    }

    // Use the same global plugins + edit requirement as an explicit save.
    // No client label or ambient dispatch connection can authorize a callback.
    pub(super) fn native_write_epoch(
        &self,
        instance: &str,
        generation: Option<u64>,
    ) -> Outcome<u64> {
        let epoch = self.draft_epoch().ok_or_else(denied)?;
        if epoch != 0 {
            self.check_native_desktop(&Command::ControlPluginHost {
                revision: self.doc.revision,
                action: PluginHostAction::SaveState,
                instance: instance.into(),
                isolated: false,
                generation,
            })?;
        }
        Ok(epoch)
    }

    pub(super) fn check_native_save(&self, instance: &str, generation: u64) -> Outcome<()> {
        let epoch = self.native_write_epoch(instance, Some(generation))?;
        if !self.editors.grants.allows(generation, Some(epoch)) {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn host_status(&self) -> Value {
        let mut status = self.hosts.list(self.doc.revision);
        if let Some(project) = &self.doc.project {
            signal::annotate(&mut status, project, &self.state);
            crate::audio::annotate_track_load(&mut status, project, self.audio.as_ref());
        }
        let inactive:Vec<_>=self.doc.project.iter().flat_map(|p|p.plugin_devices())
            .filter(|(_,_,_,d)|!d.bypassed && !self.hosts.running(&d.instance_id))
            .map(|(track,_,_,d)|serde_json::json!({"instance":d.instance_id,"track":track.id,"format":d.format,
                "diagnostic":"No active plugin worker. This device and its automation are not processing."}))
            .collect();
        status["inactive"] = Value::Array(inactive);
        status
    }

    pub(super) fn control_plugin_host(
        &mut self,
        client: &str,
        revision: u64,
        action: PluginHostAction,
        instance: &str,
        isolated: bool,
        generation: Option<u64>,
    ) -> Outcome<Value> {
        if !matches!(client, "gui" | "cli") {
            return Err((
                "denied",
                "Use a local GUI or CLI to request plugin execution".into(),
            ));
        }
        self.check(revision)?;
        match action {
            PluginHostAction::SaveState => {
                let generation = generation.filter(|_| !isolated).ok_or_else(|| {
                    invalid("Save state requires the current generation without isolation")
                })?;
                self.save_host_state(instance, generation, SaveMode::Manual)?;
            }
            PluginHostAction::Stop => {
                let stopped = self.hosts.stop(instance, generation).map_err(invalid)?;
                self.update_audio();
                if !stopped {
                    return Err(("busy", "Waiting for the plugin worker to exit".into()));
                }
            }
            PluginHostAction::Start | PluginHostAction::Restart => {
                let trusted_desktop = client == "gui" && self.trusted_desktop();
                match action {
                    PluginHostAction::Restart if generation.is_none() || isolated => {
                        return Err(invalid(
                            "Restart requires the failed generation and its original group",
                        ));
                    }
                    PluginHostAction::Start if generation.is_some() => {
                        return Err(invalid("Use restart for a failed plugin generation"));
                    }
                    _ => {}
                }
                if self.doc.error.is_some() {
                    return Err(invalid("Fix the project before starting a plugin host"));
                }
                if self.hosts.stopping(instance) {
                    return Err(("busy", "Waiting for the plugin worker to exit".into()));
                }
                if self.hosts.busy() {
                    return Err(("busy", "A plugin start is already pending".into()));
                }
                let epoch = self.native_write_epoch(instance, generation)?;
                self.verify_source()?;
                check_launch_slot(action, self.hosts.running(instance), self.discovery.busy())?;
                let editor = if trusted_desktop
                    && self.connection == self.desktop_connection
                    && epoch != 0
                {
                    self.editor_origin(instance)?
                } else {
                    None
                };
                let project = self
                    .doc
                    .project
                    .as_ref()
                    .ok_or_else(|| invalid("No valid project"))?;
                let settings = self.plugin_trust_settings().map(std::path::Path::to_owned);
                self.hosts
                    .request(
                        revision,
                        project,
                        &self.plugins.index,
                        &self.discovery,
                        instance,
                        isolated,
                        generation,
                        self.settings.language(),
                        trusted_desktop,
                        settings.as_deref(),
                    )
                    .map_err(|e| ("denied", e))?;
                self.editors.grants.starting = Some(HostGrant {
                    desktop: trusted_desktop.then_some(self.connection).flatten(),
                    instance: instance.into(),
                    epoch,
                    editor,
                });
            }
        }
        let mut result = self.host_status();
        if matches!(action, PluginHostAction::Start | PluginHostAction::Restart) {
            self.watch_plugin_host(instance, &mut result);
        }
        Ok(result)
    }

    pub(super) fn save_host_state(
        &mut self,
        instance: &str,
        generation: u64,
        mode: SaveMode,
    ) -> Outcome<()> {
        let result = self.capture_host_state(instance, generation, mode);
        if mode != SaveMode::Manual || result.is_ok() {
            self.hosts.report_auto_save(
                instance,
                generation,
                result.as_ref().err().map(|(_, e)| e.clone()),
            );
        }
        result
    }

    fn capture_host_state(
        &mut self,
        instance: &str,
        generation: u64,
        mode: SaveMode,
    ) -> Outcome<()> {
        if mode != SaveMode::Manual {
            self.check_native_save(instance, generation)?;
        }
        self.verify_source()?;
        let project = self
            .doc
            .project
            .as_ref()
            .filter(|_| self.doc.error.is_none())
            .ok_or_else(|| invalid("Fix the project before saving plugin state"))?;
        let active = self.hosts.contains(instance, generation);
        let c =
            match self
                .hosts
                .capture_state(project, &self.plugins.index, instance, generation, mode)
            {
                Ok(Some(c)) => c,
                Ok(None) => return self.verify_unchanged_plugin_state(instance),
                Err(e) => {
                    if active && !self.hosts.contains(instance, generation) {
                        self.update_audio();
                    }
                    return Err(invalid(e));
                }
            };
        let result = self.commit_host_gesture(&c.instance, &c.reference, c.state);
        self.finish_host_capture(&c.instance, generation, &result);
        result
    }

    fn finish_host_capture(&mut self, instance: &str, generation: u64, result: &Outcome<()>) {
        if result.is_err() {
            self.hosts.cancel_capture(&self.plugins.index);
        } else {
            // A duplicate manual save verifies the source without replacing
            // it. All other successful writes already confirmed before install.
            self.hosts.confirm_capture(&self.plugins.index);
        }
        if !self.hosts.contains(instance, generation) {
            self.update_audio();
        }
    }

    // This is an advisory probe, never a release permit. In particular, a
    // positive reply does not survive an intervening native controller edit.
    pub(super) fn check_plugin_exit(&mut self, revision: u64) -> Outcome<Value> {
        if !self.private_view()
            || !self.trusted_desktop()
            || self.connection.is_none()
            || self.connection != self.desktop_connection
        {
            return Err(denied());
        }
        self.check(revision)?;
        let other_clients = self.participants.len() != 0;
        let (blocker_kind, blocker) = if other_clients {
            None
        } else {
            self.probe_last_client().err()
        }
        .unzip();
        Ok(serde_json::json!({
            "revision":revision, "other_clients":other_clients,
            "blocker":blocker, "blocker_kind":blocker_kind
        }))
    }

    fn probe_last_client(&mut self) -> Outcome<()> {
        if let Some(reason) = self.last_client_blocker() {
            return Err(("work", reason.into()));
        } else if !self.hosts.needs_idle_check() {
            return Ok(());
        }
        if self
            .check_native_desktop(&Command::ListPluginHosts {})
            .is_err()
        {
            return Err((
                "verification",
                "Plugin access is required to verify the running instances.".into(),
            ));
        }
        self.verify_exit_source().map_err(|e| ("verification", e))?;
        let project = self
            .doc
            .project
            .as_ref()
            .ok_or_else(|| ("verification", "Plugin project unavailable.".into()))?;
        self.hosts
            .verify_idle_references(project, &self.plugins.index, &Store::beside(&self.path))
            .and_then(|()| self.hosts.check_idle_state())
            .map_err(|e| ("plugin_state", e))?;
        // A worker that has stopped cannot mask another group's unsaved state.
        if let Some(reason) = self.hosts.pending_exit_reason() {
            return Err(("work", reason));
        }
        Ok(())
    }

    fn verify_exit_source(&self) -> Result<(), String> {
        if self.doc.error.is_some()
            || self.verify_source().is_err()
            || self
                .shared_workspace()
                .is_some_and(|w| w.verify_original().is_err())
        {
            return Err(
                "The project changed. Verify the project before releasing the plugins.".into(),
            );
        }
        Ok(())
    }

    /// Only after the managed owner has ruled out clients and unshelved work.
    /// Always recheck the current state, including failed groups without workers.
    pub(super) fn release_idle_hosts(&mut self) -> bool {
        if self.ara.blocker().is_some()
            || self.hosts.idle_release_busy()
            || self.editor_request_pending()
            || self.realtime_processing()
            || self.ports.has_pending_input()
            || self.audio.as_mut().is_some_and(|audio| audio.draining())
        {
            return false;
        }
        if !self.hosts.needs_idle_check() {
            return true;
        }
        if self.verify_exit_source().is_err() {
            return false;
        }
        if self.hosts.has_live_groups() {
            self.release_idle_output();
        }
        let Some(project) = self.doc.project.as_ref() else {
            return false;
        };
        self.hosts
            .release_idle(project, &self.plugins.index, &Store::beside(&self.path))
    }

    pub(super) fn poll_hosts(&mut self) {
        let Some(project) = &self.doc.project else {
            return;
        };
        if self.hosts.decided() {
            let rate = self
                .audio
                .as_ref()
                .map(|a| a.sample_rate())
                .or(self.state.devices.settings.sample_rate)
                .unwrap_or(48000);
            // Re-read the source and current grant on both sides of checkout.
            let mut hosts = std::mem::take(&mut self.hosts);
            hosts.launch(
                |revision, instance| {
                    let grants = &self.editors.grants;
                    self.check(revision).is_ok()
                        && self.doc.error.is_none()
                        && grants
                            .starting
                            .as_ref()
                            .is_some_and(|g| g.current(instance, self.desktop_connection))
                        && grants.start_allowed(self.native_write_epoch(instance, None).ok())
                        && self.verify_source().is_ok()
                },
                project,
                &self.plugins.index,
                &self.discovery,
                rate,
                Store::beside(&self.path),
            );
            self.hosts = hosts;
        }
        let changed = self.hosts.poll(project);
        self.editors
            .grants
            .running
            .retain(|(generation, grant)| self.hosts.contains(&grant.instance, *generation));
        if let Some(grant) = &self.editors.grants.starting
            && !self.hosts.busy()
        {
            if let Some(generation) = self.hosts.running_generation(&grant.instance) {
                let current = grant
                    .current(&grant.instance, self.desktop_connection)
                    .then(|| {
                        self.native_write_epoch(&grant.instance, Some(generation))
                            .ok()
                    })
                    .flatten();
                if let Err((_, reason)) = self.editors.grants.ready(generation, current) {
                    self.hosts
                        .retire_state(generation, &self.plugins.index, reason);
                }
            } else {
                self.editors.grants.starting = None;
            }
        }
        if changed {
            self.refresh();
            self.update_audio()
        }
        while let Some((generation, capture)) = self
            .doc
            .project
            .as_ref()
            .and_then(|p| self.hosts.take_gesture(p, &self.plugins.index))
        {
            match capture {
                Err(reason) => {
                    self.hosts
                        .retire_state(generation, &self.plugins.index, reason);
                    self.update_audio();
                }
                Ok(c) => {
                    let result = self
                        .check_native_save(&c.instance, generation)
                        .and_then(|()| {
                            self.commit_host_gesture(&c.instance, &c.reference, c.state)
                        });
                    self.finish_host_capture(&c.instance, generation, &result);
                    self.hosts.report_auto_save(
                        &c.instance,
                        generation,
                        result.err().map(|(_, reason)| reason),
                    );
                }
            }
        }
        // Consume each observed focus loss once, after notified gestures.
        // An error is reported on the instance or the retired host group.
        while let Some((instance, generation)) = self.hosts.take_editor_blur() {
            let _ = self.save_host_state(&instance, generation, SaveMode::FocusLoss);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{api::Command, session::Session};
    use serde_json::{Value, json};

    fn starting(instance: &str, epoch: u64) -> super::HostGrant {
        super::HostGrant {
            desktop: None,
            instance: instance.into(),
            epoch,
            editor: None,
        }
    }

    #[test]
    fn launch_contention_is_busy_before_requesting_approval() {
        use crate::api::PluginHostAction::{Restart, Start};

        for action in [Start, Restart] {
            assert_eq!(
                super::check_launch_slot(action, false, true).unwrap_err().0,
                "busy"
            );
            assert!(super::check_launch_slot(action, false, false).is_ok());
        }
        assert_eq!(
            super::check_launch_slot(Start, true, false).unwrap_err(),
            ("busy", "Plugin instance already hosted".into())
        );
        // Restart still needs the original generation and checkpoint checks.
        assert!(super::check_launch_slot(Restart, true, false).is_ok());
    }

    #[test]
    fn prewarm_checkout_binds_the_starting_socket_even_without_a_managed_epoch() {
        let mut grant = starting("fx", 0);
        assert!(grant.current("fx", None));
        grant.desktop = Some(7);
        assert!(grant.current("fx", Some(7)));
        assert!(!grant.current("other", Some(7)));
        assert!(!grant.current("fx", None));
        assert!(!grant.current("fx", Some(8)));
    }

    #[test]
    fn editor_reconnect_never_borrows_a_group_or_parallel_instance_grant() {
        let mut grants = super::NativeGrants::default();
        grants.starting = Some(starting("fx", 7));
        grants.ready(12, Some(7)).unwrap();
        assert!(grants.launched("fx", 12).is_some());
        assert!(grants.launched("second", 12).is_none());
        assert!(grants.launched("fx", 13).is_none());
        assert!(grants.editor_origin("fx", 12).is_none(), "No child proof");
        grants.starting = Some(starting("other", 8));
        grants.ready(13, Some(8)).unwrap();
        assert!(grants.launched("other", 13).is_some());
        assert!(grants.launched("other", 12).is_none());
        assert!(grants.launched("fx", 13).is_none());
        assert!(!grants.allows(12, Some(8)));
        assert!(grants.allows(13, Some(8)));
    }

    #[test]
    fn native_callback_requires_the_registered_desktop_socket() {
        let lookup = |id| match id {
            17 => Some("desktop"),
            23 => Some("another-actor"),
            _ => None,
        };
        assert_eq!(super::desktop_owner(Some(17), lookup), Ok(17));
        for socket in [None, Some(23), Some(42)] {
            assert_eq!(
                super::desktop_owner(socket, lookup).unwrap_err().0,
                "denied"
            );
        }
    }

    #[test]
    fn native_callback_rejects_expired_launch_and_late_ready_messages() {
        for current in [None, Some(9)] {
            let mut grants = super::NativeGrants {
                starting: Some(starting("fx", 7)),
                ..Default::default()
            };
            assert!(grants.start_allowed(Some(7)));
            assert!(!grants.start_allowed(current));
            assert!(grants.ready(12, current).is_err());
            assert!(grants.ready(12, Some(7)).is_err());
            assert!(!grants.allows(12, current));
            assert!(!grants.allows(12, Some(7)));
        }
    }

    #[test]
    fn native_callback_cannot_reuse_a_worker_after_reauthorization() {
        let mut grants = super::NativeGrants::default();
        assert!(grants.start_allowed(Some(0)));
        assert!(grants.allows(12, Some(0)));
        assert!(!grants.start_allowed(Some(7)));
        grants.starting = Some(starting("fx", 7));
        grants.ready(12, Some(7)).unwrap();
        assert!(grants.allows(12, Some(7)));
        assert!(!grants.allows(12, None));
        grants.starting = Some(starting("other", 9));
        grants.ready(13, Some(9)).unwrap();
        assert!(grants.allows(13, Some(9)));
        assert!(!grants.allows(12, Some(9)));
        assert!(!grants.allows(13, Some(7)));
    }

    #[test]
    fn host_operations_reject_implicit_approval_and_leave_history_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.velto");
        std::fs::write(&path,"velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\nend\nfinish").unwrap();
        let mut session = Session::open(path, dir.path().join("settings.json"));
        let revision = session.doc.revision;
        let call = |source: &'static str, session: &mut Session, v: Value| {
            let c: Command = serde_json::from_value(v).unwrap();
            serde_json::from_str::<Value>(&session.dispatch_from(1, c, source)).unwrap()
        };
        let request = json!({"op":"control_plugin_host","action":"start","revision":revision,"instance":"fx"});
        let mut restart = json!({"op":"control_plugin_host","action":"restart","revision":revision,"instance":"fx"});
        assert_eq!(
            call("gui", &mut session, restart.clone())["code"],
            "invalid"
        );
        restart["generation"] = json!(7);
        for source in ["mcp", "client", "script"] {
            assert_eq!(
                call(source, &mut session, restart.clone())["code"],
                "denied"
            );
            assert_eq!(
                call(source, &mut session, request.clone())["code"],
                "denied"
            );
        }
        restart["isolated"] = json!(true);
        assert_eq!(call("cli", &mut session, restart)["code"], "invalid");
        for field in ["approved", "trusted_desktop"] {
            let mut forged = request.clone();
            forged[field] = json!(true);
            assert!(serde_json::from_value::<Command>(forged).is_err());
        }
        let mut stale = request.clone();
        stale["revision"] = json!(revision - 1);
        assert_eq!(call("cli", &mut session, stale)["code"], "conflict");
        assert_eq!(call("gui", &mut session, request)["ok"], false);
        let list = call("mcp", &mut session, json!({"op":"list_plugin_hosts"}));
        assert_eq!(list["result"]["hosts"], json!([]));
        assert_eq!(list["result"]["busy"], false);
        assert_eq!(session.doc.revision, revision);
        assert!(session.undo.is_empty());
    }
}

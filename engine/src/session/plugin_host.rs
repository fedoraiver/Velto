//! Session control only. Client labels can suppress prompts but cannot
//! approve code. No host command participates in a transaction or preview.
use super::{Outcome, Session, Value, invalid};
use crate::{api::PluginHostAction, plugin_state::resources::Store, plugins::host::SaveMode};

#[path = "plugin_host/signal.rs"]
mod signal;

#[cfg(all(test, windows, target_arch = "x86_64"))]
#[path = "plugin_host/state_tests.rs"]
mod state_tests;

impl Session {
    pub(super) fn host_status(&self) -> Value {
        let mut status = self.hosts.list(self.doc.revision);
        if let Some(project) = &self.doc.project {
            signal::annotate(&mut status, project, &self.state);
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
                self.hosts.stop(instance, generation).map_err(invalid)?;
                self.update_audio();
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
                if self.hosts.busy() {
                    return Err(("busy", "A plugin start is already pending".into()));
                }
                self.verify_source()?;
                let project = self
                    .doc
                    .project
                    .as_ref()
                    .ok_or_else(|| invalid("No valid project"))?;
                self.hosts
                    .request(
                        revision,
                        project,
                        &self.plugins.index,
                        &self.discovery,
                        instance,
                        isolated,
                        generation,
                        &Store::beside(&self.path),
                        self.settings.language(),
                        trusted_desktop,
                    )
                    .map_err(|e| ("denied", e))?;
            }
        }
        Ok(self.host_status())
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
                Ok(None) => return self.verify_source(),
                Err(e) => {
                    if active && !self.hosts.contains(instance, generation) {
                        self.update_audio();
                    }
                    return Err(invalid(e));
                }
            };
        if let Err(error) = self.commit_host_gesture(&c.instance, &c.reference, c.state) {
            self.hosts
                .retire_states(&[generation], &self.plugins.index, error.1.clone());
            self.update_audio();
            return Err(error);
        }
        Ok(())
    }

    pub(super) fn poll_hosts(&mut self) {
        let Some(project) = &self.doc.project else {
            return;
        };
        if self.hosts.decided() {
            let valid = self.doc.error.is_none() && self.verify_source().is_ok();
            let rate = self
                .audio
                .as_ref()
                .map(|a| a.sample_rate())
                .or(self.state.devices.settings.sample_rate)
                .unwrap_or(48000);
            self.hosts.launch(
                valid,
                project,
                &self.plugins.index,
                &self.discovery,
                rate,
                Store::beside(&self.path),
            );
        }
        if self.hosts.poll(project) {
            self.refresh();
            self.update_audio()
        }
        while let Some((generation, capture)) = self
            .doc
            .project
            .as_ref()
            .and_then(|p| self.hosts.take_gesture(p, &self.plugins.index))
        {
            let result = capture
                .map_err(invalid)
                .and_then(|c| self.commit_host_gesture(&c.instance, &c.reference, c.state));
            if let Err((_, reason)) = result {
                self.hosts
                    .retire_states(&[generation], &self.plugins.index, reason);
                self.update_audio();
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

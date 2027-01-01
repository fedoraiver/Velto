//! The desktop serializes launches. Keep only its latest observation and
//! discard it on replacement. Missing a hint only costs a status poll.
use super::{Editors, Session, Ticket, Value, json};
use std::time::{Duration, Instant};
use velto_protocol::editor_surface::EditorMetrics;
use velto_protocol::plugins::PLUGIN_LOAD_TIMEOUT;

#[cfg(test)]
#[path = "events/tests.rs"]
mod tests;

#[derive(Default)]
pub(super) struct Events {
    serial: u64,
    current: Option<Watch>,
}

struct Watch {
    connection: u64,
    project_id: String,
    epoch: u64,
    revision: u64,
    instance: String,
    generation: Option<u64>,
    ticket: Option<Ticket>,
    sent_window: bool,
    pending: Option<Change>,
    expires: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Host(u64),
    Window,
    Measured,
}

impl Watch {
    fn current(&self, editors: &Editors, owner: Option<u64>, revision: u64, now: Instant) -> bool {
        if owner != Some(self.connection) || self.revision != revision || now >= self.expires {
            return false;
        }
        self.ticket.is_none_or(|ticket| {
            editors.launches.iter().any(|launch| {
                launch.desktop
                    && !launch.cancelled
                    && launch.ticket == ticket
                    && launch.instance == self.instance
                    && Some(launch.generation) == self.generation
            })
        })
    }

    fn observe_window(&mut self, metrics: Option<EditorMetrics>, placing: bool) {
        self.pending = if !placing && metrics.is_some_and(|m| m.is_valid()) {
            Some(Change::Measured)
        } else {
            (!self.sent_window).then_some(Change::Window)
        };
    }

    fn take(&mut self, serial: u64) -> Option<Value> {
        let (generation, phases): (_, &[&str]) = match self.pending.take()? {
            Change::Host(generation) => (generation, &["host_ready"]),
            Change::Window => {
                self.sent_window = true;
                (self.generation?, &["window_created"])
            }
            Change::Measured if self.sent_window => (self.generation?, &["client_measured"]),
            Change::Measured => (self.generation?, &["window_created", "client_measured"]),
        };
        let mut event = json!({
            "watch": serial, "project_id": self.project_id, "revision": self.revision,
            "instance": self.instance, "generation": generation,
            "embed_ticket": self.ticket.filter(|t| !t.external).map(|t| t.id), "phases": phases
        });
        if let Some(ticket) = self.ticket.filter(|t| t.external) {
            event["external_ticket"] = json!(ticket.id);
        }
        Some(event)
    }
}

impl Session {
    pub(in crate::session) fn watch_plugin_host(&mut self, instance: &str, result: &mut Value) {
        if result["busy"] == true {
            self.watch_launch(instance, None, None, result);
        }
    }

    pub(super) fn watch_plugin_editor(
        &mut self,
        instance: &str,
        generation: u64,
        ticket: Option<Ticket>,
        result: &mut Value,
    ) {
        self.watch_launch(instance, Some(generation), ticket, result);
    }

    fn watch_launch(
        &mut self,
        instance: &str,
        generation: Option<u64>,
        ticket: Option<Ticket>,
        result: &mut Value,
    ) {
        let Some(connection) = self.connection else {
            return;
        };
        if !self.trusted_desktop() || self.desktop_connection != Some(connection) {
            return;
        }
        let (Some(project), Some(epoch)) = (&self.doc.project, self.draft_epoch()) else {
            return;
        };
        let events = &mut self.editors.events;
        events.serial += 1;
        events.current = Some(Watch {
            connection,
            project_id: project.id.clone(),
            epoch,
            revision: self.doc.revision,
            instance: instance.to_owned(),
            generation,
            ticket,
            sent_window: false,
            pending: None,
            expires: Instant::now() + PLUGIN_LOAD_TIMEOUT + Duration::from_secs(10),
        });
        // This number correlates the successful reply and private sync only.
        // No command accepts it as a grant, an embed ticket or a generation.
        result["editor_watch"] = json!(events.serial);
    }

    // Latch milestones on the control thread, after final grant checks.
    // The socket only drains the coalesced changes on its next trusted sync.
    pub(super) fn publish_plugin_editor_events(&mut self) {
        let Some(mut watch) = self.editors.events.current.take() else {
            return;
        };
        if self.watch_current(&watch) && self.observe_plugin_editor(&mut watch) {
            self.editors.events.current = Some(watch);
        }
    }

    fn watch_current(&self, watch: &Watch) -> bool {
        self.doc.error.is_none()
            && self
                .doc
                .project
                .as_ref()
                .is_some_and(|p| p.id == watch.project_id)
            && self.draft_epoch() == Some(watch.epoch)
            && (self.managed.is_none()
                || self
                    .check_participant(watch.connection, &crate::api::Command::ListPluginEditors {})
                    .is_ok())
            && watch.current(
                &self.editors,
                self.desktop_connection,
                self.doc.revision,
                Instant::now(),
            )
    }

    fn observe_plugin_editor(&self, watch: &mut Watch) -> bool {
        let Some(generation) = watch.generation else {
            if let Some(Change::Host(generation)) = watch.pending {
                return self.hosts.contains(&watch.instance, generation);
            }
            if self.hosts.busy() {
                return true;
            }
            watch.pending = self
                .hosts
                .running_generation(&watch.instance)
                .map(Change::Host);
            return watch.pending.is_some();
        };
        let same = |target: &super::Target| {
            target.instance == watch.instance && target.generation == generation
        };
        if let Some(p) = self.editors.pending.as_ref().filter(|p| same(&p.target)) {
            return !p.cancelled;
        }
        if let Some(o) = self.editors.opening.as_ref().filter(|o| same(&o.target)) {
            return !o.cancelled;
        }
        let Some(row) = self.hosts.editor_views().find(|row| {
            row.instance == watch.instance
                && row.generation == generation
                && row.supported
                && row.open
        }) else {
            return false;
        };
        watch.observe_window(row.metrics, row.placement_pending);
        true
    }

    pub(in crate::session) fn take_plugin_editor_events(
        &mut self,
        connection: u64,
    ) -> Option<Value> {
        let mut watch = self.editors.events.current.take()?;
        if watch.connection != connection || !self.watch_current(&watch) {
            return None;
        }
        let more = watch.pending.is_none()
            || (watch.pending == Some(Change::Window) && watch.ticket.is_some_and(|t| !t.external));
        let event = watch.take(self.editors.events.serial);
        if more {
            self.editors.events.current = Some(watch);
        }
        event
    }
}

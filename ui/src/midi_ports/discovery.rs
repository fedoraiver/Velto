//! Serialize picker requests and automatic discovery on the existing socket.
//! Only a fresh sync may authorize the next step, including a follow-up save.
use super::{Direction, MidiPort, MidiPorts, Ports, Project, Value, json};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};
use velto_protocol::midi_ports::RememberedInput;

#[cfg(test)]
mod tests;

const INTERVAL: Duration = Duration::from_secs(3);

// A generic MIDI name can also describe a virtual cable or a control surface.
// Match only known performance endpoints on first use. Once the user chooses
// an input explicitly, its exact, unique name takes precedence.
pub(super) fn performance_input(port: &MidiPort) -> bool {
    if port.direction != Direction::Input {
        return false;
    }
    let name = port.name.trim().to_ascii_lowercase();
    let model = name.strip_prefix("arturia ").unwrap_or(&name);
    let words: Vec<_> = model.split_whitespace().collect();
    matches!(
        words.as_slice(),
        [
            "kl" | "keylab",
            "essential",
            "49" | "61" | "88",
            "mk3",
            "midi"
        ] | ["usb", "midi", "keyboard"]
            | ["midi", "keyboard"]
    )
}

pub(super) fn unique(catalog: &MidiPorts, port: &MidiPort) -> bool {
    port.direction == Direction::Input
        && !port.name.trim().is_empty()
        && catalog
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Input && p.name == port.name)
            .count()
            == 1
}

pub(super) fn saved<'a>(catalog: &'a MidiPorts, port: &MidiPort) -> Option<&'a RememberedInput> {
    if !catalog.desktop || !unique(catalog, port) {
        return None;
    }
    catalog.remembered.iter().find(|row| row.name == port.name)
}

pub(super) fn remember(port: &MidiPort, targets: &[String], reconnect: bool) -> Value {
    json!({"op":"remember_midi_input", "port":port.id, "targets":targets, "reconnect":reconnect})
}

#[derive(Default)]
pub(super) struct Discovery {
    queued: Option<Value>,
    pending: Option<Value>,
    after_success: Option<Value>,
    awaiting_sync: bool,
    pub(super) scan_error: Option<String>,
    next_scan: Option<Instant>,
    attempted: BTreeSet<String>,
    paused: BTreeSet<String>,
}

impl Discovery {
    pub(super) fn update(&mut self, old: &MidiPorts, new: &MidiPorts) {
        self.awaiting_sync = false;
        if !new.desktop || !new.enabled {
            *self = Self::default();
            return;
        }
        if !old.auto_connect && new.auto_connect {
            self.next_scan = None;
            self.attempted.clear();
        }
        self.attempted
            .retain(|id| new.ports.iter().any(|p| &p.id == id && !p.connected));
    }

    fn candidate(&self, catalog: &MidiPorts, project: &Project) -> Option<Value> {
        let first = catalog.remembered.is_empty();
        if first
            && (catalog
                .ports
                .iter()
                .any(|p| p.direction == Direction::Input && p.connected)
                || catalog
                    .ports
                    .iter()
                    .filter(|p| performance_input(p))
                    .count()
                    != 1)
        {
            return None;
        }
        for port in &catalog.ports {
            if port.direction != Direction::Input
                || port.connected
                || self.attempted.contains(&port.id)
                || self.paused.contains(&port.name)
            {
                continue;
            }
            let targets = if first && performance_input(port) {
                vec!["selected_track".to_owned()]
            } else if let Some(row) = saved(catalog, port).filter(|r| r.reconnect) {
                // A partial route or a substituted track can play the wrong instrument.
                if !row.targets.iter().all(|target| {
                    target == "selected_track"
                        || project.tracks.iter().any(|t| &t.id == target)
                        || catalog.ports.iter().any(|p| {
                            p.direction == Direction::Output && p.connected && &p.id == target
                        })
                }) {
                    continue;
                }
                row.targets.clone()
            } else {
                continue;
            };
            return Some(
                json!({"op":"connect_midi_port","automatic":true,"port":port.id,"targets":targets}),
            );
        }
        None
    }
}

impl Ports {
    pub fn picker(&mut self, ui: &mut egui::Ui, project: Option<&Project>, zh: bool) {
        let busy = self.discovery.pending.is_some()
            || self.discovery.queued.is_some()
            || self.discovery.awaiting_sync;
        if let Some(cmd) = ui
            .add_enabled_ui(!busy, |ui| self.draw(ui, project, zh))
            .inner
        {
            self.discovery.queued = Some(cmd);
        }
    }

    pub fn saving(&self) -> bool {
        self.discovery
            .pending
            .as_ref()
            .is_some_and(|cmd| cmd["op"] == "remember_midi_input")
            || self.discovery.awaiting_sync
    }

    fn follow_up(&self, cmd: &Value) -> Option<Value> {
        if !self.catalog.desktop {
            return None;
        }
        let port = self.catalog.ports.iter().find(|p| cmd["port"] == p.id)?;
        if !unique(&self.catalog, port) {
            return None;
        }
        let row = saved(&self.catalog, port);
        match cmd["op"].as_str()? {
            "disconnect_midi_port" => Some(remember(
                port,
                row.map_or(&port.targets, |r| &r.targets),
                false,
            )),
            "connect_midi_port" => {
                if row.is_some_and(|r| cmd["targets"] == json!(r.targets)) {
                    return None;
                }
                Some(json!({"op":"remember_midi_input","port":port.id,
                    "targets":cmd["targets"], "reconnect":row.is_none_or(|r| r.reconnect)}))
            }
            _ => None,
        }
    }

    pub fn poll(
        &mut self,
        now: Instant,
        project: Option<&Project>,
        settings_busy: bool,
        send: impl FnOnce(Value) -> bool,
    ) {
        let d = &self.discovery;
        if !self.catalog.enabled || d.pending.is_some() || d.awaiting_sync {
            return;
        }
        let cmd = if let Some(cmd) = &d.queued {
            if cmd["op"] == "remember_midi_input" && settings_busy {
                return;
            }
            cmd.clone()
        } else if !self.catalog.desktop || !self.catalog.auto_connect {
            return;
        } else if !self.catalog.ports.iter().any(|p| p.connected)
            && d.next_scan.is_none_or(|deadline| now >= deadline)
        {
            // With an open port the engine already monitors hot-plug changes.
            json!({"op":"list_midi_ports"})
        } else if self.scanned || self.catalog.ports.iter().any(|p| p.connected) {
            let Some(cmd) = project.and_then(|project| d.candidate(&self.catalog, project)) else {
                return;
            };
            cmd
        } else {
            return;
        };
        if !send(cmd.clone()) {
            return;
        }
        let after = self.follow_up(&cmd);
        let d = &mut self.discovery;
        if cmd["op"] == "list_midi_ports" {
            if d.queued.is_some() {
                d.attempted.clear();
            }
            d.next_scan = Some(now + INTERVAL);
        }
        if cmd["op"] == "connect_midi_port"
            && let Some(id) = cmd["port"].as_str()
        {
            d.attempted.insert(id.into());
        }
        d.queued = None;
        d.after_success = after;
        d.pending = Some(cmd);
    }

    pub fn port_reply(&mut self, reply: Value) {
        let d = &mut self.discovery;
        let Some(cmd) = d.pending.take() else { return };
        d.awaiting_sync = true;
        let ok = reply["ok"] == true;
        let scan = cmd["op"] == "list_midi_ports";
        if scan {
            self.scanned = ok;
            d.scan_error = reply["error"].as_str().map(str::to_owned);
        } else {
            self.error = reply["error"].as_str().map(str::to_owned);
        }
        let after = d.after_success.take();
        if let Some(port) = self.catalog.ports.iter().find(|p| cmd["port"] == p.id) {
            if (ok && cmd["op"] == "disconnect_midi_port") || cmd["reconnect"] == false {
                d.paused.insert(port.name.clone());
            } else if ok && cmd["reconnect"] == true {
                d.paused.remove(&port.name);
                d.attempted.remove(&port.id);
            }
        }
        if ok {
            d.queued = after;
        }
    }
}

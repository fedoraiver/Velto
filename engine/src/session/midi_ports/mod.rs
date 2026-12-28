//! Only process startup supplies the allowlist. WebSocket metadata, project
//! contents, settings and action arguments have no path to change it.
mod backend;
mod events;
pub(super) use events::raw_message;
mod output;
#[cfg(test)]
mod tests;

use super::{Outcome, Session, Value, invalid, json};
use crate::model::{
    live::{MidiInput, valid_targets},
    midi_ports::{Direction, MidiPort, MidiPortEvent, MidiPorts},
};
use backend::{Backend, Native};
use output::Output;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};

// Network connection IDs start at 1. No client can choose its connection ID.
pub(super) const DRIVER: u64 = 0;
const HISTORY: usize = 1024;
const MAX_PORTS: usize = 32;

fn driver_error(error: String) -> (&'static str, String) {
    ("midi_port", error)
}

pub(crate) fn discover() -> Result<Vec<MidiPort>, String> {
    Native.scan()
}

struct Input {
    stream: events::Stream,
    number: u64,
    targets: Vec<String>,
    close: Option<Box<dyn FnOnce()>>,
}

impl Drop for Input {
    fn drop(&mut self) {
        self.close.take().unwrap()();
    }
}

pub(super) struct Ports {
    backend: Box<dyn Backend>,
    allowed: BTreeSet<String>,
    available: Vec<MidiPort>,
    inputs: BTreeMap<String, Input>,
    outputs: BTreeMap<String, Output>,
    error: Option<String>,
    last_scan: Instant,
    scan: Option<Receiver<backend::Scan>>,
    history: VecDeque<MidiPortEvent>,
    cursor: u64,
    stream: u64,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            backend: Box::new(Native),
            allowed: Default::default(),
            available: vec![],
            inputs: Default::default(),
            outputs: Default::default(),
            error: None,
            last_scan: Instant::now(),
            scan: None,
            history: Default::default(),
            cursor: 0,
            stream: 0,
        }
    }
}

impl Ports {
    pub(super) fn input_stream(&self, id: &str) -> Outcome<u64> {
        self.approved(id)?;
        self.inputs
            .get(id)
            .filter(|i| !i.stream.disconnected() && !i.stream.overflowed())
            .map(|i| i.number)
            .ok_or_else(|| invalid("Expected a connected MIDI input."))
    }

    fn approved(&self, id: &str) -> Outcome<()> {
        self.allowed.contains(id).then_some(()).ok_or_else(|| {
            (
                "denied",
                "MIDI port requires local approval at engine startup.".into(),
            )
        })
    }

    pub(super) fn status(&self) -> MidiPorts {
        let mut ports = self.available.clone();
        for port in &mut ports {
            if let Some(input) = self.inputs.get(&port.id) {
                port.connected = true;
                port.targets.clone_from(&input.targets);
            } else {
                port.connected = self.outputs.contains_key(&port.id);
            }
        }
        MidiPorts {
            enabled: !self.allowed.is_empty(),
            os_virtual_ports: true,
            create_virtual_port: false,
            ports,
            error: self.error.clone(),
        }
    }

    pub(super) fn events(&self, since: u64, limit: usize) -> Outcome<Value> {
        if !(1..=256).contains(&limit) {
            return Err(invalid("Expected a MIDI event limit from 1 to 256."));
        }
        let truncated =
            since > self.cursor || self.history.front().is_some_and(|e| since < e.sequence - 1);
        let page: Vec<_> = self
            .history
            .iter()
            .filter(|e| truncated || e.sequence > since)
            .take(limit)
            .collect();
        let cursor = page.last().map_or(self.cursor, |e| e.sequence);
        let streams: BTreeMap<_, _> = self
            .inputs
            .iter()
            .map(|(id, input)| (id, input.number))
            .collect();
        Ok(
            json!({"events":page, "cursor":cursor, "head":self.cursor, "streams":streams,
            "truncated":truncated, "more":cursor < self.cursor}),
        )
    }

    pub(super) fn output_ready(&self, id: &str) -> Outcome<()> {
        self.approved(id)?;
        if !self.outputs.contains_key(id) {
            return Err(invalid("Expected a connected MIDI output."));
        }
        Ok(())
    }

    pub(super) fn check_output(&self, id: &str, connection: u64, input: &MidiInput) -> Outcome<()> {
        self.output_ready(id)?;
        self.outputs[id].check(connection, input)
    }

    pub(super) fn repeated(&self, connection: u64, input: &MidiInput) -> Option<MidiInput> {
        self.outputs
            .values()
            .find_map(|o| o.repeated(connection, input))
    }

    fn close_output(&mut self, id: &str) {
        self.outputs.remove(id);
        for input in self.inputs.values_mut() {
            input.targets.retain(|target| target != id);
        }
    }

    pub(super) fn send(
        &mut self,
        connection: u64,
        input: &MidiInput,
        ids: &[String],
    ) -> Outcome<()> {
        for id in ids {
            // All targets were preflighted on this same control thread.
            if let Err(error) = self.outputs.get_mut(id).unwrap().press(connection, input) {
                self.close_output(id);
                self.error = Some(error.clone());
                return Err(driver_error(error));
            }
        }
        Ok(())
    }

    pub(super) fn release(&mut self, matches: impl Fn(u64, &MidiInput) -> bool) -> Outcome<usize> {
        let mut count = 0;
        let mut failed = vec![];
        for (id, output) in &mut self.outputs {
            match output.release(&matches) {
                Ok(released) => count += released,
                Err(error) => {
                    self.error = Some(error);
                    failed.push(id.clone());
                }
            }
        }
        if failed.is_empty() {
            return Ok(count);
        }
        for id in failed {
            self.close_output(&id);
        }
        Err(driver_error(self.error.clone().unwrap()))
    }
}

impl Session {
    /// Replacing another preference may preserve a private action verbatim.
    /// Creating or retargeting a mapping must respect the caller's catalog.
    pub(super) fn check_controller_actions(&self, desktop: &Value) -> Outcome<()> {
        let current = self
            .settings
            .desktop()
            .and_then(|d| d["midi_bindings"].as_array());
        for binding in desktop["midi_bindings"].as_array().into_iter().flatten() {
            if let Some(command) = binding["target"]["command"].as_str()
                && command.starts_with("user.")
                && !current.is_some_and(|rows| rows.contains(binding))
            {
                self.automation.describe(command, true)?;
            }
        }
        Ok(())
    }

    pub(crate) fn allow_midi_ports(&mut self, ids: Vec<String>) -> Result<(), String> {
        if ids.len() > MAX_PORTS
            || ids.iter().any(|id| {
                !["midi:in:", "midi:out:"].iter().any(|prefix| {
                    id.strip_prefix(prefix)
                        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                })
            })
        {
            return Err("Expected up to 32 exact IDs from --list-midi-ports.".into());
        }
        self.ports.allowed = ids.into_iter().collect();
        self.refresh_midi_ports();
        Ok(())
    }

    fn close_input(&mut self, id: &str) {
        if let Some(input) = self.ports.inputs.remove(id) {
            self.recordings.lost_stream(input.number);
            drop(input);
            self.live_input()
                .release(|h| h.connection == DRIVER && h.input.source == id);
            let _ = self
                .ports
                .release(|owner, m| owner == DRIVER && m.source == id);
        }
    }

    pub(super) fn close_midi_ports(&mut self) {
        self.ports.inputs.clear();
        self.ports.outputs.clear();
        self.ports.history.clear();
    }

    pub(super) fn refresh_midi_ports(&mut self) {
        if self.ports.allowed.is_empty() {
            return;
        }
        // An outstanding older poll must never disconnect a new connection.
        self.ports.scan = None;
        self.update_ports(self.ports.backend.scan());
    }

    fn update_ports(&mut self, scan: backend::Scan) {
        self.ports.last_scan = Instant::now();
        let mut available = match scan {
            Ok(list) => list,
            Err(error) => {
                self.ports.error = Some(error);
                vec![]
            }
        };
        available.retain(|p| self.ports.allowed.contains(&p.id));
        let gone: Vec<_> = self
            .ports
            .inputs
            .keys()
            .chain(self.ports.outputs.keys())
            .filter(|id| !available.iter().any(|p| &p.id == *id))
            .cloned()
            .collect();
        for id in gone {
            self.close_input(&id);
            self.ports.close_output(&id);
            self.ports
                .error
                .get_or_insert_with(|| format!("MIDI port disconnected: {id}"));
        }
        self.ports.available = available;
    }

    pub(super) fn connect_midi_port(
        &mut self,
        id: String,
        targets: Option<Vec<String>>,
    ) -> Outcome<Value> {
        self.ports.approved(&id)?;
        self.ports.error = None;
        self.refresh_midi_ports();
        let port = self
            .ports
            .available
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| {
                driver_error(
                    self.ports
                        .error
                        .clone()
                        .unwrap_or_else(|| "MIDI port unavailable.".into()),
                )
            })?;
        match port.direction {
            Direction::Output => {
                if targets.is_some() {
                    return Err(invalid("Only an input can have targets."));
                }
                if !self.ports.outputs.contains_key(&id) {
                    let device = self.ports.backend.output(&id).map_err(driver_error)?;
                    self.ports.outputs.insert(id, Output::new(device));
                }
            }
            Direction::Input => {
                let targets = targets.unwrap_or_default();
                if !targets.is_empty() {
                    if !valid_targets(&targets) {
                        return Err(invalid("Expected up to 64 distinct MIDI targets."));
                    }
                    let mut check = targets.clone();
                    self.resolve_targets(&mut check)?;
                }
                if self
                    .ports
                    .inputs
                    .get(&id)
                    .is_none_or(|input| input.targets != targets)
                {
                    // Reopen on route changes so no earlier queued packets cross routes.
                    self.close_input(&id);
                    let (sink, stream) = events::queue();
                    let close = self.ports.backend.input(&id, sink).map_err(driver_error)?;
                    self.ports.stream += 1;
                    self.ports.inputs.insert(
                        id,
                        Input {
                            stream,
                            number: self.ports.stream,
                            targets,
                            close: Some(close),
                        },
                    );
                }
            }
        }
        Ok(json!(self.ports.status()))
    }

    pub(super) fn disconnect_midi_port(&mut self, id: &str) -> Outcome<Value> {
        self.ports.approved(id)?;
        self.close_input(id);
        self.ports.close_output(id);
        Ok(json!(self.ports.status()))
    }

    pub(super) fn poll_midi_ports(&mut self) {
        if self.ports.inputs.is_empty() && self.ports.outputs.is_empty() {
            return;
        }
        if self.ports.scan.is_none() && self.ports.last_scan.elapsed() >= Duration::from_secs(2) {
            self.ports.scan = Some(self.ports.backend.monitor());
        }
        if let Some(scan) = &self.ports.scan {
            let result = match scan.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("MIDI monitor stopped.".into())),
            };
            if let Some(result) = result {
                self.ports.scan = None;
                self.update_ports(result);
            }
        }
        if self.recordings.following_port() {
            self.refresh();
        }
        let ids: Vec<_> = self.ports.inputs.keys().cloned().collect();
        for id in ids {
            self.drain_midi_input(&id, Some(32));
        }
    }

    pub(super) fn drain_midi_input(&mut self, id: &str, limit: Option<usize>) {
        let Some(input) = self.ports.inputs.get(id) else {
            return;
        };
        // Stop consumes the finite queue snapshot, even if more than one
        // normal poll's worth of packets arrived since the last poll.
        let pending = limit.unwrap_or_else(|| input.stream.pending().max(1));
        for _ in 0..pending {
            let input = self.ports.inputs.get_mut(id).unwrap();
            if input.stream.disconnected() {
                self.close_input(id);
                self.ports.error = Some(format!("MIDI input disconnected: {id}"));
                break;
            }
            if input.stream.overflowed() {
                self.close_input(id);
                self.ports.error = Some(format!("MIDI input queue overflow. Reconnect {id}."));
                break;
            }
            let Some((arrived, event)) = input.stream.pop(id, input.number, self.ports.cursor + 1)
            else {
                break;
            };
            self.recordings.port_input(&event, arrived);
            self.ports.cursor = event.sequence;
            let message =
                (!input.targets.is_empty()).then(|| events::message(&event, &input.targets));
            if self.ports.history.len() == HISTORY {
                self.ports.history.pop_front();
            }
            self.ports.history.push_back(event);
            if let Some(message) = message
                && let Err((_, error)) = self.route_midi(DRIVER, message)
            {
                self.ports.error = Some(error);
            }
        }
    }

    pub(super) fn midi_port_poll_interval(&self) -> Duration {
        Duration::from_millis(if self.ports.inputs.is_empty() { 25 } else { 2 })
    }
}

//! Only process startup supplies the shared allowlist. Direct requests from
//! the verified desktop can use other ports without changing that allowlist.
mod backend;
pub(crate) mod console;
mod events;
pub(super) use events::raw_message;
mod output;
#[cfg(test)]
pub(super) mod tests;

use super::{Outcome, Session, Value, invalid, json};
use crate::model::{
    live::{MidiInput, valid_targets},
    midi_ports::{Direction, MidiPort, MidiPortEvent, MidiPorts},
};
use backend::{Backend, Native};
use output::Output;
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, BinaryHeap, VecDeque},
    rc::Rc,
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};

// Network connection IDs start at 1. No client can choose its connection ID.
pub(super) const DRIVER: u64 = 0;
const HISTORY: usize = 1024;
const MAX_PORTS: usize = 32;
const POLL_BATCH: usize = 32;

fn driver_error(error: String) -> (&'static str, String) {
    ("midi_port", error)
}

pub(crate) fn discover() -> Result<Vec<MidiPort>, String> {
    Native.scan()
}

struct Input {
    stream: events::Stream,
    number: u64,
    shared_number: Option<u64>,
    targets: Vec<String>,
    selection: Option<String>,
    queued_selections: VecDeque<Option<Rc<str>>>,
    close: Option<Box<dyn FnOnce()>>,
}

impl Drop for Input {
    fn drop(&mut self) {
        if let Some(close) = self.close.take() {
            close();
        }
    }
}

impl Input {
    fn active(&self) -> bool {
        !self.stream.disconnected() && !self.stream.overflowed()
    }

    fn sync_selection(&mut self, track: &Option<String>) {
        if self.selection == *track || !self.targets.iter().any(|id| id == "selected_track") {
            return;
        }
        // Only the control thread consumes packets. Pin the unmarked prefix
        // already in the ring, leaving earlier selection boundaries intact.
        let pending = self.stream.pending();
        if pending > self.queued_selections.len() {
            self.queued_selections
                .resize(pending, self.selection.as_deref().map(Rc::from));
        }
        self.selection.clone_from(track);
    }

    fn message(&mut self, event: &MidiPortEvent) -> Outcome<Option<MidiInput>> {
        let queued = self.queued_selections.pop_front();
        if self.targets.is_empty() {
            return Ok(None);
        }
        let mut message = events::message(event, &self.targets);
        // Releases never consult a selection. They match the original hold
        // by input, channel and trigger even when that track is no longer selected.
        if let Some(selection) = queued
            && let Some(targets) = &mut message.targets
            && let Some(target) = targets
                .iter_mut()
                .find(|id| id.as_str() == "selected_track")
        {
            *target = selection
                .ok_or_else(|| invalid("No selected track."))?
                .to_string();
        }
        Ok(Some(message))
    }

    fn visible_number(&self, desktop: bool) -> Option<u64> {
        if desktop {
            Some(self.number)
        } else {
            self.shared_number
        }
    }
}

// Private input must not advance another client's cursor, evict its events
// or reveal a new stream through a gap in the sequence.
#[derive(Default)]
struct History {
    events: VecDeque<MidiPortEvent>,
    cursor: u64,
    stream: u64,
}

impl History {
    fn next_stream(&mut self) -> u64 {
        self.stream += 1;
        self.stream
    }

    fn push(&mut self, event: MidiPortEvent) {
        self.cursor = event.sequence;
        if self.events.len() == HISTORY {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }
}

pub(super) struct Ports {
    backend: Box<dyn Backend>,
    allowed: BTreeSet<String>,
    available: Vec<MidiPort>,
    inputs: BTreeMap<String, Input>,
    outputs: BTreeMap<String, Output>,
    console: Option<console::Console>,
    scan_error: Option<String>,
    error: Option<String>,
    shared_error: Option<String>,
    last_scan: Instant,
    scan: Option<Receiver<backend::Scan>>,
    history: History,
    shared: History,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            backend: Box::new(Native),
            allowed: Default::default(),
            available: vec![],
            inputs: Default::default(),
            outputs: Default::default(),
            console: None,
            scan_error: None,
            error: None,
            shared_error: None,
            last_scan: Instant::now(),
            scan: None,
            history: Default::default(),
            shared: Default::default(),
        }
    }
}

impl Ports {
    pub(super) fn has_connections(&self) -> bool {
        !self.inputs.is_empty() || !self.outputs.is_empty()
    }

    pub(super) fn has_pending_input(&self) -> bool {
        self.inputs.values().any(|i| i.stream.pending() != 0)
    }

    pub(super) fn has_output_notes(&self) -> bool {
        self.outputs.values().any(Output::has_notes)
    }

    pub(super) fn input_stream(&self, id: &str, desktop: bool) -> Outcome<(u64, u64)> {
        self.approved(id, desktop)?;
        self.inputs
            .get(id)
            .filter(|i| i.active() && !self.console_port(id))
            .and_then(|i| Some((i.number, i.visible_number(desktop)?)))
            .ok_or_else(|| invalid("Expected a connected MIDI input."))
    }

    pub(super) fn approved(&self, id: &str, desktop: bool) -> Outcome<()> {
        (desktop || self.allowed.contains(id))
            .then_some(())
            .ok_or_else(|| {
                (
                    "denied",
                    "MIDI port requires the verified desktop or local startup approval.".into(),
                )
            })
    }

    fn report_error(&mut self, id: &str, message: String) {
        if self.allowed.contains(id) {
            self.shared_error = Some(message.clone());
        }
        self.error = Some(message);
    }

    fn error(&self, desktop: bool) -> Option<String> {
        if (desktop || !self.allowed.is_empty()) && self.scan_error.is_some() {
            return self.scan_error.clone();
        }
        if desktop {
            self.error.clone()
        } else {
            self.shared_error.clone()
        }
    }

    pub(super) fn status(&self, desktop: bool) -> MidiPorts {
        let mut ports: Vec<_> = self
            .available
            .iter()
            .filter(|p| desktop || self.allowed.contains(&p.id))
            .cloned()
            .collect();
        for port in &mut ports {
            // Only the pair snapshot may advertise a console connection.
            // An open control port is never a recording input or a note target.
            if self.console_port(&port.id) {
                continue;
            }
            if let Some(input) = self.inputs.get(&port.id) {
                port.connected = true;
                port.targets.clone_from(&input.targets);
                if !desktop {
                    port.targets
                        .retain(|id| !id.starts_with("midi:") || self.allowed.contains(id));
                }
            } else {
                port.connected = self.outputs.contains_key(&port.id);
            }
        }
        MidiPorts {
            enabled: desktop || !self.allowed.is_empty(),
            desktop,
            auto_connect: false,
            remembered: vec![],
            os_virtual_ports: true,
            create_virtual_port: false,
            console: self.console_status(desktop),
            ports,
            error: self.error(desktop),
        }
    }

    pub(super) fn events(&self, since: u64, limit: usize, desktop: bool) -> Outcome<Value> {
        if !(1..=256).contains(&limit) {
            return Err(invalid("Expected a MIDI event limit from 1 to 256."));
        }
        let history = if desktop { &self.history } else { &self.shared };
        let truncated = since > history.cursor
            || history
                .events
                .front()
                .is_some_and(|e| since < e.sequence - 1);
        let page: Vec<_> = history
            .events
            .iter()
            .filter(|e| truncated || e.sequence > since)
            .take(limit)
            .collect();
        let cursor = page.last().map_or(history.cursor, |e| e.sequence);
        let streams: BTreeMap<_, _> = self
            .inputs
            .iter()
            .filter(|(id, _)| !self.console_port(id))
            .filter_map(|(id, input)| Some((id, input.visible_number(desktop)?)))
            .collect();
        Ok(
            json!({"events":page, "cursor":cursor, "head":history.cursor, "streams":streams,
            "truncated":truncated, "more":cursor < history.cursor}),
        )
    }

    pub(super) fn output_ready(&self, id: &str, desktop: bool) -> Outcome<()> {
        self.approved(id, desktop)?;
        if !self.outputs.contains_key(id) {
            return Err(invalid("Expected a connected MIDI output."));
        }
        Ok(())
    }

    pub(super) fn check_output(
        &self,
        id: &str,
        connection: u64,
        input: &MidiInput,
        desktop: bool,
    ) -> Outcome<()> {
        self.output_ready(id, desktop)?;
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
                self.report_error(id, error.clone());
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
                    if self.allowed.contains(id) {
                        self.shared_error = Some(error.clone());
                    }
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
    pub(super) fn midi_port_status(&self) -> MidiPorts {
        let mut status = self.ports.status(self.trusted_device_request);
        if status.desktop {
            status.auto_connect = self.realtime.can_auto_connect();
            status.remembered = self.settings.midi_inputs().to_vec();
        }
        status
    }

    pub(super) fn sync_midi_selection(&mut self) {
        for input in self.ports.inputs.values_mut() {
            input.sync_selection(&self.state.track);
        }
    }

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
        self.retrospective
            .check_streams(&self.ports, self.desktop_connection);
        self.refresh_midi_ports();
        Ok(())
    }

    fn close_input(&mut self, id: &str) {
        if let Some(input) = self.ports.inputs.remove(id) {
            self.retrospective.lost_stream(input.number);
            self.recordings.lost_stream(input.number);
            self.live_input()
                .release(|h| h.connection == DRIVER && h.input.source == id);
            let _ = self
                .ports
                .release(|owner, m| owner == DRIVER && m.source == id);
            // The stream is already detached. Publish releases before a
            // potentially slow driver close and discard its remaining packets.
            drop(input);
        }
    }

    pub(super) fn close_desktop_ports(&mut self) {
        self.close_desktop_console();
        let private: Vec<_> = self
            .ports
            .inputs
            .keys()
            .chain(self.ports.outputs.keys())
            .filter(|id| !self.ports.allowed.contains(*id))
            .cloned()
            .collect();
        for id in private {
            self.close_input(&id);
            self.ports.close_output(&id);
        }
        self.ports.history.events.clear();
        self.ports.error.clone_from(&self.ports.shared_error);
    }

    /// Final managed exit only. A callback can enqueue more input while the
    /// control thread verifies the checkout or waits for a host to retire.
    pub(super) fn release_idle_midi_ports(&mut self) -> bool {
        if self.ports.has_pending_input() || self.ports.has_output_notes() {
            return false;
        }
        // Stop producers and release their routes while outputs and the
        // realtime lease still exist. No preference or project edit is needed.
        self.ports.scan = None;
        while let Some(id) = self.ports.inputs.keys().next().cloned() {
            self.close_input(&id);
        }
        self.ports.console = None;
        self.ports.outputs.clear();
        self.release_idle_realtime();
        true
    }

    pub(super) fn refresh_midi_ports(&mut self) {
        if !self.trusted_device_request && self.ports.allowed.is_empty() {
            return;
        }
        // An outstanding older poll must never disconnect a new connection.
        self.ports.scan = None;
        self.update_ports(self.ports.backend.scan());
    }

    fn update_ports(&mut self, scan: backend::Scan) {
        self.ports.last_scan = Instant::now();
        let available = match scan {
            Ok(list) => {
                self.ports.scan_error = None;
                list
            }
            Err(error) => {
                self.ports.scan_error = Some(error);
                vec![]
            }
        };
        self.check_console_ports(&available);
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
            let message = || format!("MIDI port disconnected: {id}");
            if self.ports.allowed.contains(&id) {
                self.ports.shared_error.get_or_insert_with(message);
            }
            self.ports.error.get_or_insert_with(message);
        }
        self.ports.available = available;
    }

    pub(super) fn connect_midi_port(
        &mut self,
        id: String,
        targets: Option<Vec<String>>,
        automatic: bool,
    ) -> Outcome<Value> {
        let desktop = self.trusted_device_request;
        self.ports.approved(&id, desktop)?;
        self.ports.require_performance_port(&id)?;
        if automatic {
            if !desktop || !id.starts_with("midi:in:") {
                return Err((
                    "denied",
                    "Only the verified desktop can restore MIDI inputs.".into(),
                ));
            }
            if !self.realtime.can_auto_connect() {
                return Err((
                    "busy",
                    "Realtime devices are unavailable for automatic connection.".into(),
                ));
            }
        }
        self.ports.error = None;
        if self.ports.allowed.contains(&id) {
            self.ports.shared_error = None;
        }
        self.refresh_midi_ports();
        let port = self
            .ports
            .available
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| {
                driver_error(
                    self.ports
                        .error(desktop)
                        .unwrap_or_else(|| "MIDI port unavailable.".into()),
                )
            })?;
        // A second device with the same name may have appeared since the
        // desktop chose its candidate. Explicit connections still use the ID.
        if automatic {
            self.ports.check_automatic_input(port)?;
            if port.direction != Direction::Input
                || self
                    .ports
                    .available
                    .iter()
                    .filter(|p| p.direction == Direction::Input && p.name == port.name)
                    .count()
                    != 1
            {
                return Err(invalid(
                    "Automatic connection requires a unique MIDI input name.",
                ));
            }
            // A delayed restore must never replace an explicit route or
            // start a new stream on a port that has already reconnected.
            if let Some(input) = self.ports.inputs.get(&id).filter(|input| input.active()) {
                if input.targets.as_slice() != targets.as_deref().unwrap_or_default() {
                    return Err((
                        "busy",
                        "The MIDI input already has a different route.".into(),
                    ));
                }
                return Ok(json!(self.midi_port_status()));
            }
        }
        if automatic {
            use crate::model::midi_ports::performance_input;
            let remembered = self.settings.midi_inputs();
            let matches = if remembered.is_empty() {
                performance_input(port)
                    && self
                        .ports
                        .available
                        .iter()
                        .filter(|p| performance_input(p))
                        .count()
                        == 1
                    && targets
                        .as_ref()
                        .is_some_and(|t| t.len() == 1 && t[0] == "selected_track")
            } else {
                remembered
                    .iter()
                    .find(|row| row.name == port.name)
                    .is_some_and(|row| row.reconnect && targets.as_ref() == Some(&row.targets))
            };
            if !matches {
                return Err((
                    "conflict",
                    "The automatic MIDI route changed. Refresh the inputs.".into(),
                ));
            }
        }
        if !self.ports.inputs.contains_key(&id)
            && !self.ports.outputs.contains_key(&id)
            && self.ports.connection_count() >= MAX_PORTS
        {
            return Err(("busy", "At most 32 MIDI ports can be connected.".into()));
        }
        match port.direction {
            Direction::Output => {
                if targets.is_some() {
                    return Err(invalid("Only an input can have targets."));
                }
                if !self.ports.outputs.contains_key(&id) {
                    self.realtime.acquire()?;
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
                    // A controller can be discovered before there is a track
                    // to play. Always validate fixed destinations up front.
                    let mut check = targets.clone();
                    if self.state.track.is_none() {
                        check.retain(|id| id != "selected_track");
                    }
                    self.resolve_targets(&mut check, desktop)?;
                }
                if self
                    .ports
                    .inputs
                    .get(&id)
                    .is_none_or(|input| !input.active() || input.targets != targets)
                {
                    // Reopen on route changes so no earlier queued packets cross routes.
                    self.realtime.acquire()?;
                    self.close_input(&id);
                    // Releasing the old route can close a failed destination.
                    for target in targets.iter().filter(|t| t.starts_with("midi:")) {
                        self.ports.output_ready(target, desktop)?;
                    }
                    let (sink, stream) = events::queue();
                    // A driver may send its first packet before input() returns.
                    let number = self.ports.history.next_stream();
                    if let Some(connection) = self.connection
                        && self.retrospective.authorized_input(connection, desktop)
                    {
                        self.retrospective.connect(number, connection, desktop, &id);
                    }
                    let close = self.ports.backend.input(&id, sink).map_err(|error| {
                        self.retrospective.lost_stream(number);
                        driver_error(error)
                    })?;
                    let shared_number = self
                        .ports
                        .allowed
                        .contains(&id)
                        .then(|| self.ports.shared.next_stream());
                    self.ports.inputs.insert(
                        id,
                        Input {
                            stream,
                            number,
                            shared_number,
                            targets,
                            selection: self.state.track.clone(),
                            queued_selections: VecDeque::new(),
                            close: Some(close),
                        },
                    );
                }
            }
        }
        Ok(json!(self.midi_port_status()))
    }

    pub(super) fn disconnect_midi_port(&mut self, id: &str) -> Outcome<Value> {
        self.ports.approved(id, self.trusted_device_request)?;
        self.ports.require_performance_port(id)?;
        self.close_input(id);
        self.ports.close_output(id);
        Ok(json!(self.midi_port_status()))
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
        if self.recordings.following_port() || self.state.playing {
            self.refresh();
        }
        self.merge_midi_inputs(Instant::now(), None);
    }

    pub(super) fn merge_midi_inputs(&mut self, cutoff: Instant, stop: Option<(&str, u64)>) {
        // Both ordinary polling and explicit recall can drain control packets.
        if stop.is_none() {
            self.check_console_access();
        }
        // A stale take cannot consume packets from a replacement stream.
        if let Some((id, stream)) = stop
            && (self.ports.console_port(id)
                || self.ports.inputs.get(id).is_none_or(|i| i.number != stream))
        {
            return;
        }

        // Compare callback arrivals, never driver timestamps. Use one cutoff
        // even if another callback runs while we visit the individual rings.
        let mut ready: BinaryHeap<_> = self
            .ports
            .inputs
            .iter()
            // Stop may merge performance streams, but must not reenter
            // SetTrack and invalidate the take. Leave control packets queued
            // for the next ordinary poll, even on a different physical port.
            .filter(|(id, _)| stop.is_none() || !self.ports.console_port(id))
            .filter_map(|(id, input)| {
                if !input.active() {
                    return Some(Reverse((None, id.clone(), 0)));
                }
                let pending = input.stream.pending_through(cutoff);
                (pending != 0).then(|| Reverse((input.stream.arrival(), id.clone(), pending)))
            })
            .collect();
        // Stop needs the recorded stream's entire queued prefix. Consume only
        // the events preceding its last packet on other streams.
        let budget = if let Some((id, _)) = stop {
            if !ready.iter().any(|Reverse((_, port, _))| port == id) {
                self.drain_midi_input(id, 0);
                return;
            }
            ready.iter().map(|Reverse((_, _, n))| (*n).max(1)).sum()
        } else {
            ready.len() * POLL_BATCH
        };
        for remaining in (1..=budget).rev() {
            let Some(Reverse((_, id, pending))) = ready.pop() else {
                break;
            };
            if ready.is_empty() {
                self.drain_midi_input(&id, remaining.min(pending));
                break;
            }
            self.drain_midi_input(&id, pending.min(1));
            if pending > 1
                && let Some(arrived) = self.ports.inputs.get(&id).and_then(|i| i.stream.arrival())
            {
                ready.push(Reverse((Some(arrived), id, pending - 1)));
            } else if stop.is_some_and(|(port, _)| port == id) {
                break;
            }
        }
        if stop.is_none() {
            self.send_console_feedback();
        }
    }

    fn drain_midi_input(&mut self, id: &str, pending: usize) {
        let console = self.ports.console_port(id);
        for _ in 0..pending {
            let Some(input) = self.ports.inputs.get_mut(id) else {
                return;
            };
            if !input.active() {
                break;
            }
            let Some((arrived, event)) =
                input
                    .stream
                    .pop(id, input.number, self.ports.history.cursor + 1)
            else {
                break;
            };
            if console {
                if let Err((_, error)) = self.console_event(arrived, &event.bytes) {
                    self.lose_console(error);
                    return;
                }
                continue;
            }
            self.retrospective.input(&event, arrived, &self.state);
            self.recordings.port_input(&event, arrived);
            let message = input.message(&event);
            if let Some(stream) = input.shared_number {
                self.ports.shared.push(MidiPortEvent {
                    stream,
                    sequence: self.ports.shared.cursor + 1,
                    ..event.clone()
                });
            }
            self.ports.history.push(event);
            // Routes were authorized at connect time. Closing a private
            // output removes it from every route before the next packet.
            if let Some(message) = message.transpose()
                && let Err((_, error)) = message.and_then(|m| self.route_midi(DRIVER, m, true))
            {
                self.ports.report_error(id, error);
            }
        }
        // Check even an empty stop snapshot and loss during the last send.
        if let Some(input) = self.ports.inputs.get(id)
            && !input.active()
        {
            let disconnected = input.stream.disconnected();
            if console {
                let reason = if disconnected {
                    "MIDI console input lost."
                } else {
                    "MIDI console input overflow."
                };
                self.lose_console(reason.into());
                return;
            }
            let error = if disconnected {
                format!("MIDI input disconnected: {id}")
            } else {
                format!("MIDI input queue overflow. Reconnect {id}.")
            };
            self.close_input(id);
            self.ports.report_error(id, error);
        }
    }

    pub(super) fn midi_port_poll_interval(&self) -> Duration {
        if self.ports.inputs.is_empty() {
            Duration::from_millis(25)
        } else if self
            .ports
            .inputs
            .values()
            .any(|input| !input.active() || input.stream.pending() != 0)
        {
            Duration::ZERO
        } else {
            Duration::from_millis(2)
        }
    }
}

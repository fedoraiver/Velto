//! Explicit, session-only control ports. The input shares the ordered driver
//! queue, but neither side is a performance endpoint or a MIDI Learn source.
pub(crate) mod protocol;
mod surface;
#[cfg(test)]
mod tests;

use super::{
    Direction, Input, MAX_PORTS, MidiPort, Outcome, Ports, Session, Value, backend::SendMidi,
    driver_error, events, invalid, json,
};
use crate::model::midi_ports::MidiConsole;
use protocol::Adapter;
use std::time::Instant;
use surface::Surface;

struct Link {
    device: Box<dyn SendMidi>,
    adapter: &'static dyn Adapter,
    surface: Surface,
    project: String,
    epoch: u64,
}

// Retain the pair on loss so a saved performance route cannot automatically
// reopen either endpoint while the user is troubleshooting the controller.
pub(super) struct Console {
    input: String,
    input_name: String,
    output: String,
    protocol: String,
    desktop: Option<u64>,
    link: Option<Link>,
    error: Option<String>,
}

impl Console {
    fn matches(&self, input: &str, output: &str, protocol: &str) -> bool {
        self.input == input && self.output == output && self.protocol == protocol
    }
}

fn pair_available(ports: &[MidiPort], input: &str, output: &str) -> bool {
    [(input, Direction::Input), (output, Direction::Output)]
        .iter()
        .all(|(id, direction)| {
            ports
                .iter()
                .any(|p| p.id == *id && p.direction == *direction)
        })
}

impl Ports {
    pub(super) fn console_port(&self, id: &str) -> bool {
        self.console
            .as_ref()
            .is_some_and(|c| c.input == id || c.output == id)
    }

    pub(super) fn check_automatic_input(&self, port: &MidiPort) -> Outcome<()> {
        // Drivers can assign a new ID after a cable loss. Automatic routes
        // are keyed by name, so reserve that name until explicit release.
        if self
            .console
            .as_ref()
            .is_some_and(|c| c.input_name == port.name)
        {
            return Err(("busy", "Release the MIDI console pair first.".into()));
        }
        Ok(())
    }

    pub(super) fn connection_count(&self) -> usize {
        self.inputs.len()
            + self.outputs.len()
            + usize::from(self.console.as_ref().is_some_and(|c| c.link.is_some()))
    }

    pub(super) fn require_performance_port(&self, id: &str) -> Outcome<()> {
        if self.console_port(id) {
            return Err(("busy", "Release the MIDI console pair first.".into()));
        }
        Ok(())
    }

    pub(super) fn console_status(&self, desktop: bool) -> Option<MidiConsole> {
        let console = self.console.as_ref()?;
        self.approved(&console.input, desktop).ok()?;
        self.approved(&console.output, desktop).ok()?;
        let mut status = MidiConsole {
            input: console.input.clone(),
            input_name: console.input_name.clone(),
            output: console.output.clone(),
            protocol: console.protocol.clone(),
            connected: console.link.is_some(),
            error: console.error.clone(),
            ..Default::default()
        };
        if let Some(link) = &console.link {
            link.surface.snapshot(&mut status);
        }
        Some(status)
    }

    fn remove_console(&mut self) {
        if let Some(console) = self.console.take() {
            self.inputs.remove(&console.input);
        }
    }
}

impl Session {
    pub(in crate::session) fn midi_console(
        &mut self,
        action: &str,
        input: &str,
        output: &str,
        protocol: &str,
    ) -> Outcome<Value> {
        let desktop = self.trusted_device_request;
        self.ports.approved(input, desktop)?;
        self.ports.approved(output, desktop)?;
        if self.managed.is_some() && !desktop {
            return Err(("denied", "The MIDI console requires the desktop.".into()));
        }
        let adapter =
            protocol::adapter(protocol).ok_or_else(|| invalid("Unknown MIDI console protocol."))?;
        let current = self.ports.console.as_ref();
        if action == "disconnect" {
            if !current.is_some_and(|c| c.matches(input, output, protocol)) {
                return Err(("conflict", "The MIDI console pair changed.".into()));
            }
            self.ports.remove_console();
            return Ok(json!(self.midi_port_status()));
        }
        if action != "connect" || input == output {
            return Err(invalid(
                "Expected connect or disconnect and two MIDI ports.",
            ));
        }
        if current.is_some_and(|c| c.link.is_some() || !c.matches(input, output, protocol)) {
            return Err(("busy", "Release the MIDI console pair first.".into()));
        }
        if self.ports.inputs.contains_key(input) || self.ports.outputs.contains_key(output) {
            return Err((
                "busy",
                "Disconnect the performance MIDI ports first.".into(),
            ));
        }
        if self.ports.connection_count() + 2 > MAX_PORTS {
            return Err(("busy", "At most 32 MIDI ports can be connected.".into()));
        }
        let owner = if desktop {
            Some(
                self.desktop_connection
                    .ok_or_else(|| ("denied", "The MIDI console requires the desktop.".into()))?,
            )
        } else {
            None
        };
        let epoch = self
            .midi_edit_epoch()
            .ok_or_else(|| ("denied", "MIDI console permission changed.".into()))?;
        if self.doc.error.is_some() || self.read_error.is_some() {
            return Err(invalid(
                "Fix the project before connecting the MIDI console.",
            ));
        }
        let project = self.project()?.id.clone();
        self.realtime.acquire()?;
        self.refresh_midi_ports();
        if !pair_available(&self.ports.available, input, output) {
            return Err(driver_error("MIDI console port unavailable.".into()));
        }

        let input_name = self
            .ports
            .available
            .iter()
            .find(|p| p.id == input && p.direction == Direction::Input)
            .ok_or_else(|| driver_error("MIDI console port unavailable.".into()))?
            .name
            .clone();

        // Open only on this explicit request. A failed second open drops the
        // first handle without publishing a partially connected pair.
        let device = self.ports.backend.output(output).map_err(driver_error)?;
        let (sink, stream) = events::queue();
        let close = self
            .ports
            .backend
            .input(input, sink)
            .map_err(driver_error)?;
        self.ports.inputs.insert(
            input.into(),
            Input {
                stream,
                number: 0,
                shared_number: None,
                targets: vec![],
                selection: None,
                queued_selections: Default::default(),
                close: Some(close),
            },
        );
        self.ports.console = Some(Console {
            input: input.into(),
            input_name,
            output: output.into(),
            protocol: protocol.into(),
            desktop: owner,
            link: Some(Link {
                device,
                adapter,
                surface: Surface::default(),
                project,
                epoch,
            }),
            error: None,
        });
        if let Err(error) = self.write_console_frame() {
            self.lose_console(error.clone());
            return Err(driver_error(error));
        }
        Ok(json!(self.midi_port_status()))
    }

    pub(super) fn lose_console(&mut self, error: String) {
        if let Some(console) = &mut self.ports.console {
            self.ports.inputs.remove(&console.input);
            console.link = None;
            console.error = Some(error);
        }
    }

    pub(super) fn close_desktop_console(&mut self) {
        if self
            .ports
            .console
            .as_ref()
            .is_some_and(|c| c.desktop.is_some())
        {
            self.ports.remove_console();
        }
    }

    pub(super) fn check_console_ports(&mut self, available: &[MidiPort]) {
        if let Some(c) = &self.ports.console
            && c.link.is_some()
            && !pair_available(available, &c.input, &c.output)
        {
            self.lose_console("MIDI console port unavailable.".into());
        }
    }

    pub(super) fn check_console_access(&mut self) {
        let Some(console) = self.ports.console.as_ref() else {
            return;
        };
        let Some(link) = console.link.as_ref() else {
            return;
        };
        let approved = if let Some(owner) = console.desktop {
            self.desktop_connection == Some(owner)
        } else {
            self.managed.is_none()
                && self.ports.allowed.contains(&console.input)
                && self.ports.allowed.contains(&console.output)
        };
        if !approved || self.midi_edit_epoch() != Some(link.epoch) {
            self.lose_console("MIDI console permission changed.".into());
        } else if self.doc.error.is_some()
            || self.read_error.is_some()
            || self
                .doc
                .project
                .as_ref()
                .is_none_or(|p| p.id != link.project)
        {
            self.lose_console("MIDI console project unavailable.".into());
        }
    }

    pub(super) fn console_event(&mut self, arrived: Instant, bytes: &[u8]) -> Outcome<()> {
        let Some(project) = &self.doc.project else {
            return Err(invalid("MIDI console project unavailable."));
        };
        let Some(console) = &mut self.ports.console else {
            return Ok(());
        };
        let Some(link) = &mut console.link else {
            return Ok(());
        };
        let Some(command) =
            link.surface
                .receive(link.adapter, arrived, bytes, project, self.doc.revision)
        else {
            return Ok(());
        };
        // A managed write must recheck the current grant and enter the
        // original desktop workspace just like a mixer edit from that socket.
        if let Some(owner) = console.desktop
            && self.managed.is_some()
        {
            let previous = self.connection.replace(owner);
            let result = self.dispatch_scoped(owner, command, "midi", true, false);
            self.connection = previous;
            result?;
        } else {
            self.run_command(command, "midi")?;
        }
        Ok(())
    }

    fn write_console_frame(&mut self) -> Result<(), String> {
        let Some(console) = &mut self.ports.console else {
            return Ok(());
        };
        let Some(link) = &mut console.link else {
            return Ok(());
        };
        let input = self
            .ports
            .inputs
            .get(&console.input)
            .ok_or("MIDI console input lost.")?;
        if !input.active() {
            return Err("MIDI console input lost.".into());
        }
        // A pending touch may be just beyond the current shared poll budget.
        if input.stream.pending() != 0 {
            return Ok(());
        }
        let project = self
            .doc
            .project
            .as_ref()
            .ok_or("MIDI console project unavailable.")?;
        link.surface.feedback(link.adapter, project, |bytes| {
            link.device
                .send(bytes)
                .map_err(|_| "MIDI console feedback failed.".to_owned())
        })
    }

    pub(super) fn send_console_feedback(&mut self) {
        if let Err(error) = self.write_console_frame() {
            self.lose_console(error);
        }
    }
}

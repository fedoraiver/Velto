//! A verified desktop can remember a route it actually used. Neither a
//! project nor a client-supplied desktop settings blob can opt in a port.
use super::{Outcome, Session, Value, invalid, json};
use crate::model::midi_ports::{Direction, RememberedInput};

impl Session {
    pub(super) fn remember_midi_input(
        &mut self,
        id: &str,
        targets: Vec<String>,
        reconnect: bool,
    ) -> Outcome<Value> {
        if !self.trusted_device_request {
            return Err((
                "denied",
                "Only the verified desktop can remember MIDI inputs.".into(),
            ));
        }
        let snapshot = self.midi_port_status();
        let mut inputs = snapshot
            .ports
            .iter()
            .filter(|port| port.direction == Direction::Input);
        let port = inputs
            .clone()
            .find(|port| port.id == id)
            .ok_or_else(|| invalid("Select an available MIDI input."))?;
        if port.name.trim().is_empty()
            || port.name.len() > 512
            || port.name.chars().any(char::is_control)
            || inputs.any(|other| other.id != id && other.name == port.name)
        {
            return Err(invalid(
                "A unique MIDI input name is required to remember the route.",
            ));
        }
        let previous = self
            .settings
            .midi_inputs()
            .iter()
            .find(|row| row.name == port.name);
        // A disconnect and its preference update are separate requests. Keep
        // the route while disconnected, including an explicit monitor-only [].
        if (port.connected && targets != port.targets)
            || (!port.connected && reconnect && previous.is_none_or(|row| row.targets != targets))
            || (!targets.is_empty() && !crate::model::live::valid_targets(&targets))
        {
            return Err(invalid(
                "Connect the input with these targets before remembering it.",
            ));
        }
        self.settings
            .remember_input(RememberedInput {
                name: port.name.clone(),
                targets,
                reconnect,
            })
            .map_err(|message| ("settings", message))?;
        Ok(json!(self.midi_port_status()))
    }
}

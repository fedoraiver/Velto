//! Local controller mappings. Capturing an input only identifies its source.
//! Connecting it and invoking a target remain separate operations.
mod gestures;
use crate::{
    conditions, keyboard::actions, live::MidiAction, midi_ports::MidiPortEvent,
    parameters::Parameter,
};
pub use gestures::{Effect, Gestures, MAX_ACTIONS};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

pub const MAX_BINDINGS: usize = 256;
pub const IDLE_MS: u64 = 350;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Note,
    Cc,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub port: String,
    pub channel: u8,
    pub kind: Kind,
    pub number: u8,
}

impl Source {
    /// One 7-bit value. Both forms of note release return zero, even with
    /// nonzero release velocity. Channel mode messages never become controls.
    pub fn read(event: &MidiPortEvent) -> Option<(Self, u8)> {
        let &[status, number, value] = event.bytes.as_slice() else {
            return None;
        };
        if status & 15 != event.channel.checked_sub(1)? || number > 127 || value > 127 {
            return None;
        }
        let (kind, value) = match (event.action, status >> 4) {
            (MidiAction::NoteOn, 9) => (Kind::Note, value),
            (MidiAction::NoteOff, 8 | 9) => (Kind::Note, 0),
            (MidiAction::Cc, 11) if number < 120 => (Kind::Cc, value),
            _ => return None,
        };
        Some((
            Self {
                port: event.port.clone(),
                channel: event.channel,
                kind,
                number,
            },
            value,
        ))
    }

    pub fn learn(event: &MidiPortEvent) -> Option<Self> {
        let (source, value) = Self::read(event)?;
        (source.kind == Kind::Cc || value != 0).then_some(source)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    #[default]
    Press,
    Release,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Action {
        command: String,
        #[serde(default = "empty_args")]
        args: Value,
        #[serde(default)]
        edge: Edge,
        #[serde(default = "threshold")]
        threshold: u8,
    },
    Parameter {
        project: String,
        address: String,
        low: f64,
        high: f64,
    },
}

fn empty_args() -> Value {
    json!({})
}
fn threshold() -> u8 {
    64
}
fn enabled() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    pub id: String,
    #[serde(default = "enabled")]
    pub enabled: bool,
    pub source: Source,
    #[serde(default)]
    pub layer: Option<String>,
    #[serde(default)]
    pub when: String,
    pub target: Target,
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && id.len() <= 128 && !id.chars().any(char::is_control)
}

/// Live note ownership and port management must never be simulated by
/// one-shot actions. Use the explicit MIDI routes for performance.
pub fn action_target(command: &str) -> bool {
    valid_id(command)
        && !command.starts_with("midi.")
        && !matches!(
            command,
            "keyboard.bind" | "keyboard.create_layer" | "velto.set_settings" | "velto.set_keymap"
        )
}

impl Mapping {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.id) || self.layer.as_deref().is_some_and(|id| !valid_id(id)) {
            return Err("Invalid MIDI binding or layer ID.".into());
        }
        let source = &self.source;
        if !source
            .port
            .strip_prefix("midi:in:")
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            || !(1..=16).contains(&source.channel)
            || source.number > if source.kind == Kind::Note { 127 } else { 119 }
        {
            return Err(
                "Expected a MIDI input ID, channel 1–16 and note 0–127 or CC 0–119.".into(),
            );
        }
        conditions::validate(&self.when)?;
        match &self.target {
            Target::Action {
                command,
                args,
                threshold,
                ..
            } => {
                if !action_target(command)
                    || !args.is_object()
                    || (actions::resolve(command).is_some() && args != &empty_args())
                {
                    return Err("Expected a controller action ID and an arguments object. Desktop commands take no arguments.".into());
                }
                if !(1..=127).contains(threshold) {
                    return Err("Expected a CC threshold from 1 to 127.".into());
                }
            }
            Target::Parameter {
                project,
                address,
                low,
                high,
            } => {
                if source.kind != Kind::Cc || !valid_id(project) {
                    return Err("A continuous edit requires a CC and a project ID.".into());
                }
                let range = address
                    .strip_prefix("track:")
                    .and_then(|s| s.split_once(':'))
                    .filter(|(track, _)| valid_id(track))
                    .and_then(|(_, key)| Parameter::from_key(key))
                    .and_then(Parameter::range)
                    .ok_or("Expected a continuous track parameter address.")?;
                if !range.contains(low) || !range.contains(high) || low == high {
                    return Err(format!(
                        "Expected distinct endpoints in {}–{}.",
                        range.start(),
                        range.end()
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn matches_context(&self, view: &Value) -> bool {
        self.enabled
            && self
                .layer
                .as_ref()
                .is_none_or(|layer| view["keyboard"]["active_layer"] == *layer)
            && conditions::evaluate(&self.when, view) == Ok(true)
    }
}

pub fn validate(mappings: &[Mapping]) -> Result<(), String> {
    if mappings.len() > MAX_BINDINGS {
        return Err(format!("At most {MAX_BINDINGS} MIDI bindings are allowed."));
    }
    let mut ids = HashSet::new();
    for mapping in mappings {
        mapping.validate()?;
        if !ids.insert(&mapping.id) {
            return Err("Duplicate MIDI binding ID.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping() -> Value {
        json!({"id":"knob","source":{"kind":"cc","port":format!("midi:in:{}", "a".repeat(64)),
               "number":119,"channel":16},"target":{"kind":"parameter","project":"demo","address":"track:keys:gain","low":12.0,"high":-90.0}})
    }

    #[test]
    fn validate_sources_conditions_and_project_ranges_before_persistence() {
        let parse = |v| serde_json::from_value::<Mapping>(v).unwrap().validate();
        assert!(parse(mapping()).is_ok());
        for (path, bad) in [
            ("/source/port", json!("midi:in:*")),
            (
                "/source/port",
                json!(format!("midi:out:{}", "b".repeat(64))),
            ),
            ("/source/channel", json!(0)),
            ("/source/channel", json!(17)),
            ("/source/number", json!(120)),
            ("/source/kind", json!("note")),
            ("/target/address", json!("track:keys:mute")),
            ("/target/project", json!("")),
            ("/target/high", json!(-90.1)),
            ("/target/low", json!(12.1)),
            ("/target/high", json!(12.0)),
        ] {
            let mut v = mapping();
            *v.pointer_mut(path).unwrap() = bad;
            assert!(parse(v).is_err(), "{path}");
        }
        let mut v = mapping();
        v["when"] = json!("!unknown");
        assert!(parse(v.clone()).is_err());
        v["when"] = json!("panel == mixer");
        v["source"]["kind"] = json!("note");
        v["source"]["number"] = json!(127);
        v["target"] = json!({"kind":"action","command":"velto.fit"});
        assert!(parse(v.clone()).is_ok());
        let saved: Mapping = serde_json::from_value(v.clone()).unwrap();
        assert!(saved.enabled && validate(&[saved.clone(), saved]).is_err());
        for threshold in [0, 128] {
            v["target"]["threshold"] = json!(threshold);
            assert!(parse(v.clone()).is_err());
        }
        v["source"]["number"] = json!(128);
        v["target"]["threshold"] = json!(1);
        assert!(parse(v.clone()).is_err());
        v["source"]["approved"] = json!(true);
        assert!(serde_json::from_value::<Mapping>(v).is_err());
        assert!(validate(&[]).is_ok());
    }
}

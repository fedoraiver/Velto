//! Persistent bindings are staged against the current local settings.
//! Only the desktop owns the temporary stack and held keys of a window.
use super::*;
use crate::model::{
    conditions,
    keyboard::{
        self, BASE, Layer,
        actions::{self, Binding, Keymap},
    },
};

pub(super) fn descriptors() -> [Value; 3] {
    [
        registry::descriptor(
            "keyboard.activate_layer",
            "keyboard",
            "ui.write",
            "Request a temporary layer in execute_action.window or the focused window. Use default to clear the stack.",
            json!({"layer":{"type":"string"}}),
            &["layer"],
        ),
        registry::descriptor(
            "keyboard.create_layer",
            "keyboard",
            "keyboard.write",
            "Save a new empty keyboard layer in local settings. Use keyboard.bind to add shortcuts.",
            json!({"id":{"type":"string"},"name":{"type":"string"},"icon":{"type":"string"},
                "extends":{"type":"string"},"fallback":{"type":"string","enum":["inherit","block","passthrough"]},
                "when":{"type":"string"},
                "mapping":{"type":"object","properties":{
                    "scale":{"type":"string","enum":["chromatic","major","natural_minor","harmonic_minor","dorian","mixolydian","major_pentatonic","minor_pentatonic","blues"]},
                    "root":{"type":"integer","minimum":0,"maximum":11},
                    "octave":{"type":"integer","minimum":-1,"maximum":9},
                    "layout":{"type":"string","enum":["piano","home_row","rows","custom"]},
                    "keys":{"type":"string"}
                },"additionalProperties":false},
                "midi":{"type":"object","properties":{
                    "targets":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":64,"uniqueItems":true},
                    "target":{"type":"string"},"velocity":{"type":"integer","minimum":1,"maximum":127},
                    "channel":{"type":"integer","minimum":1,"maximum":16},
                    "octave":{"type":"integer","minimum":-10,"maximum":10},
                    "transpose":{"type":"integer","minimum":-127,"maximum":127}
                },"additionalProperties":false}}),
            &["id"],
        ),
        registry::descriptor(
            "keyboard.bind",
            "keyboard",
            "keyboard.write",
            "Append a saved shortcut to default or a named layer. A missing binding ID is assigned automatically.",
            json!({"layer":{"type":"string"},"key":{"type":"string"},"command":{"type":"string"},
                "id":{"type":"string"},"args":{"type":"object"},"when":{"type":"string"},
                "trigger":{"type":"string","enum":["press","hold","release"]},"priority":{"type":"integer"},
                "tap_hold":{"type":"object","required":["layer"],"properties":{
                    "layer":{"type":"string"},"threshold_ms":{"type":"integer","minimum":1,"maximum":5000},
                    "on_other_key":{"type":"boolean"}
                },"additionalProperties":false},
                "enabled":{"type":"boolean"},"physical":{"type":"boolean"},"label":{"type":"string"},
                "color":{"type":"array","items":{"type":"integer","minimum":0,"maximum":255},"minItems":3,"maxItems":3}
            }),
            &["layer", "key", "command"],
        ),
    ]
}

fn unavailable() -> (&'static str, String) {
    (
        "unavailable",
        "No current desktop view for this window.".into(),
    )
}

fn decode<T: serde::de::DeserializeOwned>(v: &Value) -> Outcome<T> {
    serde_json::from_value(v.clone()).map_err(|e| invalid(e.to_string()))
}

fn valid_id(id: &str) -> Outcome<()> {
    if id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
        return Err(invalid(
            "Expected a nonblank keyboard ID of at most 128 bytes.",
        ));
    }
    Ok(())
}

impl Session {
    pub(super) fn require_window(&self, window: Option<&str>) -> Outcome<&Value> {
        self.automation
            .view(window)
            .filter(|v| v["revision"] == self.doc.revision)
            .ok_or_else(unavailable)
    }

    pub(super) fn keyboard_snapshot(&self, window: Option<&str>) -> Value {
        let view = self
            .require_window(window)
            .ok()
            .filter(|v| v["keyboard"]["active_layer"].is_string());
        let state = view.map_or(&Value::Null, |v| &v["keyboard"]);
        let ids = self
            .settings
            .desktop()
            .and_then(|d| d.get("layers"))
            .map_or_else(
                || {
                    keyboard::layers()
                        .into_iter()
                        .map(|l| l.id)
                        .collect::<Vec<_>>()
                },
                |layers| {
                    layers
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|l| l["id"].as_str().map(str::to_owned))
                        .collect()
                },
            );
        json!({"available":view.is_some(),"window":view.and_then(|v|v["window"].as_str()).or(window),
            "active_layer":state["active_layer"],"stack":state["stack"],"midi":state["midi"],
            "layers":std::iter::once(BASE.to_owned()).chain(ids).collect::<Vec<_>>()})
    }

    pub(super) fn keyboard_actions(
        &mut self,
        cause: &events::Cause,
        window: Option<&str>,
        calls: &[Value],
    ) -> Outcome<Value> {
        if calls.iter().any(|call| call["id"] == "velto.set_keymap") {
            if calls.len() != 1 {
                return Err(invalid("Send one keymap change per settings_version."));
            }
            let write = decode(&calls[0]["arguments"])?;
            return self.command_events(Command::SetKeymap(write), cause);
        }
        let mut desktop = self
            .settings
            .desktop()
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !desktop.is_object() {
            return Err(invalid("Expected desktop settings."));
        }
        if desktop.get("layers").is_none() {
            desktop["layers"] = json!(keyboard::layers());
        }
        let mut layers: Vec<Layer> = decode(&desktop["layers"])?;
        let mut changes = vec![];
        let mut activation = None;
        for call in calls {
            let id = call["id"].as_str().ok_or_else(denied)?;
            let args = &call["arguments"];
            let schema = &self.automation.registry[id].info["inputSchema"];
            registry::check_args(schema, args)?;
            let target = args["layer"].as_str().unwrap_or(BASE);
            let index = layers.iter().position(|l| l.id == target);
            if target != BASE && index.is_none() {
                return Err(invalid("Unknown keyboard layer."));
            }
            match id {
                "keyboard.create_layer" => {
                    if let Some(midi) = args.get("midi") {
                        registry::check_args(&schema["properties"]["midi"], midi)?;
                    }
                    let layer: Layer = decode(args)?;
                    valid_id(&layer.id)?;
                    layers.push(layer);
                    desktop["layers"].as_array_mut().unwrap().push(args.clone());
                    changes.push(json!({"layer":args["id"]}));
                }
                "keyboard.bind" => {
                    if let Some(tap) = args.get("tap_hold") {
                        registry::check_args(&schema["properties"]["tap_hold"], tap)?;
                    }
                    let mut binding: Binding = decode(args)?;
                    keyboard::check_binding(&binding).map_err(invalid)?;
                    let cmd = binding.command.as_str();
                    if keyboard::COMMANDS.contains(&cmd) {
                        if cmd.starts_with("layer.")
                            && let Some(to) = binding.args["layer"].as_str()
                            && to != BASE
                            && !layers.iter().any(|l| l.id == to)
                        {
                            return Err(invalid("Unknown layer switch target."));
                        }
                    } else if actions::resolve(cmd).is_none() {
                        let action = self.automation.describe(cmd, cause.source == "mcp")?;
                        if action["kind"] == "builtin" && action["handler"] != "timed_midi" {
                            return Err(denied());
                        }
                        let empty = json!({});
                        let parameters = if binding.args.is_null() {
                            &empty
                        } else {
                            &binding.args
                        };
                        registry::check_args(&action["inputSchema"], parameters)?;
                    }
                    let rows = if let Some(i) = index {
                        let layer = &mut desktop["layers"][i];
                        if layer.get("bindings").is_none() {
                            layer["bindings"] = json!([]);
                        }
                        &mut layer["bindings"]
                    } else {
                        if desktop.get("keys").is_none() {
                            desktop["keys"] = json!(keyboard::keys());
                        }
                        &mut desktop["keys"]
                    };
                    let mut existing: Keymap = decode(rows)?;
                    keyboard::identify(&mut existing).map_err(invalid)?;
                    if args.get("id").is_none() {
                        binding.id = keyboard::next_id(&existing);
                    }
                    valid_id(&binding.id)?;
                    if existing.iter().any(|b| b.id == binding.id) {
                        return Err(invalid("Duplicate binding ID in this layer."));
                    }
                    changes.push(json!({"layer":target,"binding":binding.id}));
                    rows.as_array_mut().unwrap().push(json!(binding));
                }
                "keyboard.activate_layer" => {
                    let v = self.require_window(window)?;
                    if !v["keyboard"]["active_layer"].is_string() {
                        return Err(unavailable());
                    }
                    if let Some(i) = index
                        && !conditions::evaluate(&layers[i].when, v).map_err(invalid)?
                    {
                        return Err((
                            "unavailable",
                            "The layer condition does not match this window.".into(),
                        ));
                    }
                    activation = Some(
                        json!({"id":id,"window":v["window"],"revision":self.doc.revision,"arguments":args}),
                    );
                }
                _ => return Err(denied()),
            }
        }
        let keys: Keymap = match desktop.get("keys") {
            Some(keys) => decode(keys)?,
            None => keyboard::keys(),
        };
        let updated: Vec<Layer> = decode(&desktop["layers"])?;
        keyboard::validate(&keys, &updated).map_err(invalid)?;
        if !changes.is_empty() {
            self.command_events(
                Command::SetSettings {
                    settings_version: self.settings.version().map(str::to_owned),
                    language: None,
                    desktop: Some(desktop),
                    backups: None,
                },
                cause,
            )?;
        }
        let mut result = json!({"saved":changes});
        if let Some(request) = activation {
            result["window"] = request["window"].clone();
            result["requested_layer"] = request["arguments"]["layer"].clone();
            self.automation.record(cause, "ui", request);
        }
        Ok(result)
    }
}

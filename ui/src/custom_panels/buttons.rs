//! Resolve IDs against the current catalog on every activation. No handler,
//! permission or manifest entry is ever deserialized from a panel.
use super::*;
use crate::{Action, extensions::Extensions};
use velto_protocol::conditions;

#[derive(Clone, Copy)]
pub(crate) enum Invocation<'a> {
    Local(Action),
    Engine(&'a str, &'a Value),
}

impl Invocation<'_> {
    pub(crate) fn dispatch(self, extensions: &mut Extensions, view: &Value) -> Option<Action> {
        match self {
            Self::Local(action) => Some(action),
            Self::Engine(id, arguments) => {
                extensions.pending = Some(json!({"id":id,"arguments":arguments,"ui":view}));
                None
            }
        }
    }
}

pub(super) fn registered(a: &Value) -> bool {
    crate::extensions::registered(a)
        && (a["kind"] != "builtin"
            || a["id"].as_str().is_some_and(|id| {
                id.starts_with("velto.") || actions::resolve(id).is_some_and(Action::is_wrapper)
            }))
}

pub(super) fn descriptor_name(a: &Value, zh: bool) -> String {
    if let Some(action) = a["id"]
        .as_str()
        .and_then(actions::resolve)
        .filter(|a| a.is_wrapper())
    {
        return tr(zh, action.name());
    }
    a["name"]
        .as_str()
        .or_else(|| a["id"].as_str())
        .unwrap_or_default()
        .to_owned()
}

pub(super) fn required(schema: &Value, key: &str) -> bool {
    schema["required"]
        .as_array()
        .is_some_and(|v| v.iter().any(|name| name == key))
}

pub(super) fn value_type(rule: &Value) -> Option<&str> {
    rule["type"].as_str().or_else(|| {
        rule["type"]
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .find(|t| *t != "null")
    })
}

fn accepts(rule: &Value, v: &Value) -> bool {
    if let Some(choices) = rule["anyOf"].as_array() {
        return choices.iter().any(|choice| accepts(choice, v));
    }
    let valid = match value_type(rule) {
        Some("integer") => v.is_i64() || v.is_u64(),
        Some("number") => v.is_number(),
        Some("string") => v.is_string(),
        Some("boolean") => v.is_boolean(),
        Some("array") => v.is_array(),
        Some("object") => v.is_object(),
        _ => false,
    };
    valid
        && rule["enum"]
            .as_array()
            .is_none_or(|values| values.contains(v))
        && v.as_f64().is_none_or(|n| {
            rule["minimum"].as_f64().is_none_or(|min| n >= min)
                && rule["maximum"].as_f64().is_none_or(|max| n <= max)
        })
}

pub(crate) fn valid_arguments(a: &Value, args: &Value) -> bool {
    let Some(obj) = args.as_object() else {
        return false;
    };
    let schema = &a["inputSchema"];
    let builtin = a["kind"] == "builtin";
    if builtin
        && a["id"]
            .as_str()
            .and_then(actions::resolve)
            .is_some_and(Action::is_wrapper)
        && velto_protocol::keyboard::actions::wrapper_instance(args).is_err()
    {
        return false;
    }
    if !builtin && schema["type"] != "object" {
        return false;
    }
    schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .all(|key| {
            key.as_str()
                .is_some_and(|k| (builtin && k == "revision") || obj.contains_key(k))
        })
        && obj.iter().all(|(key, v)| {
            !(builtin && matches!(key.as_str(), "op" | "revision"))
                && accepts(&schema["properties"][key], v)
        })
}

// Keep the original arguments and window for commands routed through the engine.
pub(crate) fn local_action(id: &str) -> Option<Action> {
    actions::resolve(id).filter(|action| *action != Action::TapTempo && !action.is_wrapper())
}

impl Control {
    pub(super) fn shortcut_id(&self, panel: u64) -> String {
        format!("custom.{panel}.button.{}", self.id)
    }

    pub(super) fn invoke(
        &self,
        registry: &[Value],
        view: &Value,
    ) -> Result<Invocation<'_>, &'static str> {
        let Kind::Button { binding, arguments } = &self.kind else {
            return Err("Command unavailable");
        };
        let id = &binding.command;
        if conditions::evaluate(&binding.when, view) != Ok(true) {
            return Err("Condition not met");
        }
        let entry = registry.iter().find(|a| a["id"] == *id);
        if let Some(a) = entry {
            if !registered(a) {
                return Err("Command unavailable");
            }
            if let Some(rule) = a.get("when")
                && !rule
                    .as_str()
                    .is_some_and(|s| conditions::evaluate(s, view) == Ok(true))
            {
                return Err("Condition not met");
            }
        }
        if let Some(action) = local_action(id) {
            if action == Action::StopTrackSounds && !actions::can_silence_track(view) {
                return Err("Select a track");
            }
            if !arguments.as_object().is_some_and(|obj| obj.is_empty()) {
                return Err("Invalid action arguments");
            }
            return Ok(Invocation::Local(action));
        }
        let Some(a) = entry else {
            return Err("Command unavailable");
        };
        if !valid_arguments(a, arguments) {
            return Err("Invalid action arguments");
        }
        Ok(Invocation::Engine(id, arguments))
    }
}

impl Desktop {
    // A button shortcut is local to its focused panel. The ordinary chord
    // resolver can distinguish two buttons with different arguments for one ID.
    pub(crate) fn panel_shortcuts(
        &self,
        registry: &[Value],
        view: &Value,
    ) -> Vec<(Binding, Invocation<'_>)> {
        let Some(id) = view["panel"]
            .as_str()
            .and_then(|s| s.strip_prefix("custom."))
            .and_then(|s| s.parse().ok())
        else {
            return vec![];
        };
        let Some(panel) = self.panels.items.get(&id) else {
            return vec![];
        };
        if !self.workspace.visible(Panel::Custom(id)) {
            return vec![];
        }
        panel
            .controls
            .iter()
            .filter_map(|c| {
                let Kind::Button { binding, .. } = &c.kind else {
                    return None;
                };
                if !binding.enabled
                    || binding.key.trim().is_empty()
                    || velto_protocol::keyboard::check_binding(binding).is_err()
                {
                    return None;
                }
                let action = c.invoke(registry, view).ok()?;
                if let Invocation::Local(a) = action
                    && actions::panel(a).is_some_and(|p| self.workspace.disabled.contains(&p))
                {
                    return None;
                }
                let mut key = binding.as_ref().clone();
                key.command = c.shortcut_id(id);
                Some((key, action))
            })
            .collect()
    }
}

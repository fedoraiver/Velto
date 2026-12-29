//! One settings transaction for desktop, CLI, MCP and trusted scripts.
//! Import decodes data only. Dispatch remains responsible for command permissions.
use super::*;
#[cfg(test)]
mod tests;
use crate::model::keyboard::{
    self, Layer,
    actions::{self, Binding, Keymap},
    presets::{self, Preset, Presets},
};
use crate::{api::KeymapScope, model::mouse, settings::capture_desktop_mouse};

fn decode<T: serde::de::DeserializeOwned>(value: &Value) -> Outcome<T> {
    serde_json::from_value(value.clone()).map_err(|e| invalid(e.to_string()))
}

fn load(desktop: &Value) -> Outcome<Presets> {
    let mut maps: Presets = desktop
        .get("keymaps")
        .map(decode)
        .transpose()?
        .unwrap_or_default();
    maps.validate().map_err(invalid)?;
    if let Some(keys) = desktop.get("keys") {
        let rows: Keymap = decode(keys)?;
        maps.capture(&rows).map_err(invalid)?;
    }
    capture_desktop_mouse(&mut maps, desktop, None).map_err(invalid)?;
    Ok(maps)
}

fn layers(desktop: &Value) -> Outcome<Vec<Layer>> {
    desktop
        .get("layers")
        .map(decode)
        .unwrap_or_else(|| Ok(keyboard::layers()))
}

fn definition(value: Value) -> Outcome<Preset> {
    presets::parse(&value.to_string()).map_err(invalid)
}

// A keyboard-only client may round-trip a library without any mouse fields.
// Restore only missing fields. In particular, [] is a deliberate replacement.
fn preserve_mouse(old: &Value, desktop: &mut Value) {
    if !desktop.is_object() {
        return;
    }
    if desktop.get("mouse_bindings").is_none() && desktop["keymaps"].get("active_mouse").is_none() {
        if let Some(rows) = old.get("mouse_bindings") {
            desktop["mouse_bindings"] = rows.clone();
        } else if desktop["gestures"].get("double_click_draw").is_none()
            && let Some(rows) = crate::settings::legacy_mouse(old)
        {
            desktop["mouse_bindings"] = json!(rows);
        }
    }
    if !desktop["keymaps"].is_object() || desktop["keymaps"].get("active_mouse").is_some() {
        return;
    }
    let maps = &mut desktop["keymaps"];
    for field in ["active_mouse", "mouse_edits"] {
        if maps.get(field).is_none()
            && let Some(previous) = old["keymaps"].get(field)
        {
            maps[field] = previous.clone();
        }
    }
    for p in maps
        .get_mut("custom")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if !p.is_object() {
            continue;
        }
        if let Some(previous) = old["keymaps"]["custom"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|v| v["id"] == p["id"])
        {
            for field in ["mouse", "mouse_removed", "mouse_order", "mouse_clear"] {
                if p.get(field).is_none()
                    && let Some(value) = previous.get(field)
                {
                    p[field] = value.clone();
                }
            }
        }
    }
}

impl Session {
    fn binding_available(&self, row: &Binding, mcp: bool, layers: &[Layer]) -> bool {
        let command = row.command.as_str();
        if keyboard::check_targets(row, |id| {
            id == keyboard::BASE || layers.iter().any(|l| l.id == id)
        })
        .is_err()
        {
            return false;
        }
        if actions::resolve(command).is_some() || keyboard::COMMANDS.contains(&command) {
            return true;
        }
        self.registered_binding_available(row, mcp, true)
    }

    fn registered_binding_available(&self, row: &Binding, mcp: bool, keyboard: bool) -> bool {
        let Ok(info) = self.automation.describe(&row.command, mcp) else {
            return false;
        };
        if (keyboard && info["kind"] == "builtin" && info["handler"] != "timed_midi")
            || info["trusted"] == false
            || info["enabled"] == false
        {
            return false;
        }
        let empty = json!({});
        let args = if row.args.is_null() {
            &empty
        } else {
            &row.args
        };
        registry::check_args(&info["inputSchema"], args).is_ok()
    }

    pub(in crate::session) fn get_keymaps(
        &self,
        query: api::KeymapQuery,
        mcp: bool,
    ) -> Outcome<Value> {
        let desktop = self.settings.desktop().unwrap_or(&Value::Null);
        let mut maps = load(desktop)?;
        let layers = layers(desktop)?;
        let before = maps.current().map_err(invalid)?;
        let before_mouse = maps.current_mouse().map_err(invalid)?;
        let current = query.id.is_none() && query.preset.is_none();
        let id = match (query.id, query.preset) {
            (Some(_), Some(_)) => return Err(invalid("Specify id or preset, not both.")),
            (None, Some(value)) => {
                let preset = definition(value)?;
                let id = preset.id.clone();
                maps.save(preset).map_err(invalid)?;
                id
            }
            (id, None) => id.unwrap_or_else(|| maps.active.clone()),
        };
        let keep = query.keep_switches.unwrap_or(maps.keep_switches);
        let mut preview = maps.preview(&id, keep).map_err(invalid)?;
        preview.compare(&before);
        let mouse_id = if current { maps.active_mouse() } else { &id };
        let mut mouse_preview = maps.preview_mouse(mouse_id).map_err(invalid)?;
        mouse_preview.compare(&before_mouse);
        let matches = |b: &Binding| {
            query.binding.as_ref().is_none_or(|v| b.id == *v)
                && query.command.as_ref().is_none_or(|v| b.command == *v)
        };
        preview.keys.retain(matches);
        mouse_preview.keys.retain(matches);
        if let Some(key) = &query.key {
            let gesture = mouse::parse(key);
            match keyboard::normalize(key) {
                Ok(key) => preview
                    .keys
                    .retain(|b| keyboard::normalize(&b.key).as_ref() == Ok(&key)),
                Err(_) if gesture.is_some() => preview.keys.clear(),
                Err(e) => return Err(invalid(e)),
            }
            mouse_preview
                .keys
                .retain(|b| gesture.is_some() && mouse::parse(&b.key) == gesture);
        }
        let unavailable: Vec<_> = preview
            .keys
            .iter()
            .filter(|b| !self.binding_available(b, mcp, &layers))
            .map(|b| &b.id)
            .collect();
        let mouse_unavailable: Vec<_> = mouse_preview
            .keys
            .iter()
            .filter(|b| {
                let command = b.command.as_str();
                if mouse::local(command).is_some() {
                    false
                } else if actions::resolve(command).is_some() {
                    !b.args.is_null() && !b.args.as_object().is_some_and(|args| args.is_empty())
                } else {
                    !self.registered_binding_available(b, mcp, false)
                }
            })
            .map(|b| &b.id)
            .collect();
        let catalog: Vec<_> = presets::builtins()
            .iter()
            .map(|p| (p, true))
            .chain(maps.custom.iter().map(|p| (p, false)))
            .map(|(p, builtin)| {
                json!({"id":p.id,"name":p.name,"schema":p.schema,"version":p.version,
                "reference":p.reference,"platform":p.platform,"base":p.base,"builtin":builtin})
            })
            .collect();
        let flatten = query.flatten.unwrap_or(false);
        let preset = if current {
            maps.export(&id, flatten)
        } else {
            maps.export_named(&id, flatten)
        }
        .map_err(invalid)?;
        Ok(
            json!({"settings_version":self.settings.version(),"active":maps.active,"presets":catalog,
            "active_mouse":maps.active_mouse(),"mouse_preview":mouse_preview,"mouse_unavailable":mouse_unavailable,
            "preset":preset,"preview":preview,"unavailable":unavailable,"keep_switches":keep}),
        )
    }

    pub(in crate::session) fn set_keymap(
        &mut self,
        write: api::KeymapWrite,
        mcp: bool,
    ) -> Outcome<Value> {
        use api::KeymapChange::*;
        self.settings
            .check_version(&write.settings_version)
            .map_err(|e| ("conflict", e))?;
        let mut desktop = self
            .settings
            .desktop()
            .cloned()
            .unwrap_or_else(|| json!({}));
        if !desktop.is_object() {
            return Err(invalid("Expected desktop settings."));
        }
        let mut maps = load(&desktop)?;
        match write.change {
            Save { preset } => maps.save(definition(preset)?),
            Clone {
                id,
                new_id,
                name,
                inherit,
            } => maps.clone_as(&id, &new_id, &name, inherit.unwrap_or(true)),
            Rename { id, name } => maps.rename(&id, &name),
            Switch {
                id,
                keep_switches,
                scope,
            } => {
                let scope = scope.unwrap_or(KeymapScope::Both);
                if scope != KeymapScope::Mouse {
                    maps.switch(&id, keep_switches.unwrap_or(maps.keep_switches))
                        .map_err(invalid)?;
                }
                if scope != KeymapScope::Keyboard {
                    maps.switch_mouse(&id).map_err(invalid)?;
                }
                Ok(())
            }
            Reset { binding, scope } => {
                let binding = binding.as_deref();
                match scope.unwrap_or(KeymapScope::Keyboard) {
                    KeymapScope::Keyboard => maps.reset(binding).map(drop),
                    KeymapScope::Mouse => maps.reset_mouse(binding).map(drop),
                    KeymapScope::Both => {
                        // A binding ID may exist on only one side of the preset.
                        let keyboard = maps.reset(binding);
                        let mouse = maps.reset_mouse(binding);
                        keyboard.or(mouse).map(drop)
                    }
                }
            }
            Replace { keys } => {
                let proposed = definition(json!({
                    "schema": presets::SCHEMA, "id":maps.active,
                    "name":"Active", "version":1, "keys":keys
                }))?;
                maps.capture(&proposed.keys)
            }
            ReplaceMouse { mouse } => {
                let proposed = definition(json!({
                    "schema": presets::SCHEMA, "id":maps.active_mouse(),
                    "name":"Active", "version":1, "keys":[], "mouse":mouse
                }))?;
                maps.capture_mouse(&proposed.mouse.unwrap_or_default())
            }
        }
        .map_err(invalid)?;
        desktop["keys"] = json!(maps.current().map_err(invalid)?);
        desktop["mouse_bindings"] = json!(maps.current_mouse().map_err(invalid)?);
        desktop["keymaps"] = json!(maps);
        self.prepare_keymaps(&mut desktop, true, mcp)?;
        self.settings
            .update(None, Some(desktop), None, None)
            .map_err(|e| ("settings", e))?;
        Ok(
            json!({"settings_version":self.settings.version(),"active":maps.active,"active_mouse":maps.active_mouse()}),
        )
    }

    // Old clients can still write a plain desktop. Once a preset library exists
    // a stale whole-desktop replacement must not silently delete it.
    pub(in crate::session) fn prepare_keymaps(
        &self,
        desktop: &mut Value,
        versioned: bool,
        mcp: bool,
    ) -> Outcome<()> {
        let old = self.settings.desktop().unwrap_or(&Value::Null);
        preserve_mouse(old, desktop);
        if desktop.get("keymaps").is_some() || old.get("keymaps").is_some() {
            if !versioned {
                return Err(invalid(
                    "Include settings_version from get_settings when writing keymaps.",
                ));
            }
            if desktop.get("keymaps").is_none() {
                if !desktop.is_object() {
                    return Err(invalid("Expected desktop settings."));
                }
                desktop["keymaps"] = old["keymaps"].clone();
            }
            let maps = load(desktop)?;
            maps.validate().map_err(invalid)?;
            let keys = maps.current().map_err(invalid)?;
            keyboard::validate(&keys, &layers(desktop)?).map_err(invalid)?;
            desktop["keys"] = json!(keys);
            desktop["mouse_bindings"] = json!(maps.current_mouse().map_err(invalid)?);
            desktop["keymaps"] = json!(maps);
        }
        if mcp {
            self.check_keymap_actions(old, desktop)?;
        }
        Ok(())
    }

    // Like MIDI mappings, an unchanged private action may pass through an
    // unrelated settings write. Adding or retargeting one needs MCP visibility.
    fn check_keymap_actions(&self, old: &Value, proposed: &Value) -> Outcome<()> {
        // On the first preset write, a sparse legacy mouse row gets a stable ID,
        // default fields and an entry in mouse_edits. Compare the same forms so
        // an unrelated keyboard edit does not look like a new private action.
        let mut migrated;
        let old = if old.get("keymaps").is_none()
            && old.get("mouse_bindings").is_some()
            && proposed.get("keymaps").is_some()
        {
            let mut maps = Presets::default();
            capture_desktop_mouse(&mut maps, old, None).map_err(invalid)?;
            migrated = old.clone();
            migrated["mouse_bindings"] = json!(maps.current_mouse().map_err(invalid)?);
            migrated["keymaps"] = json!(maps);
            &migrated
        } else {
            old
        };
        let check = |before: &Value, after: &Value| -> Outcome<()> {
            for b in after.as_array().into_iter().flatten() {
                if let Some(cmd) = b["command"].as_str()
                    && cmd.starts_with("user.")
                    && self.automation.registry.contains_key(cmd)
                    && !before.as_array().is_some_and(|rows| rows.contains(b))
                {
                    self.automation.describe(cmd, true)?;
                }
            }
            Ok(())
        };
        check(&old["keys"], &proposed["keys"])?;
        check(&old["mouse_bindings"], &proposed["mouse_bindings"])?;
        for layer in proposed["layers"].as_array().into_iter().flatten() {
            let prior = old["layers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|l| l["id"] == layer["id"])
                .unwrap_or(&Value::Null);
            check(&prior["bindings"], &layer["bindings"])?;
        }
        for p in proposed["keymaps"]["custom"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let prior = old["keymaps"]["custom"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|x| x["id"] == p["id"])
                .unwrap_or(&Value::Null);
            check(&prior["keys"], &p["keys"])?;
            check(&prior["mouse"], &p["mouse"])?;
        }
        for edits in ["edits", "mouse_edits"] {
            for (id, edit) in proposed["keymaps"][edits].as_object().into_iter().flatten() {
                check(&old["keymaps"][edits][id]["keys"], &edit["keys"])?;
            }
        }
        check(
            &old["keymaps"]["retained"],
            &proposed["keymaps"]["retained"],
        )
    }
}

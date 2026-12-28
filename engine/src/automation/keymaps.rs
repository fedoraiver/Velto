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
        let Ok(info) = self.automation.describe(command, mcp) else {
            return false;
        };
        if info["kind"] == "builtin" && info["handler"] != "timed_midi" {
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
        let key = query
            .key
            .as_deref()
            .map(keyboard::normalize)
            .transpose()
            .map_err(invalid)?;
        preview.keys.retain(|b| {
            query.binding.as_ref().is_none_or(|v| b.id == *v)
                && query.command.as_ref().is_none_or(|v| b.command == *v)
                && key
                    .as_ref()
                    .is_none_or(|v| keyboard::normalize(&b.key).as_ref() == Ok(v))
        });
        let unavailable: Vec<_> = preview
            .keys
            .iter()
            .filter(|b| !self.binding_available(b, mcp, &layers))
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
        let preset = maps
            .export(&id, query.flatten.unwrap_or(false))
            .map_err(invalid)?;
        Ok(
            json!({"settings_version":self.settings.version(),"active":maps.active,"presets":catalog,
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
            Switch { id, keep_switches } => maps
                .switch(&id, keep_switches.unwrap_or(maps.keep_switches))
                .map(drop),
            Reset { binding } => maps.reset(binding.as_deref()).map(drop),
            Replace { keys } => {
                let proposed = definition(json!({
                    "schema": presets::SCHEMA, "id":maps.active,
                    "name":"Active", "version":1, "keys":keys
                }))?;
                maps.capture(&proposed.keys)
            }
        }
        .map_err(invalid)?;
        desktop["keys"] = json!(maps.current().map_err(invalid)?);
        desktop["keymaps"] = json!(maps);
        self.prepare_keymaps(&mut desktop, true, mcp)?;
        self.settings
            .update(None, Some(desktop), None, None)
            .map_err(|e| ("settings", e))?;
        Ok(json!({"settings_version":self.settings.version(),"active":maps.active}))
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
        }
        for (id, edit) in proposed["keymaps"]["edits"]
            .as_object()
            .into_iter()
            .flatten()
        {
            check(&old["keymaps"]["edits"][id]["keys"], &edit["keys"])?;
        }
        check(
            &old["keymaps"]["retained"],
            &proposed["keymaps"]["retained"],
        )
    }
}

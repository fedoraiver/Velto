//! Cleanup uses the same complete, versioned desktop as a manual settings edit.
//! The start page and the theme importer never write to the settings file.
use super::{Desktop, theme::Theme};
use serde_json::{Value, json};
use velto_protocol::settings::Reader;

#[cfg(test)]
mod tests;

pub(super) fn prepare(reader: &Reader, desktop: &mut Value) -> Result<(), String> {
    reader.desktop_fields(desktop)?;
    // Appearance flattens Theme. Serde buffers the flattened fields, so first
    // visit the base on its own, then let Appearance read its two typed fields.
    if let Some(theme) = desktop.get_mut("theme") {
        let fields = theme
            .as_object_mut()
            .ok_or("Expected a theme settings object")?;
        let cursor = fields.remove("cursor");
        let panels = fields.remove("panel_overrides");
        reader.read::<Theme>(theme)?;
        if let Some(cursor) = cursor {
            theme["cursor"] = cursor;
        }
        if let Some(panels) = panels {
            theme["panel_overrides"] = panels;
        }
    }
    // Internally tagged variants are buffered too. Leave unknown tags for
    // the normal decoder to reject as invalid values.
    if let Some(interval) = desktop.pointer_mut("/curves/grid/interval") {
        match interval["kind"].as_str() {
            Some("note") => reader.retain(interval, &["kind", "denominator", "modifier"]),
            Some("milliseconds" | "beats") => reader.retain(interval, &["kind", "step"]),
            _ => {}
        }
    }
    Ok(())
}

/// Keep this state for the lifetime of the remote worker, across reconnects.
#[derive(Default)]
pub(crate) struct SettingsCleanup {
    source: Option<(String, String)>,
    failure: Option<String>,
}

fn source(result: &Value) -> Option<(&str, &str)> {
    let file = result["settings_file"].as_str()?;
    let version = result["settings_version"].as_str()?;
    let settings = &result["settings"];
    (!file.is_empty()
        && !version.is_empty()
        && result.get("settings_error") == Some(&Value::Null)
        && matches!(settings["language"].as_str(), Some("en" | "zh"))
        && settings["desktop"].is_object())
    .then_some((file, version))
}

impl SettingsCleanup {
    pub(crate) fn apply(
        &mut self,
        result: &mut Value,
        exchange: &mut impl FnMut(Value) -> Result<Value, String>,
    ) -> Result<(), String> {
        let Some((file, version)) = source(result) else {
            return Ok(());
        };
        if self
            .source
            .as_ref()
            .is_some_and(|(f, v)| f == file && v == version)
        {
            if let Some(error) = &self.failure {
                result["settings_error"] = json!(error);
            }
            return Ok(());
        }
        self.source = Some((file.to_owned(), version.to_owned()));
        self.failure = None;
        let mut candidate = result["settings"]["desktop"].clone();
        let reader = Reader::default();
        // A failed read is reported by the ordinary preferences event. Never
        // replace a malformed or redacted desktop with a fresh default.
        if Desktop::read(&reader, &mut candidate).is_err()
            || (!reader.changed() && result["settings_cleanup_pending"] != true)
        {
            return Ok(());
        }
        let request = json!({"op":"set_settings","desktop":candidate,"settings_version":version});
        let error = match exchange(request) {
            Ok(mut reply) => {
                let saved = &reply["result"];
                if reply["ok"] == true
                    && source(saved).is_some_and(|(f, v)| f == file && v != version)
                    && saved["settings_cleanup_pending"] != true
                {
                    result["settings"] = reply["result"]["settings"].take();
                    result["settings_version"] = reply["result"]["settings_version"].take();
                    if let Some(fields) = result.as_object_mut() {
                        fields.remove("settings_cleanup_pending");
                    }
                    return Ok(());
                }
                reply["error"]
                    .as_str()
                    .unwrap_or("The engine did not confirm the settings write.")
                    .to_owned()
            }
            Err(error) => {
                // The request may have reached the engine. Never replay it on
                // reconnect. The next sync will reveal the committed version.
                self.failure = Some(format!(
                    "Settings cleanup was not confirmed. Check the settings file and reconnect. {error}"
                ));
                return Err(error);
            }
        };
        let error = format!(
            "Could not clean settings. Check the settings file and write permissions, then reload. {error}"
        );
        result["settings_error"] = json!(error);
        self.failure = Some(error);
        Ok(())
    }
}

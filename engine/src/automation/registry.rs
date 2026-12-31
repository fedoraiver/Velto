//! Only an operator-selected local manifest can install executable actions.
use super::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    actions: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    name: String,
    description: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    when: String,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    expose_to_mcp: bool,
    #[serde(rename = "inputSchema")]
    schema: Option<Value>,
    path: Option<PathBuf>,
    sha256: Option<String>,
    edits: Option<Vec<Value>>,
    timeout_ms: Option<u64>,
    shortcut: Option<String>,
    panel: Option<Value>,
}
pub(super) struct Action {
    pub info: Value,
    pub source: Option<String>,
    pub edits: Vec<Value>,
    pub timeout: u64,
}
pub(super) type Catalog = BTreeMap<String, Action>;
pub(in crate::session) fn builtin() -> Catalog {
    let mut entries = Catalog::new();
    for tool in api::describe()["tools"].as_array().unwrap() {
        let op = tool["name"].as_str().unwrap();
        if op == "midi_input" {
            for info in super::super::midi_input::registry::descriptors(tool) {
                entries.insert(
                    info["id"].as_str().unwrap().to_owned(),
                    Action {
                        info,
                        source: None,
                        edits: vec![],
                        timeout: 0,
                    },
                );
            }
            continue;
        }
        // Management operations cannot be invoked through aliases or nested actions.
        if !matches!(
            op,
            "play"
                | "pause"
                | "stop"
                | "loop"
                | "seek"
                | "select"
                | "set_transport"
                | "edit_note"
                | "edit_track"
                | "edit_routing"
                | "list_plugin_devices"
                | "list_plugin_editors"
                | "set_instrument_parts"
                | "edit_network"
                | "edit_plugin_device"
                | "edit_clip"
                | "edit_media"
                | "check_media"
                | "prepare_media"
                | "read_media_peaks"
                | "edit_time_map"
                | "convert_time"
                | "set_tempo"
                | "persist_project_id"
                | "list_resources"
                | "reuse_resource"
                | "protect_resource"
                | "preview_purge_unused_data"
                | "purge_unused_data"
                | "set_track"
                | "set_key_map"
                | "get_parameter"
                | "set_parameter"
                | "edit_plugin_parameter"
                | "edit_automation"
                | "edit_curves"
                | "sample_curve"
                | "preview_curve_import"
                | "preview_curve_transform"
                | "export_curve"
                | "undo"
                | "redo"
                | "list_transactions"
                | "list_commits"
                | "revert_transaction"
                | "revert_commit"
                | "validate"
                | "source_language"
                | "get"
                | "source"
                | "status"
                | "apply"
                | "replace"
                | "import_midi"
                | "import_midi_controls"
                | "export_wav"
                | "queue_exports"
                | "consolidate"
                | "freeze_track"
                | "thaw_track"
                | "cancel_export"
                | "retry_export"
                | "export_midi"
                | "collect_project"
                | "pack_project"
                | "list_backups"
                | "recover_backup"
                | "list_templates"
                | "save_template"
                | "new_from_template"
                | "get_settings"
                | "get_keymaps"
                | "set_keymap"
                | "list_audio_devices"
                | "configure_audio"
                | "set_audio_input"
                | "audio_recording"
                | "set_settings"
                | "transaction"
                | "midi_recording"
                | "preview_transaction"
                | "query"
                | "get_context"
        ) {
            continue;
        }
        let id = if op == "midi_recording" {
            "midi.recording".to_owned()
        } else {
            format!("velto.{op}")
        };
        let (category, permission, undo) = match op {
            "midi_recording" => ("MIDI", "project.write", "single_on_commit"),
            "play" | "pause" | "stop" | "loop" | "seek" | "select" | "set_transport" => {
                ("Transport", "transport.write", "session")
            }
            "edit_note"
            | "edit_track"
            | "edit_media"
            | "edit_routing"
            | "edit_clip"
            | "edit_time_map"
            | "set_tempo"
            | "set_track"
            | "set_key_map"
            | "set_parameter"
            | "edit_automation"
            | "edit_curves"
            | "persist_project_id"
            | "apply"
            | "replace"
            | "transaction"
            | "import_midi"
            | "import_midi_controls" => ("Edit", "project.write", "single"),
            "reuse_resource"
            | "set_instrument_parts"
            | "edit_network"
            | "edit_plugin_device"
            | "edit_plugin_parameter" => ("Edit", "project.write", "single"),
            "protect_resource" => ("Edit", "project.write", "none"),
            "purge_unused_data" => ("Edit", "resources.purge", "none"),
            "revert_transaction" | "revert_commit" => ("History", "project.write", "single"),
            "undo" | "redo" => ("History", "project.write", "history"),
            "list_templates" => ("File", "templates.read", "none"),
            "list_backups" => ("File", "backups.read", "none"),
            "recover_backup" => ("File", "files.write", "external"),
            "check_media" | "read_media_peaks" => ("File", "media.read", "none"),
            "prepare_media" => ("File", "media.read", "session"),
            "consolidate" | "freeze_track" => ("Edit", "project.write", "single_on_commit"),
            "thaw_track" => ("Edit", "project.write", "single"),
            "save_template" => ("File", "templates.write", "external"),
            "new_from_template" => ("File", "files.write", "external"),
            "export_wav" | "queue_exports" | "cancel_export" | "retry_export" => {
                ("File", "exports.write", "external")
            }
            "collect_project" | "pack_project" | "export_midi" | "export_curve" => {
                ("File", "files.write", "external")
            }
            "set_settings" => ("Settings", "settings.write", "external"),
            "get_keymaps" => ("Keyboard", "ui.read", "none"),
            "set_keymap" => ("Keyboard", "keyboard.write", "external"),
            "list_audio_devices" => ("Audio", "devices.read", "none"),
            "configure_audio" => ("Audio", "devices.write", "external"),
            "set_audio_input" => ("Audio", "audio.input", "session"),
            "audio_recording" => ("Audio", "audio.record", "single_on_commit"),
            _ => ("Read", "project.read", "none"),
        };
        let permissions = match op {
            "list_plugin_devices" | "list_plugin_editors" => vec![permission, "plugins.read"],
            "set_instrument_parts"
            | "edit_network"
            | "edit_plugin_device"
            | "edit_plugin_parameter" => {
                vec![permission, "plugins.write"]
            }
            "audio_recording" => vec![
                permission,
                "audio.input",
                "devices.read",
                "project.write",
                "files.write",
                "actions.invoke",
            ],
            "midi_recording" => vec![permission, "midi.write", "actions.invoke"],
            "save_template" | "export_curve" | "reuse_resource" | "protect_resource" => {
                vec![permission, "project.read"]
            }
            "check_media" => vec![permission, "project.read", "actions.invoke"],
            "prepare_media" | "read_media_peaks" => {
                vec![permission, "project.read", "files.read", "actions.invoke"]
            }
            "collect_project" | "pack_project" => vec![
                permission,
                "project.read",
                "media.read",
                "plugins.read",
                "files.read",
                "actions.invoke",
            ],
            "thaw_track" => vec![permission, "project.read", "actions.invoke"],
            "consolidate" | "freeze_track" => vec![
                permission,
                "project.read",
                "media.read",
                "files.read",
                "files.write",
                "exports.write",
                "actions.invoke",
            ],
            "preview_curve_import" => vec![permission, "files.read"],
            "new_from_template" => vec![permission, "templates.read"],
            "recover_backup" => vec![permission, "backups.read", "actions.invoke"],
            "preview_purge_unused_data" => vec![permission, "backups.read", "actions.invoke"],
            "purge_unused_data" => vec![
                permission,
                "project.read",
                "project.write",
                "backups.read",
                "actions.invoke",
            ],
            _ => vec![permission],
        };
        let handler = if op == "set_keymap" { "keyboard" } else { op };
        let info = json!({"id":id,"name":op,"kind":"builtin","handler":handler,"category":category,"description":tool["description"],"inputSchema":tool["inputSchema"],"when":"","permissions":permissions,"undo":undo,"expose_to_mcp":true});
        entries.insert(
            id,
            Action {
                info,
                source: None,
                edits: vec![],
                timeout: 0,
            },
        );
    }
    entries.insert(
        crate::model::TAP_TEMPO.into(),
        Action {
            info: super::tap_tempo::descriptor(),
            source: None,
            edits: vec![],
            timeout: 0,
        },
    );
    for info in keyboard::descriptors()
        .into_iter()
        .chain(timed_midi::descriptors())
        .chain(common_edits::descriptors())
        .chain([common_edits::clear_mute_solo_descriptor()])
        .chain(common_edits::clipboard::descriptors())
    {
        entries.insert(
            info["id"].as_str().unwrap().to_owned(),
            Action {
                info,
                source: None,
                edits: vec![],
                timeout: 0,
            },
        );
    }
    entries
}

pub(super) fn descriptor(
    id: &str,
    handler: &str,
    permission: &str,
    description: &str,
    properties: Value,
    required: &[&str],
) -> Value {
    json!({"id":id,"handler":handler,"name":id,"kind":"builtin","expose_to_mcp":true,
        "category": if handler=="keyboard" {"Keyboard"} else {"MIDI"}, "when":"",
        "undo":if permission=="keyboard.write" {"external"} else {"session"},
        "permissions":[permission],"description":description,
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
}
fn bounded(path: &Path, max: u64) -> Result<String, String> {
    use std::io::Read;
    let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !file.metadata().is_ok_and(|m| m.is_file() && m.len() <= max) {
        return Err("Expected a bounded regular file".into());
    }
    let mut text = String::new();
    file.take(max + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() > max as usize {
        return Err("File grew while loading".into());
    }
    Ok(text)
}
pub(in crate::session) fn load(path: &Path) -> Result<(Catalog, String), String> {
    let raw = bounded(path, 512 * 1024)?;
    let m: Manifest =
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    if m.actions.len() > 128 {
        return Err("At most 128 user actions can be installed".into());
    }
    let mut catalog = builtin();
    for entry in m.actions {
        if !entry.id.starts_with("user.")
            || entry.id.len() <= 5
            || entry.id.len() > 96
            || !entry
                .id
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || b"._-".contains(&v))
            || catalog.contains_key(&entry.id)
        {
            return Err(format!("Invalid or duplicate user action ID: {}", entry.id));
        }
        if entry
            .permissions
            .iter()
            .any(|s| !PERMISSIONS.contains(&s.as_str()))
        {
            return Err(format!("Unknown permission for {}", entry.id));
        }
        crate::model::conditions::validate(&entry.when)?;
        let schema = entry.schema.unwrap_or_else(
            || json!({"type":"object","properties":{},"additionalProperties":false}),
        );
        if schema["type"] != "object" || schema.get("properties").is_some_and(|p| !p.is_object()) {
            return Err("An action input schema must describe an object".into());
        }
        let (kind, source, edits) = match (entry.path, entry.edits) {
            (Some(script), None) => {
                let file = path.parent().unwrap().join(script);
                let text = bounded(&file, 256 * 1024)?;
                let digest = format!("{:x}", Sha256::digest(text.as_bytes()));
                if entry.sha256.as_deref() != Some(digest.as_str()) {
                    return Err(format!(
                        "Script approval mismatch for {}. Review its contents before updating the manifest.",
                        entry.id
                    ));
                }
                ("script", Some(text), Vec::new())
            }
            (None, Some(edits)) if !edits.is_empty() => ("macro", None, edits),
            _ => {
                return Err(
                    "Each action needs a pinned Python path or a nonempty edits array.".into(),
                );
            }
        };
        let timeout = entry.timeout_ms.unwrap_or(5000).clamp(50, 60000);
        let undo = if entry.permissions.iter().any(|p| {
            matches!(
                p.as_str(),
                "templates.write"
                    | "files.write"
                    | "keyboard.write"
                    | "devices.write"
                    | "resources.purge"
            )
        }) {
            "external"
        } else if entry.permissions.iter().any(|p| p == "project.write") {
            "single"
        } else if entry.permissions.iter().any(|p| p == "audio.input") {
            "session"
        } else {
            "none"
        };
        let info = json!({"name":entry.name,"id":entry.id,"category":entry.category,"kind":kind,
            "handler":if kind=="script"{"python"}else{"transaction"},"description":entry.description,
            "inputSchema":schema,"permissions":entry.permissions,"when":entry.when,"shortcut":entry.shortcut,
            "expose_to_mcp":entry.expose_to_mcp,"undo":undo,"panel":entry.panel});
        catalog.insert(
            entry.id,
            Action {
                info,
                source,
                edits,
                timeout,
            },
        );
    }
    Ok((catalog, format!("{:x}", Sha256::digest(raw))))
}
pub(in crate::session) fn check_args(schema: &Value, args: &Value) -> Outcome<()> {
    let obj = args
        .as_object()
        .ok_or_else(|| invalid("Expected an arguments object"))?;
    if let Some(keys) = schema["required"].as_array() {
        for key in keys {
            if !obj.contains_key(key.as_str().unwrap_or_default()) {
                return Err(invalid(format!("Missing argument {key}")));
            }
        }
    }
    for (key, v) in obj {
        let rule = &schema["properties"][key];
        let valid = match rule["type"].as_str() {
            Some("integer") => v.is_i64() || v.is_u64(),
            Some("number") => v.is_number(),
            Some("boolean") => v.is_boolean(),
            Some("string") => v.is_string(),
            Some("array") => v.is_array(),
            Some("object") => v.is_object(),
            _ => false,
        };
        if !valid
            || rule["enum"].as_array().is_some_and(|a| !a.contains(v))
            || v.as_f64().is_some_and(|n| {
                rule["minimum"].as_f64().is_some_and(|lo| n < lo)
                    || rule["maximum"].as_f64().is_some_and(|hi| n > hi)
            })
        {
            return Err(invalid(format!("Invalid argument {key}")));
        }
    }
    Ok(())
}
impl Runtime {
    pub(in crate::session) fn list(&self, mcp: bool) -> Value {
        let items: Vec<_> = self
            .registry
            .values()
            .filter(|a| !mcp || a.info["expose_to_mcp"] == true)
            .map(|a| &a.info)
            .collect();
        json!({"actions":items,"catalog":self.catalog,"error":self.registry_error})
    }
    pub(in crate::session) fn describe(&self, id: &str, mcp: bool) -> Outcome<Value> {
        self.registry
            .get(id)
            .filter(|a| !mcp || a.info["expose_to_mcp"] == true)
            .map(|a| a.info.clone())
            .ok_or_else(denied)
    }
    pub(in crate::session) fn mcp_tools(&self) -> Value {
        let tools:Vec<_>=self.registry.values().map(|v|&v.info)
            .filter(|v|v["expose_to_mcp"]==true)
            .filter(|v|v["kind"]!="builtin" || matches!(v["handler"].as_str(),Some("keyboard"|"timed_midi"|"workspace"|"project_edit"|"selection_edit"|"note_clipboard")))
            .map(|v|json!({"name":v["id"],"description":v["description"],"inputSchema":v["inputSchema"]}))
            .collect();
        json!(tools)
    }
    pub(in crate::session) fn load_manifest(&mut self, path: PathBuf) -> Result<(), String> {
        let (registry, stamp) = load(&path)?;
        self.path = Some(path);
        if self.stamp != stamp || self.registry_error.is_some() {
            self.registry = registry;
            self.catalog += 1;
            self.stamp = stamp;
            self.registry_error = None;
            self.emit("registry", "engine", json!({"catalog":self.catalog}));
        }
        Ok(())
    }
}

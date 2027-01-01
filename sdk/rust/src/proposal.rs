use crate::{Context, Result};
use serde::Serialize;
use serde_json::{Value, json};

const MAX_EDITS: usize = 4096;
const MAX_ACTIONS: usize = 64;
const MAX_LOG_LINES: usize = 64;
const MAX_LOG_CHARS: usize = 512;

#[derive(Default, Serialize)]
pub(crate) struct Reply {
    pub(crate) result: Value,
    edits: Vec<Value>,
    actions: Vec<Action>,
    logs: Vec<String>,
}

#[derive(Serialize)]
struct Action {
    id: String,
    arguments: Value,
}

/// A proposal has no live effects. The host can preview or reject it and
/// commits accepted project edits as a single undo step.
pub struct Proposal<'a> {
    pub(crate) context: &'a Context,
    pub(crate) reply: Reply,
}

impl Proposal<'_> {
    /// Append this group only on success. All successful groups share the
    /// same invocation revision and the same total edit budget.
    pub fn transaction(
        &mut self,
        build: impl FnOnce(&mut Transaction) -> Result<()>,
    ) -> Result<()> {
        self.context.require("project.write")?;
        let mut tx = Transaction {
            edits: Vec::new(),
            limit: MAX_EDITS - self.reply.edits.len(),
        };
        build(&mut tx)?;
        self.reply.edits.extend(tx.edits);
        Ok(())
    }

    /// Queue a public action. Dedicated handlers have their own base grants.
    /// The engine checks all target-specific grants, arguments and combinations.
    pub fn invoke(&mut self, id: &str, arguments: Value) -> Result<()> {
        if id.trim().is_empty() || !arguments.is_object() {
            return Err("Expected an action ID and an arguments object.".into());
        }
        let permission = match id {
            "velto.play"
            | "velto.pause"
            | "velto.stop"
            | "velto.loop"
            | "velto.seek"
            | "velto.select"
            | "velto.set_transport"
            | "velto.reset_levels" => "transport.write",
            "ui.show_panel" | "ui.set_tool" | "ui.piano_overlay" | "keyboard.activate_layer" => {
                "ui.write"
            }
            "keyboard.create_layer" | "keyboard.bind" | "velto.set_keymap" => "keyboard.write",
            "midi.play_note" | "midi.cancel" => "midi.write",
            "velto.save_template" => "templates.write",
            "velto.new_from_template" => "files.write",
            "velto.edit_note"
            | "velto.edit_track"
            | "velto.edit_mix_snapshot"
            | "velto.edit_track_version"
            | "velto.edit_parameter_macro"
            | "velto.edit_modulation"
            | "velto.edit_vca"
            | "velto.edit_media"
            | "velto.edit_network"
            | "velto.edit_routing"
            | "velto.set_instrument_parts"
            | "velto.edit_plugin_device"
            | "velto.edit_plugin_parameter"
            | "velto.edit_clip"
            | "velto.edit_time_map"
            | "velto.set_tempo"
            | "velto.set_track"
            | "velto.set_key_map"
            | "velto.set_midi_chain"
            | "velto.set_parameter"
            | "velto.edit_automation"
            | "velto.edit_curves"
            | "velto.persist_project_id" => "project.write",
            _ => "actions.invoke",
        };
        self.context.require(permission)?;
        if self.reply.actions.len() >= MAX_ACTIONS {
            return Err("An invocation can propose at most 64 actions.".into());
        }
        self.reply.actions.push(Action {
            id: id.into(),
            arguments,
        });
        Ok(())
    }

    pub fn log(&mut self, message: &str) {
        if self.reply.logs.len() < MAX_LOG_LINES {
            self.reply
                .logs
                .push(message.chars().take(MAX_LOG_CHARS).collect());
        }
    }
}

/// A group of project commands. The host supplies the revision at completion.
pub struct Transaction {
    edits: Vec<Value>,
    limit: usize,
}

impl Transaction {
    pub fn edit(&mut self, op: &str, mut fields: Value) -> Result<()> {
        let Some(object) = fields.as_object_mut() else {
            return Err("Expected an edit fields object.".into());
        };
        if op.trim().is_empty() || object.contains_key("op") || object.contains_key("revision") {
            return Err("Supply an operation and omit op and revision from its fields.".into());
        }
        if self.edits.len() >= self.limit {
            return Err("An invocation can propose at most 4096 edits.".into());
        }
        object.insert("op".into(), op.into());
        self.edits.push(fields);
        Ok(())
    }

    pub fn rename_track(&mut self, track: &str, name: &str) -> Result<()> {
        if track.trim().is_empty() {
            return Err("Expected a track ID.".into());
        }
        if name.trim().is_empty() || name.contains(['\n', '\r']) {
            return Err("A track name must be nonempty and fit on one line.".into());
        }
        self.edit(
            "edit_track",
            json!({"action": "update", "track": track, "name": name}),
        )
    }
}

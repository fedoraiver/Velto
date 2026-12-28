//! Project the common tool schema onto the fixed Action Registry commands.
use crate::model::live::MidiAction;
use serde_json::{Value, json};

pub(in super::super) fn descriptors(tool: &Value) -> Vec<Value> {
    use MidiAction::*;
    let mut entries = vec![];
    for action in [
        None,
        Some(NoteOn),
        Some(NoteOff),
        Some(Panic),
        Some(Chord),
        Some(Cc),
        Some(ProgramChange),
        Some(PitchBend),
        Some(Aftertouch),
        Some(Sustain),
    ] {
        let name = action.map_or(json!("note"), |a| json!(a));
        let id = format!("midi.{}", name.as_str().unwrap());
        let mut schema = tool["inputSchema"].clone();
        let properties = schema["properties"].as_object_mut().unwrap();
        let description = match action {
            None => "Start or release a live note. The default action is note_on.",
            Some(NoteOn) => {
                "Start a live note on tracks or connected, locally approved MIDI outputs."
            }
            Some(NoteOff) => "Release the original note, chord or control on this connection.",
            Some(Panic) => {
                "Clear live input for a source on this connection, optionally in one window."
            }
            Some(Chord) => "Hold one or more distinct pitches under one trigger.",
            Some(Cc) => "Set a controller. Supply release_value for a momentary control.",
            Some(ProgramChange) => "Set the live instrument program for subsequent notes.",
            Some(PitchBend) => "Bend pitch from -8192 to 8191. Release returns to center.",
            Some(Aftertouch) => "Apply channel pressure from 0 to 127. Release returns to zero.",
            Some(Sustain) => "Hold the sustain pedal until this trigger is released.",
        };
        let mut required = vec!["source"];
        if let Some(action) = action {
            let attack = !matches!(action, NoteOff | Panic);
            if action != Panic {
                required.extend(["window", "trigger_id"]);
            }
            properties.retain(|k, _| {
                matches!(k.as_str(), "source" | "window" | "time_us")
                    || (action != Panic && k == "trigger_id")
                    || (attack && matches!(k.as_str(), "channel" | "target" | "targets"))
                    || action.fields().contains(&k.as_str())
            });
            if matches!(action, Cc | Aftertouch) {
                properties["value"]["minimum"] = json!(0);
                properties["value"]["maximum"] = json!(127);
            }
            if attack {
                required.push("channel");
                required.extend(
                    action
                        .fields()
                        .iter()
                        .copied()
                        .filter(|k| *k != "release_value"),
                );
                schema["oneOf"] = json!([{"required":["target"]},{"required":["targets"]}]);
            }
        } else {
            properties.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "action"
                        | "time_us"
                        | "source"
                        | "window"
                        | "trigger_id"
                        | "channel"
                        | "target"
                        | "targets"
                        | "note"
                        | "velocity"
                )
            });
            properties["action"]["enum"] = json!(["note_on", "note_off", "panic"]);
        }
        schema["required"] = json!(required);
        entries.push(
            json!({"id":id,"name":id,"kind":"builtin","handler":"midi_input",
            "category":"MIDI","description":description,"inputSchema":schema,"when":"",
            "permissions":["transport.write"],"undo":"session","expose_to_mcp":true}),
        );
    }
    entries
}

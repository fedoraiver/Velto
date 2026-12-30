//! Clipboard data belongs to the caller. Only a successful cut returns its payload.
use super::*;
use crate::model::{
    Clip,
    keyboard::actions::NOTE_CLIPBOARD,
    note_clipboard::{ClipboardNote, MAX_NOTES, NoteClipboard},
};
use Action::{CopyNotes, CutNotes, PasteNotes};

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Paste {
    clipboard: NoteClipboard,
    /// Absolute project beat. Defaults to the time selection start, then the playhead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "f64", range(min = 0))]
    beat: Option<f64>,
}

pub(in crate::session::automation) fn descriptors() -> impl Iterator<Item = Value> {
    NOTE_CLIPBOARD.iter().map(|&action| {
        let mut permissions = vec!["actions.invoke", "selection.read", "project.read"];
        if action != CopyNotes {
            permissions.push("project.write");
        }
        let detail = match action {
            CopyNotes => "Return selected MIDI occurrences as a version 1 clipboard with beat offsets, lengths, pitches and velocities.",
            CutNotes => "Delete selected MIDI occurrences in one instance and return their version 1 clipboard on success.",
            PasteNotes => "Add clipboard notes to one MIDI instance at beat, time selection start or playhead. All notes must fit.",
            _ => unreachable!(),
        };
        let (schema, when) = if action == PasteNotes {
            let schema = schemars::generate::SchemaSettings::default()
                .with(|s| s.inline_subschemas = true)
                .into_generator()
                .into_root_schema_for::<Paste>();
            (json!(schema), "pianoRollFocus && clipSelected")
        } else {
            (json!({"type":"object","additionalProperties":false,"properties":{}}), "pianoRollFocus && notesSelected")
        };
        json!({"id":action.id(),"name":action.name(),"kind":"builtin","expose_to_mcp":true,
            "handler":"note_clipboard","category":"Edit","when":when,
            "description":format!("{detail} Use the focused piano roll or execute_action with revision and selection (track, clip and note_ids for copy or cut). No system clipboard access."),
            "permissions":permissions,"undo":if action == CopyNotes {"none"} else {"single"},
            "inputSchema":schema})
    })
}

pub(super) struct Piano {
    selected: bool,
    start: Option<f64>,
}

// A range alone may resolve to every intersecting note. It is a paste anchor,
// never sufficient evidence that those notes were selected for a cut.
impl Piano {
    pub(super) fn single_clip(input: &Value) -> Option<Self> {
        (input["track"].is_string()
            && input["clip"].is_string()
            && input["tracks"].is_null()
            && input["clip_uids"].is_null())
        .then(|| Self {
            selected: input["note_ids"].is_array(),
            start: input["range"]["start"].as_f64(),
        })
    }

    pub(super) fn focused(view: &Value) -> Option<Self> {
        if view["panel"] != "piano" || view["windowFocus"] != true || check_input(view).is_err() {
            return None;
        }
        Self::single_clip(view)
    }
}

fn copy(clip: &Clip, ids: &HashSet<String>) -> Outcome<NoteClipboard> {
    if !(1..=MAX_NOTES).contains(&ids.len()) {
        return Err(invalid("Select 1 to 8192 MIDI notes."));
    }
    let selected = clip.notes.iter().filter(|n| ids.contains(&n.id));
    let first = selected
        .clone()
        .map(|n| n.start)
        .fold(f64::INFINITY, f64::min);
    let notes = selected
        .map(|n| ClipboardNote {
            offset: n.start - first,
            length: n.length,
            midi: n.midi,
            velocity: n.velocity,
        })
        .collect::<Vec<_>>();
    if notes.len() != ids.len() {
        return Err(invalid("All notes must belong to the selected MIDI clip."));
    }
    let data = NoteClipboard { version: 1, notes };
    data.validate().map_err(invalid)?;
    Ok(data)
}

impl Session {
    pub(in crate::session::automation) fn note_action(
        &mut self,
        cause: &events::Cause,
        action: Action,
        arguments: &Value,
        targets: &Targets,
        playhead: Option<f64>,
    ) -> Outcome<Value> {
        self.check(self.doc.revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let piano = targets.piano.as_ref().ok_or((
            "unavailable",
            "Focus a single MIDI clip in the piano roll.".into(),
        ))?;
        let (track, clip) = self
            .project()?
            .tracks
            .iter()
            .filter(|t| targets.tracks.contains(&t.id))
            .flat_map(|t| t.clips.iter().map(move |c| (t, c)))
            .find(|(_, c)| c.media.is_none() && targets.clips.contains(&c.uid))
            .ok_or_else(|| invalid("Select a MIDI clip."))?;
        let revision = self.doc.revision;
        let mut payload = None;
        let edits = match action {
            CopyNotes | CutNotes => {
                let ids = targets
                    .notes
                    .as_ref()
                    .filter(|_| piano.selected)
                    .ok_or_else(|| invalid("Select MIDI notes by occurrence ID."))?;
                let data = copy(clip, ids)?;
                if action == CopyNotes {
                    self.verify_source()?;
                    return Ok(json!({"revision":revision,"clipboard":data}));
                }
                payload = Some(data);
                vec![
                    json!({"op":"edit_note","action":"delete","scope":"instance",
                    "track":track.id,"clip":clip.uid,"note_ids":ids}),
                ]
            }
            PasteNotes => {
                let paste: Paste = serde_json::from_value(arguments.clone())
                    .map_err(|e| invalid(e.to_string()))?;
                paste.clipboard.validate().map_err(invalid)?;
                let anchor =
                    paste.beat.or(piano.start).or(playhead).ok_or_else(denied)? - clip.start;
                let mut edits = Vec::with_capacity(paste.clipboard.notes.len());
                for note in paste.clipboard.notes {
                    let start = anchor + note.offset;
                    if !(0.0..clip.length).contains(&start)
                        || start + note.length > clip.length + 1e-10
                        || start + note.length <= start
                    {
                        return Err(invalid(
                            "All pasted notes must fit inside the selected clip.",
                        ));
                    }
                    edits.push(json!({"op":"edit_note","action":"add","scope":"instance",
                        "track":track.id,"clip":clip.uid,"start":start,"length":note.length,
                        "midi":note.midi,"velocity":note.velocity}));
                }
                edits
            }
            _ => return Err(denied()),
        };
        let mut result = self.command_events(
            Command::Transaction {
                name: None,
                revision,
                edits,
            },
            cause,
        )?;
        if let Some(data) = payload {
            result["clipboard"] = json!(data);
        }
        Ok(result)
    }
}

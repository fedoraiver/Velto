//! Resolve action targets once, before a trusted worker can outlive its selection.
use super::*;
use crate::model::{
    Project,
    keyboard::actions::{Action, SELECTION_EDITS, WORKSPACE_ACTIONS},
};
use std::collections::HashSet;

pub(super) mod clipboard;
mod wrapper;

const EDIT_GRANTS: &[&str] = &["actions.invoke", "selection.read", "project.write"];

pub(super) fn needs_targets(info: &Value) -> bool {
    has(info, "selection.read")
        && has(info, "actions.invoke")
        && (has(info, "project.write") || has(info, "project.read"))
}

pub(super) fn descriptors() -> impl Iterator<Item = Value> {
    WORKSPACE_ACTIONS.iter().chain(SELECTION_EDITS).map(|&a| {
        if a.is_wrapper() {
            return wrapper::descriptor(a);
        }
        let edit = SELECTION_EDITS.contains(&a);
        let grants: &[&str] = if edit {
            EDIT_GRANTS
        } else if a == Action::Deselect {
            &["actions.invoke", "ui.write", "transport.write"]
        } else {
            &["actions.invoke", "ui.write"]
        };
        let detail = match a {
            Action::OctaveUp | Action::OctaveDown => "Shift selected notes or MIDI clips by 12 semitones in one undo step.",
            Action::ToggleMute | Action::ToggleSolo => "Invert each selected track's switch in one undo step.",
            Action::Deselect => "Clear the note or time selection and release the focused clip in Arrangement.",
            Action::ZoomSelection => "Fit the selected notes, time range or clip in the focused editor.",
            Action::ToggleDraw => "Switch between Draw and Select.",
            Action::ToggleSnap => "Turn grid snapping off or restore the previous grid.",
            _ => "Show a hidden or background panel, or hide it if visible. Disabled panels stay disabled.",
        };
        let target = if edit {
            "Use the current desktop selection or supply execute_action.revision and selection."
        } else {
            "Requires a current desktop view. Use execute_action.window to target a specific window."
        };
        json!({"id":a.id(),"name":a.name(),"kind":"builtin","expose_to_mcp":true,
            "handler":if edit {"selection_edit"} else {"workspace"},
            "category":if edit {"Edit"} else {"Workspace"},
            "description":format!("{}. {detail} {target}",a.name()),"when":if edit {"hasProject"} else {""},
            "permissions":grants,"undo":if edit {"single"} else {"session"},
            "inputSchema":{"type":"object","additionalProperties":false,"properties":{}}})
    })
}

pub(super) struct Scope {
    explicit_notes: Option<bool>,
    piano: Option<clipboard::Piano>,
}

impl Scope {
    pub(super) fn new(selection: Option<&Value>) -> Self {
        Self {
            explicit_notes: selection.map(|s| s["note_ids"].is_array() || !s["range"].is_null()),
            piano: selection.and_then(clipboard::Piano::single_clip),
        }
    }

    pub(super) fn targets(self, resolved: &Value, view: &Value) -> Targets {
        // A piano roll with no selected notes must never transpose the whole clip.
        // Conversely, Arrangement can have a focused clip and inactive piano notes.
        let marquee = view["tracks"].is_array();
        if self.explicit_notes.is_none() && view["panel"] == "piano" && marquee {
            return Targets {
                tracks: view["track"]
                    .as_str()
                    .map(str::to_owned)
                    .into_iter()
                    .collect(),
                clips: HashSet::new(),
                notes: None,
                piano: None,
            };
        }
        let notes = self
            .explicit_notes
            .unwrap_or_else(|| match view["panel"].as_str() {
                Some("piano") => true,
                Some("arrangement") => marquee && !view["range"].is_null(),
                _ => {
                    !view["range"].is_null()
                        || view["note_ids"]
                            .as_array()
                            .is_some_and(|ids| !ids.is_empty())
                }
            });
        let ids = |field: &str| {
            resolved[field]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        };
        Targets {
            tracks: ids("tracks"),
            clips: ids("clip_uids"),
            notes: notes.then(|| ids("note_ids")),
            piano: if self.explicit_notes.is_some() {
                self.piano
            } else {
                clipboard::Piano::focused(view)
            },
        }
    }
}

pub(super) struct Targets {
    tracks: HashSet<String>,
    clips: HashSet<String>,
    notes: Option<HashSet<String>>,
    piano: Option<clipboard::Piano>,
}

impl Targets {
    pub(super) fn edits(&self, project: &Project, action: Action) -> Outcome<Vec<Value>> {
        let mut edits = Vec::new();
        for t in project
            .tracks
            .iter()
            .filter(|t| self.tracks.contains(&t.id))
        {
            let shift: i16 = match action {
                Action::ToggleMute | Action::ToggleSolo => {
                    let (key, value) = if action == Action::ToggleMute {
                        ("mute", !t.mute)
                    } else {
                        ("solo", !t.solo)
                    };
                    edits.push(json!({"op":"set_track","track":t.id,(key):value}));
                    continue;
                }
                Action::OctaveUp => 12,
                Action::OctaveDown => -12,
                _ => return Err(denied()),
            };
            for clip in t
                .clips
                .iter()
                .filter(|c| c.media.is_none() && self.clips.contains(&c.uid))
            {
                if let Some(ids) = &self.notes {
                    let mut selected = clip.notes.iter().filter(|n| ids.contains(&n.id)).peekable();
                    let Some(first) = selected.peek() else {
                        continue;
                    };
                    let pitch = i16::from(first.midi) + shift;
                    if !(0..=127).contains(&pitch) {
                        return Err(invalid("Octave shift exceeds MIDI pitch range."));
                    }
                    let note_ids: Vec<_> = selected.map(|n| &n.id).collect();
                    edits.push(json!({"op":"edit_note","action":"update","track":t.id,
                        "clip":clip.uid,"note_ids":note_ids,"midi":pitch}));
                } else {
                    edits.push(json!({"op":"edit_clip","action":"update","track":t.id,
                        "clip":clip.uid,"transpose":shift}));
                }
            }
        }
        if edits.is_empty() {
            return Err((
                "unavailable",
                "No applicable selection for this action.".into(),
            ));
        }
        Ok(edits)
    }
}

fn check_input(view: &Value) -> Outcome<()> {
    if view["textInputFocus"] == true || view["terminalFocus"] == true {
        return Err(("unavailable", "The desktop is editing text.".into()));
    }
    Ok(())
}

impl Session {
    pub(super) fn edit_targets(
        &self,
        window: Option<&str>,
        ui: Option<Value>,
        selection: Option<Value>,
        revision: Option<u64>,
    ) -> Outcome<Targets> {
        let scope = Scope::new(selection.as_ref());
        if ui
            .as_ref()
            .is_some_and(|v| v["revision"] != self.doc.revision)
        {
            return Err(super::super::conflict());
        }
        let view = match (selection.as_ref(), ui.as_ref()) {
            (Some(_), _) if revision.is_none() => {
                return Err(invalid("Supply revision with an explicit selection."));
            }
            (Some(_), _) => &Value::Null,
            (_, Some(view)) => view,
            _ if self.contexts.connection().is_some() => {
                self.context_view(window).unwrap_or(&Value::Null)
            }
            _ => self.require_window(window)?,
        };
        check_input(view)?;
        let selection = selection.or_else(|| {
            self.contexts
                .connection()
                .and_then(|_| self.selection_fallback(view))
        });
        let resolved = selection::resolve(self.doc.project.as_ref(), selection, view)?;
        Ok(scope.targets(&resolved, view))
    }

    pub(super) fn workspace_request(
        &self,
        action: Action,
        window: Option<&str>,
        arguments: &Value,
    ) -> Outcome<(Value, Option<Command>)> {
        let view = self.require_window(window)?;
        check_input(view)?;
        let arguments = if action.is_wrapper() {
            self.wrapper_target(action, arguments, view["track"].as_str())?
        } else {
            json!({})
        };
        let select = if action == Action::Deselect
            && view["panel"] == "arrangement"
            && self.state.clip.is_some()
            && view["clip"] == json!(self.state.clip)
            && view["track"] == json!(self.state.track)
        {
            self.state
                .track
                .clone()
                .map(|track| Command::Select { track, clip: None })
        } else {
            None
        };
        Ok((
            json!({"id":action.id(),"revision":self.doc.revision,
            "window":view["window"],"panel":view["panel"],"arguments":arguments}),
            select,
        ))
    }
}

#[cfg(test)]
mod tests;

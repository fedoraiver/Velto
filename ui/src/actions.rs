use crate::arrangement::{Canvas, Tool};
use crate::layout::Panel;
use egui::{Context, Event, Key, Modifiers};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use velto_protocol::{Document, Status, conditions};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Action {
    New,
    NewFromTemplate,
    SaveTemplate,
    Open,
    Copy,
    Export,
    ImportMidi,
    ExportMidi,
    Play,
    Stop,
    Loop,
    Click,
    Undo,
    Redo,
    AddTrack,
    AddClip,
    Duplicate,
    Delete,
    DeleteNotes,
    DeleteClip,
    SelectAll,
    Quantize,
    Up,
    Down,
    Select,
    Draw,
    Erase,
    Fit,
    ZoomIn,
    ZoomOut,
    Piano,
    Mixer,
    Steps,
    Source,
    Api,
    Inspector,
    Browser,
    Settings,
}
use Action::*;
pub const CATALOG: &[(Action, &str, &str)] = &[
    (New, "New project", "Ctrl+N"),
    (NewFromTemplate, "New from template", ""),
    (SaveTemplate, "Save as template", ""),
    (Open, "Open project", "Ctrl+O"),
    (Copy, "Save copy", "Ctrl+Shift+S"),
    (Export, "Export WAV", "Ctrl+Shift+R"),
    (ImportMidi, "Import MIDI", "Ctrl+Alt+I"),
    (ExportMidi, "Export MIDI", "Ctrl+Alt+E"),
    (Play, "Play / pause", "Space"),
    (Stop, "Stop", "Home"),
    (Loop, "Loop", "L"),
    (Click, "Metronome", "M"),
    (Undo, "Undo", "Ctrl+Z"),
    (Redo, "Redo", "Ctrl+Shift+Z"),
    (AddTrack, "Add track", "Ctrl+T"),
    (AddClip, "Add clip", "Ctrl+I"),
    (Duplicate, "Duplicate", "Ctrl+D"),
    (Delete, "Delete", ""),
    (DeleteNotes, "Delete notes", "Delete"),
    (DeleteClip, "Delete clip", "Delete"),
    (SelectAll, "Select all notes", "Ctrl+A"),
    (Quantize, "Quantize", "Q"),
    (Up, "Transpose up", "Up"),
    (Down, "Transpose down", "Down"),
    (Select, "Select", "1"),
    (Draw, "Draw", "2"),
    (Erase, "Erase", "3"),
    (Fit, "Fit", "F"),
    (ZoomIn, "Zoom in", "Equals"),
    (ZoomOut, "Zoom out", "Minus"),
    (Piano, "Piano roll", "F2"),
    (Mixer, "Mixer", "F3"),
    (Steps, "Steps", "F4"),
    (Source, "Source", "F5"),
    (Api, "Actions", "F6"),
    (Inspector, "Inspector", "I"),
    (Browser, "Browser", "B"),
    (Settings, "Settings", "Ctrl+Comma"),
];
impl Action {
    pub fn name(self) -> &'static str {
        CATALOG.iter().find(|(a, _, _)| *a == self).unwrap().1
    }
    pub fn panel(self) -> Option<Panel> {
        Some(match self {
            Piano => Panel::Piano,
            Mixer => Panel::Mixer,
            Steps => Panel::Steps,
            Source => Panel::Source,
            Api => Panel::Api,
            Inspector => Panel::Inspector,
            Browser => Panel::Browser,
            _ => return None,
        })
    }
}

impl Action {
    pub fn id(self) -> &'static str {
        match self {
            DeleteNotes => "note.delete",
            DeleteClip => "clip.delete",
            New => "velto.new",
            NewFromTemplate => "velto.new_from_template",
            SaveTemplate => "velto.save_template",
            Open => "velto.open",
            Copy => "velto.copy",
            Export => "velto.export",
            ImportMidi => "velto.import_midi",
            ExportMidi => "velto.export_midi",
            Play => "velto.play",
            Stop => "velto.stop",
            Loop => "velto.loop",
            Click => "velto.click",
            Undo => "velto.undo",
            Redo => "velto.redo",
            AddTrack => "velto.add_track",
            AddClip => "velto.add_clip",
            Duplicate => "velto.duplicate",
            Delete => "velto.delete",
            SelectAll => "velto.select_all",
            Quantize => "velto.quantize",
            Up => "velto.up",
            Down => "velto.down",
            Select => "velto.tool_select",
            Draw => "velto.draw",
            Erase => "velto.erase",
            Fit => "velto.fit",
            ZoomIn => "velto.zoom_in",
            ZoomOut => "velto.zoom_out",
            Piano => "velto.piano",
            Mixer => "velto.mixer",
            Steps => "velto.steps",
            Source => "velto.show_source",
            Api => "velto.api",
            Inspector => "velto.inspector",
            Browser => "velto.browser",
            Settings => "velto.settings",
        }
    }
}
pub fn resolve(command: &str) -> Option<Action> {
    CATALOG
        .iter()
        .find(|(a, _, _)| a.id() == command)
        .map(|e| e.0)
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub key: String,
    pub command: String,
    #[serde(default)]
    pub when: String,
}
pub type Keymap = Vec<Binding>;

pub fn defaults() -> Keymap {
    CATALOG
        .iter()
        .filter(|(_, _, key)| !key.is_empty())
        .map(|&(a, _, key)| {
            let when = match a {
                DeleteNotes => "pianoRollFocus && notesSelected",
                DeleteClip => "arrangementFocus && clipSelected",
                SelectAll | Quantize => "pianoRollFocus && clipSelected",
                Duplicate | Up | Down => {
                    "(pianoRollFocus && notesSelected) || (arrangementFocus && clipSelected)"
                }
                _ => "windowFocus && !textInputFocus && !terminalFocus",
            };
            Binding {
                key: key.to_lowercase(),
                command: a.id().to_owned(),
                when: when.to_owned(),
            }
        })
        .collect()
}
pub fn hint(keys: &Keymap, action: Action) -> &str {
    keys.iter()
        .rev()
        .find(|b| b.command == action.id())
        .map_or("", |b| b.key.as_str())
}
pub fn toolbar() -> Vec<Action> {
    vec![Undo, Redo, AddTrack, Select, Draw, Erase, Fit, Quantize]
}
pub fn chord(key: Key, m: Modifiers) -> String {
    format!(
        "{}{}{}{}",
        if m.command || m.ctrl { "ctrl+" } else { "" },
        if m.alt { "alt+" } else { "" },
        if m.shift { "shift+" } else { "" },
        key.name().to_ascii_lowercase()
    )
}
fn is_modifier(key: Key) -> bool {
    matches!(
        key,
        Key::ControlLeft
            | Key::ControlRight
            | Key::ShiftLeft
            | Key::ShiftRight
            | Key::AltLeft
            | Key::AltRight
            | Key::SuperLeft
            | Key::SuperRight
    )
}

pub fn strokes(ctx: &Context) -> Vec<String> {
    ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat: false,
                    ..
                } if !is_modifier(*key) => Some(chord(*key, *modifiers)),
                _ => None,
            })
            .collect()
    })
}
pub fn normalize(sequence: &str) -> Result<String, String> {
    let mut result = Vec::new();
    for stroke in sequence.split_whitespace() {
        let mut m = Modifiers::NONE;
        let mut key = None;
        for item in stroke.split('+') {
            match item.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" if !m.ctrl => m.ctrl = true,
                "alt" if !m.alt => m.alt = true,
                "shift" if !m.shift => m.shift = true,
                _ if key.is_none() => {
                    key = Some(
                        *Key::ALL
                            .iter()
                            .find(|k| !is_modifier(**k) && k.name().eq_ignore_ascii_case(item))
                            .ok_or_else(|| format!("Unknown key '{item}'"))?,
                    )
                }
                _ => return Err(format!("Invalid key combination '{stroke}'")),
            }
        }
        result.push(chord(
            key.ok_or_else(|| format!("Expected a key in '{stroke}'"))?,
            m,
        ));
    }
    if result.is_empty() || result.len() > 8 {
        return Err("Enter between one and eight key combinations.".into());
    }
    Ok(result.join(" "))
}

pub fn context(
    ctx: &Context,
    doc: &Document,
    s: &Status,
    panel: &str,
    window: &str,
    canvas: &Canvas,
    grid: f64,
) -> Value {
    let text = ctx.egui_wants_keyboard_input();
    let focused = ctx.input(|i| i.focused);
    let tool = match canvas.tool {
        Tool::Select => "select",
        Tool::Draw => "draw",
        Tool::Erase => "erase",
    };
    json!({"windowFocus":focused,"window":window,"panel":panel,"textInputFocus":text,
        "terminalFocus":false,"pianoRollFocus":panel=="piano","arrangementFocus":panel=="arrangement",
        "notesSelected":canvas.selected_note(doc,s).is_some(),"clipSelected":s.clip.is_some(),
        "trackSelected":s.track.is_some(),"playing":s.playing,"hasProject":doc.project.is_some(),"tool":tool,"grid":grid})
}

fn enabled(context: &Value) -> bool {
    context["windowFocus"] == true
        && context["textInputFocus"] == false
        && context["terminalFocus"] == false
}

pub fn lookup(keys: &Keymap, key: &str, context: &Value) -> Option<String> {
    if !enabled(context) {
        return None;
    }
    let key = normalize(key).ok()?;
    keys.iter()
        .rev()
        .find(|b| {
            normalize(&b.key).as_ref() == Ok(&key)
                && conditions::evaluate(&b.when, context) == Ok(true)
        })
        .map(|b| b.command.clone())
}

#[derive(Default)]
pub struct Chords {
    pending: HashMap<String, Pending>,
}
struct Pending {
    prefix: String,
    panel: String,
    last: f64,
    candidates: Vec<Binding>,
}

impl Chords {
    pub fn clear(&mut self) {
        self.pending.clear();
    }
    pub fn waiting(&self) -> Option<&str> {
        self.pending.values().map(|p| p.prefix.as_str()).next()
    }
    pub fn dispatch(
        &mut self,
        keys: &Keymap,
        context: &Value,
        time: f64,
        stroke: Option<&str>,
    ) -> Option<String> {
        let window = context["window"].as_str()?;
        let panel = context["panel"].as_str()?;
        if !enabled(context) {
            self.pending.remove(window);
            return None;
        }
        self.pending
            .retain(|k, p| k == window && p.panel == panel && time - p.last < 2.);
        let stroke = normalize(stroke?).ok()?;
        let prior = self.pending.remove(window);
        if stroke == "escape" && prior.is_some() {
            return None;
        }
        let prefix = prior
            .as_ref()
            .map_or_else(|| stroke.clone(), |p| format!("{} {stroke}", p.prefix));
        let mut candidates = Vec::new();
        for b in keys {
            if prior.as_ref().is_some_and(|p| !p.candidates.contains(b)) {
                continue;
            }
            let Ok(key) = normalize(&b.key) else {
                continue;
            };
            if key
                .strip_prefix(&prefix)
                .is_some_and(|rest| rest.starts_with(' '))
                && conditions::evaluate(&b.when, context) == Ok(true)
            {
                candidates.push(b.clone());
            }
        }
        // A viable longer sequence takes priority over an exact prefix. A
        // failed continuation consumes that key instead of dispatching it again.
        if !candidates.is_empty() {
            self.pending.insert(
                window.to_owned(),
                Pending {
                    prefix,
                    panel: panel.to_owned(),
                    last: time,
                    candidates,
                },
            );
            return None;
        }
        if let Some(previous) = prior {
            let valid = previous
                .candidates
                .into_iter()
                .filter(|b| keys.contains(b))
                .collect();
            lookup(&valid, &prefix, context)
        } else {
            lookup(keys, &prefix, context)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Value {
        json!({"windowFocus":true,"window":"main","panel":"piano","textInputFocus":false,"terminalFocus":false,
            "pianoRollFocus":true,"arrangementFocus":false,"notesSelected":true,"clipSelected":true})
    }
    fn test_keys() -> Keymap {
        [
            ("ctrl+k", "short", ""),
            ("ctrl+s", "save", ""),
            ("ctrl+k ctrl+s", "settings", "notesSelected"),
            ("CTRL+K Ctrl+M", "mixer", ""),
            ("ctrl+k ctrl+s", "override", "notesSelected"),
        ]
        .into_iter()
        .map(|(key, command, when)| Binding {
            key: key.into(),
            command: command.into(),
            when: when.into(),
        })
        .collect()
    }
    #[test]
    fn distinct_delete_commands_respect_focus_and_invalid_context() {
        let mut c = example();
        let keys = defaults();
        for b in &keys {
            normalize(&b.key).unwrap();
            conditions::validate(&b.when).unwrap();
            assert!(resolve(&b.command).is_some());
        }
        assert_eq!(lookup(&keys, "Delete", &c).as_deref(), Some("note.delete"));
        c["pianoRollFocus"] = json!(false);
        c["arrangementFocus"] = json!(true);
        assert_eq!(lookup(&keys, "delete", &c).as_deref(), Some("clip.delete"));
        c["textInputFocus"] = json!(true);
        assert_eq!(lookup(&keys, "delete", &c), None);
        assert_eq!(deserialize(&keys), keys);
    }
    fn deserialize(keys: &Keymap) -> Keymap {
        serde_json::from_str(&serde_json::to_string(keys).unwrap()).unwrap()
    }
    #[test]
    fn longer_prefix_wins_and_continuation_is_consumed_once() {
        let mut state = Chords::default();
        let keys = test_keys();
        let c = example();
        for (key, expected) in [
            ("Ctrl+S", Some("override")),
            ("ctrl+m", Some("mixer")),
            ("Delete", None),
            ("Escape", None),
        ] {
            assert_eq!(state.dispatch(&keys, &c, 1., Some("ctrl+k")), None);
            assert_eq!(state.waiting(), Some("ctrl+k"));
            assert_eq!(
                state.dispatch(&keys, &c, 1.5, Some(key)).as_deref(),
                expected
            );
            assert!(state.waiting().is_none());
        }
    }
    #[test]
    fn pending_sequences_recheck_context_and_cancel_on_focus_or_timeout() {
        let mut state = Chords::default();
        let keys = test_keys();
        let mut c = example();
        state.dispatch(&keys, &c, 1., Some("ctrl+k"));
        c["notesSelected"] = json!(false);
        assert_eq!(state.dispatch(&keys, &c, 1.1, Some("ctrl+s")), None);
        state.dispatch(&keys, &c, 2., Some("ctrl+k"));
        state.dispatch(&keys, &c, 4.5, None);
        assert!(state.waiting().is_none());
        state.dispatch(&keys, &c, 5., Some("ctrl+k"));
        c["window"] = json!("detached:piano");
        state.dispatch(&keys, &c, 5.1, None);
        assert!(state.waiting().is_none());
        assert_eq!(
            state.dispatch(&keys, &c, 5.2, Some("ctrl+s")).as_deref(),
            Some("save")
        );
    }
}

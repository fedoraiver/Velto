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
    TapTempo,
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
    (TapTempo, "Tap tempo", "T"),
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
            TapTempo => velto_protocol::TAP_TEMPO,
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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    #[default]
    Press,
    Release,
    Hold,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TapHold {
    pub layer: String,
    pub threshold_ms: u16,
    pub on_other_key: bool,
}

impl Default for TapHold {
    fn default() -> Self {
        Self {
            layer: "piano".into(),
            threshold_ms: 200,
            on_other_key: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Binding {
    pub id: String,
    pub key: String,
    pub command: String,
    pub when: String,
    pub args: Value,
    pub trigger: Trigger,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tap_hold: Option<TapHold>,
    pub priority: i32,
    pub enabled: bool,
    pub physical: bool,
    pub label: String,
    pub color: Option<[u8; 3]>,
}
impl Default for Binding {
    fn default() -> Self {
        Self {
            id: String::new(),
            key: String::new(),
            command: String::new(),
            when: String::new(),
            args: Value::Null,
            trigger: Trigger::Press,
            tap_hold: None,
            priority: 0,
            enabled: true,
            physical: false,
            label: String::new(),
            color: None,
        }
    }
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
                id: a.id().into(),
                key: key.to_lowercase(),
                command: a.id().to_owned(),
                when: when.to_owned(),
                ..Default::default()
            }
        })
        .collect()
}
pub fn hint(keys: &Keymap, action: Action) -> &str {
    shortcut_hint(keys, action.id()).unwrap_or_default()
}
pub fn shortcut_hint<'a>(keys: &'a Keymap, command: &str) -> Option<&'a str> {
    keys.iter()
        .filter(|b| b.enabled && b.command == command)
        .max_by_key(|b| b.priority)
        .map(|b| b.key.as_str())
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
pub fn is_modifier(key: Key) -> bool {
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

pub fn strokes(ctx: &Context, physical: bool) -> Vec<String> {
    ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                Event::Key {
                    key,
                    physical_key,
                    modifiers,
                    pressed: true,
                    repeat: false,
                    ..
                } if !is_modifier(*key) => Some(chord(
                    if physical {
                        physical_key.unwrap_or(*key)
                    } else {
                        *key
                    },
                    *modifiers,
                )),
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

pub fn enabled(context: &Value) -> bool {
    context["windowFocus"] == true
        && context["textInputFocus"] == false
        && context["terminalFocus"] == false
}

#[cfg(test)]
pub fn lookup(keys: &Keymap, key: &str, context: &Value) -> Option<String> {
    let mut chords = Chords::default();
    let mut command = None;
    for (i, stroke) in key.split_whitespace().enumerate() {
        if i > 0 && chords.waiting().is_none() {
            return None;
        }
        command = chords.dispatch(keys, context, 0., Some(stroke));
    }
    command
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
    pub fn waiting_in(&self, window: &str) -> bool {
        self.pending.contains_key(window)
    }
    pub fn cancel(&mut self, window: &str) {
        self.pending.remove(window);
    }

    pub fn tick(&mut self, context: &Value, time: f64) {
        let Some(window) = context["window"].as_str() else {
            return;
        };
        if !enabled(context) {
            self.cancel(window);
            return;
        }
        self.pending
            .retain(|k, p| k == window && context["panel"] == p.panel && time - p.last < 2.);
    }

    // Groups run from the top layer down. Once a prefix is accepted, a
    // continuation can only narrow the original candidates.
    pub fn press(
        &mut self,
        groups: &[Keymap],
        context: &Value,
        time: f64,
        logical: &str,
        physical: &str,
    ) -> Option<Keymap> {
        let window = context["window"].as_str()?;
        let prior = self.pending.remove(window);
        if prior.is_some() && logical == "escape" {
            return Some(vec![]);
        }
        let step = prior
            .as_ref()
            .map_or(0, |p| p.prefix.split_whitespace().count());
        for group in groups {
            let mut longer = vec![];
            let mut exact = vec![];
            for b in group {
                if !b.enabled || prior.as_ref().is_some_and(|p| !p.candidates.contains(b)) {
                    continue;
                }
                let Ok(sequence) = normalize(&b.key) else {
                    continue;
                };
                let mut keys = sequence.split_whitespace();
                if keys.nth(step) != Some(if b.physical { physical } else { logical })
                    || conditions::evaluate(&b.when, context) != Ok(true)
                {
                    continue;
                }
                if keys.next().is_some() {
                    longer.push(b.clone())
                } else {
                    exact.push(b.clone())
                }
            }
            if !longer.is_empty() {
                let prefix = prior
                    .as_ref()
                    .map_or_else(|| logical.to_owned(), |p| format!("{} {logical}", p.prefix));
                self.pending.insert(
                    window.to_owned(),
                    Pending {
                        prefix,
                        panel: context["panel"].as_str()?.into(),
                        last: time,
                        candidates: longer,
                    },
                );
                return Some(vec![]);
            }
            if !exact.is_empty() {
                exact.sort_by_key(|b| b.priority);
                return Some(exact);
            }
        }
        prior.map(|_| vec![])
    }

    #[cfg(test)]
    fn dispatch(
        &mut self,
        keys: &Keymap,
        context: &Value,
        time: f64,
        stroke: Option<&str>,
    ) -> Option<String> {
        self.tick(context, time);
        if !enabled(context) {
            return None;
        }
        let key = normalize(stroke?).ok()?;
        self.press(std::slice::from_ref(keys), context, time, &key, &key)?
            .pop()
            .map(|b| b.command)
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
            ..Default::default()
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

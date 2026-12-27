//! Stable desktop command IDs and their default bindings.
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
            TapTempo => crate::TAP_TEMPO,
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

//! Stable desktop command IDs and their default bindings.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Action {
    New,
    NewFromTemplate,
    SaveTemplate,
    RecoverBackup,
    PersistProjectId,
    Open,
    Save,
    SaveAs,
    Copy,
    Collect,
    Export,
    ImportMidi,
    ExportMidi,
    Play,
    Stop,
    StopSounds,
    StopTrackSounds,
    Loop,
    ResetLoopRange,
    Click,
    TapTempo,
    RecoverMidi,
    PrependMidi,
    Undo,
    Redo,
    AddTrack,
    AddClip,
    Duplicate,
    CopyNotes,
    CutNotes,
    PasteNotes,
    Delete,
    DeleteNotes,
    DeleteClip,
    SplitClip,
    SplitNotes,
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
    ZoomInX,
    ZoomOutX,
    ZoomInY,
    ZoomOutY,
    ZoomInBoth,
    ZoomOutBoth,
    ZoomReset,
    ZoomResetX,
    ZoomResetY,
    Piano,
    Mixer,
    Steps,
    Source,
    Api,
    Inspector,
    Browser,
    Curves,
    SessionView,
    Score,
    CurveSelect,
    CurvePencil,
    CurveErase,
    CurveLine,
    CurveBezier,
    CurveStep,
    CurvePick,
    CurveSmooth,
    CurveAll,
    CurveDelete,
    CurveCancel,
    CurveQuantize,
    CurveResample,
    CurveStaircase,
    CurveSnapX,
    CurveSnapY,
    CurveApply,
    CurveTransfer,
    CurveDetach,
    Resources,
    Settings,
    SearchSettings,
    AutomateLastParameter,
    CloseLastFloatingWindow,
    ToggleArrangement,
    TogglePiano,
    ToggleGhostNotes,
    ToggleMixer,
    ToggleSteps,
    ToggleBrowser,
    ToggleInspector,
    Deselect,
    ToggleDraw,
    ToggleSnap,
    ZoomSelection,
    ToggleMute,
    ToggleSolo,
    ClearMuteSolo,
    OctaveUp,
    OctaveDown,
    WrapperParameters,
    WrapperNative,
    WrapperStandalone,
    WrapperClose,
}
use Action::*;
pub(super) const CLOSE_LAST_FLOATING_WINDOW: &str = "velto.close_last_floating_window";

/// Only these commands may be delivered to a desktop via a UI event.
pub const WORKSPACE_ACTIONS: &[Action] = &[
    CloseLastFloatingWindow,
    SessionView,
    Score,
    ToggleArrangement,
    TogglePiano,
    ToggleGhostNotes,
    ToggleMixer,
    ToggleSteps,
    ToggleBrowser,
    ToggleInspector,
    Deselect,
    ToggleDraw,
    ToggleSnap,
    Fit,
    ZoomIn,
    ZoomOut,
    ZoomInX,
    ZoomOutX,
    ZoomInY,
    ZoomOutY,
    ZoomInBoth,
    ZoomOutBoth,
    ZoomReset,
    ZoomResetX,
    ZoomResetY,
    ZoomSelection,
    SearchSettings,
    AutomateLastParameter,
    WrapperParameters,
    WrapperNative,
    WrapperStandalone,
    WrapperClose,
];
pub const SELECTION_EDITS: &[Action] = &[ToggleMute, ToggleSolo, OctaveUp, OctaveDown];
pub const NOTE_CLIPBOARD: &[Action] = &[CopyNotes, CutNotes, PasteNotes];

pub const CATALOG: &[(Action, &str, &str)] = &[
    (New, "New project", "velto.new"),
    (
        NewFromTemplate,
        "New from template",
        "velto.new_from_template",
    ),
    (SaveTemplate, "Save as template", "velto.save_template"),
    (RecoverBackup, "Recover backup", "velto.recover_backup"),
    (
        PersistProjectId,
        "Save project ID",
        "velto.persist_project_id",
    ),
    (Open, "Open project", "velto.open"),
    (Save, "Save", "velto.save"),
    (SaveAs, "Save As…", "velto.save_as"),
    (Copy, "Save a copy…", "velto.copy"),
    (Collect, "Collect project", "velto.collect_project"),
    (Export, "Export audio", "velto.export"),
    (ImportMidi, "Import MIDI", "velto.import_midi"),
    (ExportMidi, "Export MIDI", "velto.export_midi"),
    (Play, "Play / pause", "velto.play"),
    (Stop, "Stop", "velto.stop"),
    (StopSounds, "Silence All Sounds", "velto.stop_sounds"),
    (
        StopTrackSounds,
        "Silence Current Track",
        "velto.stop_track_sounds",
    ),
    (Loop, "Loop", "velto.loop"),
    (ResetLoopRange, "Reset loop range", "velto.reset_loop_range"),
    (Click, "Metronome", "velto.click"),
    (TapTempo, "Tap tempo", crate::TAP_TEMPO),
    (RecoverMidi, "Recover MIDI", "velto.recover_midi"),
    (
        PrependMidi,
        "Prepend previous performance",
        "velto.prepend_midi",
    ),
    (Undo, "Undo", "velto.undo"),
    (Redo, "Redo", "velto.redo"),
    (AddTrack, "Add track", "velto.add_track"),
    (AddClip, "Add clip", "velto.add_clip"),
    (Duplicate, "Duplicate", "velto.duplicate"),
    (CopyNotes, "Copy notes", "note.copy"),
    (CutNotes, "Cut notes", "note.cut"),
    (PasteNotes, "Paste notes", "note.paste"),
    (Delete, "Delete", "velto.delete"),
    (DeleteNotes, "Delete notes", "note.delete"),
    (DeleteClip, "Delete clip", "clip.delete"),
    (SplitClip, "Split clips at playhead", "velto.split_clip"),
    (SplitNotes, "Split notes", "velto.split_notes"),
    (SelectAll, "Select all notes", "velto.select_all"),
    (Quantize, "Quantize", "velto.quantize"),
    (Up, "Transpose up", "velto.up"),
    (Down, "Transpose down", "velto.down"),
    (Select, "Select", "velto.tool_select"),
    (Draw, "Draw", "velto.draw"),
    (Erase, "Erase", "velto.erase"),
    (Fit, "Fit", "velto.fit"),
    (ZoomIn, "Zoom in", "velto.zoom_in"),
    (ZoomOut, "Zoom out", "velto.zoom_out"),
    (ZoomInX, "Zoom in horizontally", "velto.zoom_in_x"),
    (ZoomOutX, "Zoom out horizontally", "velto.zoom_out_x"),
    (ZoomInY, "Zoom in vertically", "velto.zoom_in_y"),
    (ZoomOutY, "Zoom out vertically", "velto.zoom_out_y"),
    (ZoomInBoth, "Zoom in on both axes", "velto.zoom_in_both"),
    (ZoomOutBoth, "Zoom out on both axes", "velto.zoom_out_both"),
    (ZoomReset, "Reset zoom", "velto.zoom_reset"),
    (ZoomResetX, "Reset horizontal zoom", "velto.zoom_reset_x"),
    (ZoomResetY, "Reset vertical zoom", "velto.zoom_reset_y"),
    (Piano, "Piano roll", "velto.piano"),
    (Mixer, "Mixer", "velto.mixer"),
    (Steps, "Steps", "velto.steps"),
    (Source, "Source", "velto.show_source"),
    (Api, "Actions", "velto.api"),
    (Inspector, "Inspector", "velto.inspector"),
    (Browser, "Browser", "velto.browser"),
    (Curves, "Curves", "velto.curves"),
    (SessionView, "Session View", "velto.session_view"),
    (Score, "Score", "velto.score"),
    (CurveSelect, "Select points", "curve.select"),
    (CurvePencil, "Pencil", "curve.pencil"),
    (CurveErase, "Eraser", "curve.erase"),
    (CurveLine, "Line", "curve.line"),
    (CurveBezier, "Bézier", "curve.bezier"),
    (CurveStep, "Steps brush", "curve.step"),
    (CurvePick, "Pick value", "curve.pick"),
    (CurveSmooth, "Smooth brush", "curve.smooth"),
    (CurveAll, "Select all points", "curve.select_all"),
    (CurveDelete, "Delete points", "curve.delete"),
    (CurveCancel, "Cancel curve edit", "curve.cancel"),
    (CurveQuantize, "Quantize points", "curve.quantize"),
    (CurveResample, "Resample", "curve.resample"),
    (CurveStaircase, "Make staircase", "curve.staircase"),
    (CurveSnapX, "Snap X", "curve.snap_x"),
    (CurveSnapY, "Snap Y", "curve.snap_y"),
    (CurveApply, "Apply curve edit", "curve.apply"),
    (CurveTransfer, "Import or export curves", "curve.transfer"),
    (CurveDetach, "Make independent", "curve.detach"),
    (Resources, "Resource Manager", "velto.resources"),
    (Settings, "Settings", "velto.settings"),
    (SearchSettings, "Search settings", "velto.search_settings"),
    (
        AutomateLastParameter,
        "Add automation for last adjusted parameter",
        "velto.automate_last_parameter",
    ),
    (
        CloseLastFloatingWindow,
        "Close last floating window",
        CLOSE_LAST_FLOATING_WINDOW,
    ),
    (
        ToggleArrangement,
        "Toggle arrangement",
        "velto.toggle_arrangement",
    ),
    (TogglePiano, "Toggle piano roll", "velto.toggle_piano"),
    (
        ToggleGhostNotes,
        "Toggle ghost notes",
        "velto.toggle_ghost_notes",
    ),
    (ToggleMixer, "Toggle mixer", "velto.toggle_mixer"),
    (ToggleSteps, "Toggle steps", "velto.toggle_steps"),
    (ToggleBrowser, "Toggle browser", "velto.toggle_browser"),
    (
        ToggleInspector,
        "Toggle inspector",
        "velto.toggle_inspector",
    ),
    (Deselect, "Deselect", "velto.deselect"),
    (ToggleDraw, "Toggle draw tool", "velto.toggle_draw"),
    (ToggleSnap, "Toggle snapping", "velto.toggle_snap"),
    (ZoomSelection, "Zoom to selection", "velto.zoom_selection"),
    (ToggleMute, "Toggle track mute", "velto.toggle_mute"),
    (ToggleSolo, "Toggle track solo", "velto.toggle_solo"),
    (
        ClearMuteSolo,
        "Clear all mute and solo",
        "velto.clear_mute_solo",
    ),
    (OctaveUp, "Transpose up one octave", "velto.octave_up"),
    (OctaveDown, "Transpose down one octave", "velto.octave_down"),
    (
        WrapperParameters,
        "Show plug-in parameters",
        "plugin.wrapper_parameters",
    ),
    (
        WrapperNative,
        "Show native editor in wrapper",
        "plugin.wrapper_native",
    ),
    (
        WrapperStandalone,
        "Show native editor in separate window",
        "plugin.wrapper_standalone",
    ),
    (
        WrapperClose,
        "Close plug-in wrapper",
        "plugin.wrapper_close",
    ),
];

impl Action {
    pub fn is_wrapper(self) -> bool {
        matches!(
            self,
            WrapperParameters | WrapperNative | WrapperStandalone | WrapperClose
        )
    }

    pub fn name(self) -> &'static str {
        CATALOG.iter().find(|entry| entry.0 == self).unwrap().1
    }

    pub fn id(self) -> &'static str {
        CATALOG.iter().find(|entry| entry.0 == self).unwrap().2
    }
}

pub fn resolve(command: &str) -> Option<Action> {
    CATALOG
        .iter()
        .find(|entry| entry.2 == command)
        .map(|entry| entry.0)
}

/// Callers may select a project instance. Only the engine supplies its host generation.
pub fn wrapper_instance(arguments: &Value) -> Result<Option<&str>, &'static str> {
    let Some(fields) = arguments.as_object() else {
        return Err("Expected wrapper arguments to be an object.");
    };
    if fields.is_empty() {
        return Ok(None);
    }
    if fields.len() == 1
        && let Some(id) = arguments["instance"]
            .as_str()
            .filter(|id| crate::identifier(id))
    {
        return Ok(Some(id));
    }
    Err("Supply only a valid plug-in instance ID or omit the instance.")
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
            layer: String::new(),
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

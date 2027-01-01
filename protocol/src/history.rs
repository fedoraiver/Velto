//! Public descriptions of committed edits. These contain no source text,
//! user-supplied labels, credentials, file paths or collaboration metadata.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    #[default]
    ProjectEdit,
    Apply,
    Replace,
    SetTempo,
    SetKeyMap,
    SetMidiChain,
    SetTrack,
    SaveMixSnapshot,
    RenameMixSnapshot,
    RecallMixSnapshot,
    DeleteMixSnapshot,
    EditModulation,
    EditVca,
    SetParameter,
    EditParameterMacro,
    EditPluginParameter,
    EditTimeMap,
    EditCurves,
    SetInstrumentParts,
    AddTrack,
    UpdateTrack,
    DuplicateTrack,
    DeleteTrack,
    EditTrackGroup,
    EditTrackVersion,
    AddRoute,
    UpdateRoute,
    DeleteRoute,
    AddMedia,
    RelinkMedia,
    DeleteMedia,
    AddClip,
    UpdateClip,
    DuplicateClip,
    DeleteClip,
    SplitClip,
    TrimClip,
    SlipClip,
    Crossfade,
    AddNote,
    UpdateNote,
    DuplicateNote,
    DeleteNote,
    QuantizeNote,
    SplitNote,
    AddPoint,
    UpdatePoint,
    DeletePoint,
    ImportMidi,
    ImportMidiControls,
    ImportMusicXml,
    MidiRecording,
    RecoverMidi,
    PrependMidi,
    AudioRecording,
    AddPlugin,
    PlacePlugin,
    DeletePlugin,
    ReplacePlugin,
    MovePlugin,
    CopyPlugin,
    BypassPlugin,
    PresetPlugin,
    ApplyChainPreset,
    AnnotatePlugin,
    PluginState,
    PersistProjectId,
    ReuseResource,
    FreezeTrack,
    ThawTrack,
    Consolidate,
    Transaction,
    UndoChange,
    Undo,
    Redo,
    RestoreSnapshot,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    pub operation: Operation,
    /// A bounded sample of object or parameter addresses.
    #[serde(default)]
    pub targets: Vec<String>,
    /// Number of commands in a batch, independent of the number of objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
    /// Distinct operations in a mixed batch, in request order (up to four).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<Operation>,
    /// Position or half-open interval in zero-based project beats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    /// Requested project tempo in quarter notes per minute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tempo: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    /// Creation revision of the edit that was undone or redone.
    pub id: u64,
    pub redo: bool,
    pub edit: Edit,
}

/// Addresses may come from a different client. Keep them single-line and
/// exclude opaque credentials and managed actor IDs even in legal project IDs.
pub fn display_target(address: &str) -> bool {
    !address.is_empty()
        && address.len() <= 384
        && address
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.:".contains(&c))
        && !address
            .split(|c: char| !c.is_ascii_hexdigit())
            .any(|s| s.len() >= 32)
}

/// Managed credentials and session tokens are 64 hexadecimal characters.
/// Preserve public transaction IDs in dependency diagnostics.
pub fn diagnostic(message: &str) -> String {
    let mut text = String::with_capacity(message.len());
    for part in message.split_inclusive(|c: char| !c.is_ascii_hexdigit()) {
        let hex = part.trim_end_matches(|c: char| !c.is_ascii_hexdigit());
        if hex.len() >= 64 || (hex.len() == 32 && text.ends_with("actor_")) {
            text.push_str("[redacted]");
            text.push_str(&part[hex.len()..]);
        } else {
            text.push_str(part);
        }
    }
    text
}

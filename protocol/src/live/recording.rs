use super::MidiInput;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecordingAction {
    Start,
    Status,
    Stop,
    Cancel,
    Commit,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Overlap {
    #[default]
    Merge,
    Replace,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordingTarget {
    pub track: String,
    #[schemars(description = "Placement UID on this track, never a pattern or local clip name.")]
    pub clip_uid: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MidiRecording {
    pub action: RecordingAction,
    #[schemars(
        description = "Required for start, stop and commit. Use get_context.project.id or document.project.id."
    )]
    pub project_id: Option<String>,
    pub revision: Option<u64>,
    #[schemars(
        description = "Required for stop and cancel. Returned by start on the same connection."
    )]
    pub take_id: Option<u64>,
    #[schemars(
        description = "Start or commit at this zero-based project beat inside every destination. Omit when following transport."
    )]
    pub beat: Option<f64>,
    #[schemars(
        description = "Start or commit. Ignore input for this many project beats, default 0. In follow mode count only while playing.",
        range(min = 0, max = 32)
    )]
    pub count_in_beats: Option<u8>,
    #[schemars(
        description = "Start only. Follow the shared playhead, seeks and loops. Omit beat and all time_us fields. Default false."
    )]
    pub follow_transport: Option<bool>,
    #[schemars(
        description = "Commit only. Wrap elapsed time in this half-open project beat range containing beat. Split sustained notes at each wrap."
    )]
    pub loop_range: Option<crate::BeatRange>,
    #[schemars(
        description = "Arm one placement per distinct input track for start or commit.",
        length(min = 1, max = 64)
    )]
    pub targets: Option<Vec<RecordingTarget>>,
    #[schemars(
        description = "Start only. Exclusively capture one approved, connected MIDI input stream before routing, instead of this connection's live input. Omit time_us for automatic clock alignment."
    )]
    pub input_port: Option<String>,
    #[schemars(
        description = "Merge keeps existing notes. Replace deletes existing same-pitch notes intersecting a recorded note in the placement."
    )]
    pub overlap: Option<Overlap>,
    #[schemars(
        description = "Optional monotonic start or stop timestamp in microseconds. Omit both for engine time. For commit supply the take duration in microseconds."
    )]
    pub time_us: Option<u64>,
    #[schemars(
        description = "Commit only. Ordered MIDI input messages with time_us relative to the take start and explicit track IDs. Never auditioned.",
        length(max = 16384)
    )]
    pub events: Option<Vec<MidiInput>>,
}

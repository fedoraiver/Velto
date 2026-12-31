//! Local device preferences and live stream reports. Channels are one-based.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AudioSettings {
    #[schemars(description = "Output device ID. Omit for the system default.")]
    pub output: Option<String>,
    #[schemars(description = "Input device ID. Omit to disable input. Selection never arms it.")]
    pub input: Option<String>,
    #[schemars(description = "Sample rate in Hz for both directions. Omit for device defaults.")]
    pub sample_rate: Option<u32>,
    #[schemars(description = "Requested frames per buffer. Omit for the driver default.")]
    pub buffer_frames: Option<u32>,
    #[schemars(
        description = "One mono channel or two distinct channels in L/R order, starting at 1. Defaults to the first pair or mono."
    )]
    pub output_channels: Vec<u16>,
    #[schemars(
        description = "One mono channel or two distinct channels in L/R order, starting at 1. Defaults to channel 1."
    )]
    pub input_channels: Vec<u16>,
}

impl AudioSettings {
    pub fn validate(&self) -> Result<(), String> {
        for id in [&self.input, &self.output].into_iter().flatten() {
            if id.trim().is_empty() || id.len() > 4096 || id.contains('\0') {
                return Err("Expected a device ID from list_audio_devices.".into());
            }
        }
        if self.sample_rate.is_some_and(|n| !(1..=768000).contains(&n)) {
            return Err("Sample rate must be between 1 and 768000 Hz.".into());
        }
        if self
            .buffer_frames
            .is_some_and(|n| !(1..=65536).contains(&n))
        {
            return Err("Buffer size must be between 1 and 65536 frames.".into());
        }
        for route in [&self.output_channels, &self.input_channels] {
            if route.len() > 2 || route.contains(&0) || (route.len() == 2 && route[0] == route[1]) {
                return Err("Use one channel or two distinct channels numbered from 1.".into());
            }
        }
        if self.input.is_none() && !self.input_channels.is_empty() {
            return Err("Select an input device before routing its channels.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    pub channels: u16,
    pub sample_format: String,
    pub min_rate: u32,
    pub max_rate: u32,
    pub buffer_frames: Option<[u32; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub default_rate: Option<u32>,
    pub formats: Vec<Format>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct DeviceList {
    pub outputs: Vec<Endpoint>,
    pub inputs: Vec<Endpoint>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamInfo {
    pub id: String,
    pub name: String,
    pub sample_rate: u32,
    pub sample_format: String,
    pub channels: u16,
    pub route: Vec<u16>,
    pub requested_frames: Option<u32>,
    pub callback_frames: Option<u32>,
    /// Buffer size reported by the open stream, in frames.
    pub buffer_frames: Option<u32>,
    /// One-way timestamp delta. Absent when the driver supplies no usable timestamps.
    pub timestamp_latency_ns: Option<u64>,
    pub xruns: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceStatus {
    pub settings: AudioSettings,
    pub input_allowed: bool,
    pub recording_allowed: bool,
    pub owns_input: bool,
    /// Other clients may change monitoring on the armed track without taking ownership.
    pub monitoring_shared: bool,
    pub recording: Option<TakeStatus>,
    pub recording_error: Option<String>,
    pub output: Option<StreamInfo>,
    pub input: Option<StreamInfo>,
    pub armed_track: Option<String>,
    pub monitoring: bool,
    pub monitor_drops: u64,
    pub monitor_misses: u64,
    pub input_error: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Punch {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TakeAction {
    Start,
    Status,
    Stop,
    Cancel,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AudioRecording {
    pub action: TakeAction,
    #[schemars(description = "Start only. The current project.id from get.")]
    pub project_id: Option<String>,
    #[schemars(description = "Start and stop. The project revision when starting the take.")]
    pub revision: Option<u64>,
    #[schemars(description = "Start only. The selected input ID armed on this connection.")]
    pub input: Option<String>,
    #[schemars(description = "Start only. The armed track ID.")]
    pub track: Option<String>,
    #[schemars(description = "Start only. Zero-based project beat after the optional count-in.")]
    pub beat: Option<f64>,
    #[schemars(
        description = "Start only. Discard this many preceding project beats before beat, default 0.",
        range(min = 0, max = 32)
    )]
    pub count_in_beats: Option<u8>,
    #[schemars(
        description = "Optional on start. Keep only [start, end) in project beats, at or after beat."
    )]
    pub punch: Option<Punch>,
    #[schemars(description = "Stop and cancel only. Use the take ID returned on start.")]
    pub take_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TakeStatus {
    pub take_id: String,
    pub revision: u64,
    pub track: String,
    pub start: f64,
    pub end: f64,
    pub beat: f64,
    pub sample_rate: u32,
    pub frames: u64,
    #[serde(default)]
    pub count_in_beats: u8,
    #[serde(default)]
    pub count_in_remaining: u8,
    pub waiting: bool,
    pub ready: bool,
}

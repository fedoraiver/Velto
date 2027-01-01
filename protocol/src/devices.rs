//! Local device preferences and live stream reports. Channels are one-based.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Bound the number of post-fader copies per live block, independently of the driver.
pub const MAX_BUS_OUTPUTS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BusOutput {
    #[schemars(description = "Persisted ID of the project that owns this local assignment.")]
    pub project_id: String,
    #[schemars(
        description = "Stable track or bus ID. Sends its post-fader signal independently of the master."
    )]
    pub track: String,
    #[schemars(
        description = "One physical output or two distinct outputs in L/R order, numbered from 1. Exclusive within the project."
    )]
    pub channels: Vec<u16>,
}

/// An exact source or destination within one direction, independent of display names.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhysicalRoute {
    pub device: String,
    pub channels: Vec<u16>,
}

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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schemars(
        description = "Local post-fader sends on the named output device. Up to 64 per project. Leave the master and other sends on distinct channels."
    )]
    pub bus_outputs: Vec<BusOutput>,
}

impl AudioSettings {
    pub fn input_route(&self) -> &[u16] {
        if self.input_channels.is_empty() {
            &[1]
        } else {
            &self.input_channels
        }
    }

    pub fn master_route(&self, channels: u16) -> &[u16] {
        if !self.output_channels.is_empty() {
            &self.output_channels
        } else if channels == 1 {
            &[1]
        } else {
            &[1, 2]
        }
    }

    pub fn outputs_for<'a>(&'a self, project_id: &'a str) -> impl Iterator<Item = &'a BusOutput> {
        self.bus_outputs
            .iter()
            .filter(move |bus| bus.project_id == project_id)
    }

    /// Never enlarge a stream to accommodate an unrelated project's sends.
    pub fn for_project(&self, project_id: Option<&str>) -> Self {
        let mut selected = self.clone();
        selected
            .bus_outputs
            .retain(|bus| Some(bus.project_id.as_str()) == project_id);
        selected
    }

    pub fn validate_project_outputs(&self, project: &crate::Project) -> Result<(), String> {
        for bus in self.outputs_for(&project.id) {
            if !project.id_persisted {
                return Err("Persist the project ID before assigning physical outputs.".into());
            }
            if !project.tracks.iter().any(|track| track.id == bus.track) {
                return Err(format!("Missing physical output track '{}'.", bus.track));
            }
        }
        Ok(())
    }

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
        let valid = |route: &[u16]| match route {
            [mono] => *mono != 0,
            [left, right] => *left != 0 && *right != 0 && left != right,
            _ => false,
        };
        for route in [&self.output_channels, &self.input_channels] {
            if !route.is_empty() && !valid(route) {
                return Err("Use one channel or two distinct channels numbered from 1.".into());
            }
        }
        if self.input.is_none() && !self.input_channels.is_empty() {
            return Err("Select an input device before routing its channels.".into());
        }
        if !self.bus_outputs.is_empty() && self.output.is_none() {
            return Err("Select a specific output device before assigning buses.".into());
        }
        let mut projects = std::collections::HashMap::new();
        for bus in &self.bus_outputs {
            if [&bus.project_id, &bus.track]
                .into_iter()
                .any(|id| id.trim().is_empty() || id.len() > 4096 || id.contains('\0'))
                || !valid(&bus.channels)
            {
                return Err(
                    "Specify a project, track and one or two distinct physical outputs.".into(),
                );
            }
            let (tracks, used) = projects
                .entry(&bus.project_id)
                .or_insert_with(|| (HashSet::new(), HashSet::new()));
            if !tracks.insert(&bus.track) || tracks.len() > MAX_BUS_OUTPUTS {
                return Err(
                    "Assign at most 64 distinct tracks per project to physical outputs.".into(),
                );
            }
            for &channel in &bus.channels {
                if self.master_route(2).contains(&channel) || !used.insert(channel) {
                    return Err(format!("Physical output {channel} is already assigned."));
                }
            }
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

impl Endpoint {
    /// Match all constraints on the same advertised format. A missing buffer
    /// range means the driver makes the final decision at stream creation.
    pub fn compatible_formats(
        &self,
        sample_rate: Option<u32>,
        buffer_frames: Option<u32>,
    ) -> impl Iterator<Item = (&Format, u32)> {
        let rate = sample_rate.or(self.default_rate);
        self.formats.iter().filter_map(move |format| {
            let hz = rate.or_else(|| {
                (!self.id.starts_with("asio:") && !self.id.starts_with("coreaudio:"))
                    .then_some(format.max_rate)
            })?;
            if format.channels == 0
                || !(1..=768000).contains(&hz)
                || !(format.min_rate..=format.max_rate).contains(&hz)
                || buffer_frames
                    .zip(format.buffer_frames)
                    .is_some_and(|(frames, [min, max])| !(min..=max).contains(&frames))
            {
                return None;
            }
            Some((format, hz))
        })
    }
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

impl StreamInfo {
    pub fn physical_route(&self) -> PhysicalRoute {
        PhysicalRoute {
            device: self.id.clone(),
            channels: self.route.clone(),
        }
    }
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
    /// Local routes in the published live plan, excluding other projects.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub active_bus_outputs: Vec<BusOutput>,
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

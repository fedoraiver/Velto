//! Read-only analysis of one prepared placement, in its static direction.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransientQuery {
    pub revision: u64,
    /// The current prepared media generation from sync.
    pub media_generation: u64,
    pub clip_uid: String,
    /// Minimum attack peak in dBFS, before gain, fades and effects.
    #[schemars(range(min = -72, max = 0))]
    pub threshold_dbfs: f32,
    /// Native frames travelled from the cut's static start, including in reverse.
    #[serde(default)]
    pub offset_frames: u64,
}

impl TransientQuery {
    pub const MIN_DBFS: f32 = -72.;
    pub const PAGE_FRAMES: u64 = 65_536;

    pub fn window_frames(rate: u32) -> u64 {
        // Approximately two milliseconds, including at fractional kHz rates.
        ((u64::from(rate) + 250) / 500).max(1)
    }

    pub fn page_end(&self, rate: u32, length: u64) -> Option<u64> {
        if !(1..=768_000).contains(&rate) || self.offset_frames >= length {
            return None;
        }
        // Limit the number of decisions as well as the amount of input.
        let count = Self::PAGE_FRAMES.min(1024 * Self::window_frames(rate));
        Some(self.offset_frames.saturating_add(count).min(length))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransientMarker {
    /// Absolute native frame boundary immediately before the attack in the static direction.
    pub source_frame: u64,
    pub source_seconds: f64,
    /// Output seconds from the placement start, after stretch and warp.
    pub local_seconds: f64,
    /// Zero-based project beat, suitable for seek.
    pub beat: f64,
    pub peak_dbfs: f32,
    /// An onset at the leading edge cannot split the placement.
    pub slice_candidate: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransientPage {
    pub revision: u64,
    pub media_generation: u64,
    pub clip_uid: String,
    pub id: String,
    pub fingerprint: String,
    pub sample_rate: u32,
    pub channels: usize,
    /// Static clip direction used for all markers and page offsets.
    pub reverse: bool,
    /// A direction lane exists for this clip. Its changes are absent from marker positions.
    pub reverse_automation_ignored: bool,
    /// Absolute, ascending half-open native frame interval of the entire cut.
    pub source_start_frame: u64,
    pub source_end_frame: u64,
    pub start_beat: f64,
    pub end_beat: f64,
    pub duration_seconds: f64,
    pub threshold_dbfs: f32,
    /// This page owns [offset_frames, end_offset_frames) in the static direction.
    pub offset_frames: u64,
    pub end_offset_frames: u64,
    pub next_offset_frames: Option<u64>,
    pub markers: Vec<TransientMarker>,
}

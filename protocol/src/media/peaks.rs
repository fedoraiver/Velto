use crate::BeatRange;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Columns divide the entire requested interval, independently of page boundaries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PeakQuery {
    pub revision: u64,
    pub clip_uid: String,
    pub start: f64,
    pub end: f64,
    #[schemars(range(min = 1, max = 65536))]
    pub columns: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 1024))]
    pub limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_generation: Option<u64>,
}

impl PeakQuery {
    pub const PAGE_SIZE: u32 = 1024;

    pub fn page(&self, clip: BeatRange) -> Result<Range<u32>, &'static str> {
        let range = BeatRange {
            start: self.start,
            end: self.end,
        };
        if self.start < clip.start || !range.within(clip.end) {
            return Err("Expected a nonempty beat interval within the media clip.");
        }
        let offset = self.offset.unwrap_or(0);
        let limit = self.limit.unwrap_or(Self::PAGE_SIZE);
        if !(1..=65536).contains(&self.columns) || offset >= self.columns {
            return Err("Use 1 to 65536 columns and a zero-based offset below columns.");
        }
        if !(1..=Self::PAGE_SIZE).contains(&limit) {
            return Err("Use a page limit from 1 to 1024.");
        }
        Ok(offset..(offset + limit).min(self.columns))
    }

    pub fn beat(&self, boundary: u32) -> f64 {
        if boundary == self.columns {
            self.end
        } else {
            self.start + (self.end - self.start) * (f64::from(boundary) / f64::from(self.columns))
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PeakPage {
    pub revision: u64,
    pub media_generation: u64,
    pub clip_uid: String,
    pub id: String,
    pub prepared: bool,
    pub start: f64,
    pub end: f64,
    pub columns: u32,
    pub offset: u32,
    pub next_offset: Option<u32>,
    /// Signed minimum and maximum across both channels, in project order.
    pub peaks: Vec<[f32; 2]>,
}

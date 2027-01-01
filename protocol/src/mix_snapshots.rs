//! A snapshot stores base strip controls. Automation and transport are separate layers.
use crate::{Project, Track, identifier};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const MAX_SNAPSHOTS: usize = 128;
pub const MAX_TRACKS: usize = 1024;
pub const MAX_NAME_BYTES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Save,
    Rename,
    Recall,
    Delete,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub revision: u64,
    pub action: Action,
    #[schemars(description = "Stable snapshot ID. Choose an unused identifier for save.")]
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Required for save and rename. One line, up to 256 UTF-8 bytes.")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Save only. Unique track IDs including buses. Omit for all tracks.")]
    pub tracks: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub id: String,
    pub name: String,
    pub tracks: Vec<Strip>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strip {
    pub track: String,
    /// A deleted track's textual ID may be reused. Both identities must match.
    pub mix_uid: String,
    pub gain_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
}

pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= MAX_NAME_BYTES && !name.chars().any(char::is_control)
}

impl Strip {
    pub fn capture(track: &Track, mix_uid: String) -> Self {
        Self {
            track: track.id.clone(),
            mix_uid,
            gain_db: track.gain_db,
            pan: track.pan,
            mute: track.mute,
            solo: track.solo,
        }
    }

    pub fn changed(&self, live: &Track) -> bool {
        self.gain_db != live.gain_db
            || self.pan != live.pan
            || self.mute != live.mute
            || self.solo != live.solo
    }
}

/// Keep stale entries visible so users can inspect or delete an unusable snapshot.
pub enum Comparison<'a> {
    Included(&'a Track, &'a Strip),
    Excluded(&'a Track),
    Missing(&'a Strip),
    Replaced(&'a Track, &'a Strip),
}

impl Snapshot {
    pub fn validate(&self) -> Result<(), String> {
        if !identifier(&self.id) || !valid_name(&self.name) {
            return Err("Use a valid mix snapshot ID and a nonempty single-line name of at most 256 UTF-8 bytes.".into());
        }
        if !(1..=MAX_TRACKS).contains(&self.tracks.len()) {
            return Err("Use 1 to 1024 tracks per mix snapshot.".into());
        }
        let mut ids = HashSet::new();
        let mut uids = HashSet::new();
        for strip in &self.tracks {
            if !identifier(&strip.track)
                || !identifier(&strip.mix_uid)
                || !ids.insert(&strip.track)
                || !uids.insert(&strip.mix_uid)
            {
                return Err("Use unique track IDs and mix UIDs in a mix snapshot.".into());
            }
            if !(-90.0..=12.0).contains(&strip.gain_db)
                || !(-1.0..=1.0).contains(&strip.pan)
                || (strip.mute && strip.solo)
            {
                return Err(format!("Invalid mix settings for track '{}'.", strip.track));
            }
        }
        Ok(())
    }

    /// Compare base values at the current revision without sampling automation.
    pub fn compare<'a>(&'a self, project: &'a Project) -> Vec<Comparison<'a>> {
        let mut saved: HashMap<_, _> = self.tracks.iter().map(|s| (s.track.as_str(), s)).collect();
        let mut rows = Vec::with_capacity(project.tracks.len());
        for track in &project.tracks {
            rows.push(match saved.remove(track.id.as_str()) {
                None => Comparison::Excluded(track),
                Some(s) if track.mix_uid.as_ref() == Some(&s.mix_uid) => {
                    Comparison::Included(track, s)
                }
                Some(s) => Comparison::Replaced(track, s),
            });
        }
        for strip in &self.tracks {
            if saved.contains_key(strip.track.as_str()) {
                rows.push(Comparison::Missing(strip));
            }
        }
        rows
    }
}

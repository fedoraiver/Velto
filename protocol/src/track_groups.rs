//! Track edit groups share selected edits independently of audio routing.
use crate::{Project, parameters::Parameter};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    Gain,
    Pan,
    Color,
    Mute,
    Solo,
}

impl Link {
    pub const ALL: [Self; 5] = [Self::Gain, Self::Pan, Self::Color, Self::Mute, Self::Solo];

    pub fn key(self) -> &'static str {
        match self {
            Self::Gain => "gain",
            Self::Pan => "pan",
            Self::Color => "color",
            Self::Mute => "mute",
            Self::Solo => "solo",
        }
    }
}

impl From<Parameter> for Link {
    fn from(parameter: Parameter) -> Self {
        match parameter {
            Parameter::Gain => Self::Gain,
            Parameter::Pan => Self::Pan,
            Parameter::Mute => Self::Mute,
            Parameter::Solo => Self::Solo,
        }
    }
}

/// A member is identified by its real track ID, independent of display order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackGroup {
    pub id: String,
    pub tracks: Vec<String>,
    pub links: Vec<Link>,
    pub paused: bool,
    pub line: usize,
}

impl TrackGroup {
    /// Source line shifts alone do not change the group.
    pub fn same_definition(&self, other: &Self) -> bool {
        self.id == other.id
            && self.tracks == other.tracks
            && self.links == other.links
            && self.paused == other.paused
    }

    pub fn links(&self, field: Link) -> bool {
        !self.paused && self.links.contains(&field)
    }

    pub fn contains(&self, track: &str) -> bool {
        self.tracks.iter().any(|id| id == track)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum GroupEdit {
    #[schemars(
        description = "Create a group with a new stable ID and at least two distinct, ungrouped track IDs. Gain and pan follow relative changes. Color, mute and solo follow the requested value. Use [] for no links."
    )]
    Create {
        id: String,
        tracks: Vec<String>,
        links: Vec<Link>,
        #[serde(default)]
        paused: bool,
    },
    #[schemars(
        description = "Replace the supplied member list, link list or pause state. Omitted fields retain their values. Pausing keeps membership and links."
    )]
    Update {
        id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        tracks: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        links: Option<Vec<Link>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        paused: Option<bool>,
    },
    #[schemars(description = "Remove the group, retaining all tracks and their current values.")]
    Delete { id: String },
}

impl Project {
    pub fn track_group(&self, track_id: &str) -> Option<&TrackGroup> {
        self.track_groups
            .iter()
            .find(|group| group.contains(track_id))
    }

    /// Other members in Arrangement order, including while edit linking is paused.
    pub fn other_group_tracks(&self, track_id: &str) -> Vec<&str> {
        let Some(group) = self.track_group(track_id) else {
            return Vec::new();
        };
        if !self.tracks.iter().any(|track| track.id == track_id) {
            return Vec::new();
        }
        let members: HashSet<_> = group.tracks.iter().map(String::as_str).collect();
        self.tracks
            .iter()
            .map(|track| track.id.as_str())
            .filter(|&id| id != track_id && members.contains(id))
            .collect()
    }
}

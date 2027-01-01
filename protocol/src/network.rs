//! A single-entry, single-exit mixer network in project source.
//! Planning describes ordinary tracks and slots. It grants no access to plugins.
mod plan;
mod template;
#[cfg(test)]
mod tests;

use crate::plugins::{PluginDevice, PluginFormat};
use crate::routing::{Insert, SendRoute};
use crate::source::{MAX_BYTES, MAX_LINE};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const PREFIX: &str = "# velto-network ";
pub const INPUT: &str = "input";
pub const OUTPUT: &str = "output";
pub const MAX_NODES: usize = 64;
pub const MAX_EDGES: usize = 128;
pub const MAX_GROUPS: usize = MAX_NODES;
// Each declaration owns a different source track in the project.
const MAX_TRACKS: usize = 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Network {
    pub id: String,
    pub source: String,
    pub target: Option<String>,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    #[serde(default, deserialize_with = "read_device")]
    #[schemars(with = "Option<EditDevice>")]
    pub device: Option<PluginDevice>,
}

// PluginDevice also occurs in snapshots, where unknown fields are tolerated.
// Never silently discard an unexpected device field from an edit.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EditDevice {
    format: PluginFormat,
    instance_id: String,
    class_id: String,
    fingerprint: Option<String>,
    bypassed: bool,
}

fn read_device<'de, D: Deserializer<'de>>(d: D) -> Result<Option<PluginDevice>, D::Error> {
    Ok(
        Option::<EditDevice>::deserialize(d)?.map(|device| PluginDevice {
            format: device.format,
            instance_id: device.instance_id,
            class_id: device.class_id,
            fingerprint: device.fingerprint,
            bypassed: device.bypassed,
        }),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Kind {
    Instrument,
    Effect,
    Split,
    Merge,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub nodes: Vec<String>,
}

/// Only the network-owned routing and slots. The first row is the existing source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlannedTrack {
    pub id: String,
    pub output: Option<String>,
    pub inserts: Vec<Insert>,
    pub sends: Vec<SendRoute>,
}

impl Network {
    fn owned_ids(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.id.as_str())
            .chain(self.nodes.iter().map(|node| node.id.as_str()))
            .chain(self.edges.iter().map(|edge| edge.id.as_str()))
            .chain(self.groups.iter().map(|group| group.id.as_str()))
            .chain(self.nodes.iter().filter_map(|node| {
                node.device
                    .as_ref()
                    .map(|device| device.instance_id.as_str())
            }))
    }
}

/// Read declarations in source order. Other lines belong to the project parser.
/// The engine must still check the physical tracks, devices and their resources.
pub fn read(source: &str) -> Result<Vec<Network>, String> {
    if source.len() > MAX_BYTES {
        return Err("Project file exceeds 4 MiB.".into());
    }
    let mut networks = Vec::new();
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim_start();
        let Some(json) = trimmed.strip_prefix(PREFIX) else {
            if trimmed
                .strip_prefix(PREFIX.trim_end())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
            {
                return Err(format!("Line {}: Invalid network declaration.", index + 1));
            }
            continue;
        };
        let error = |message: String| format!("Line {}: {message}", index + 1);
        if line.len() > MAX_LINE || networks.len() >= MAX_TRACKS {
            return Err(error(
                "Network declarations exceed the project limits.".into(),
            ));
        }
        if !json.trim_start().starts_with('{') {
            return Err(error("Expected a network object.".into()));
        }
        let network: Network = serde_json::from_str(json).map_err(|e| error(e.to_string()))?;
        network.validate().map_err(error)?;
        if network.nodes.is_empty() {
            return Err(error(
                "An empty network is only valid as a removal request.".into(),
            ));
        }
        networks.push(network);
    }
    check_dependencies(&networks)?;
    Ok(networks)
}

fn check_dependencies(networks: &[Network]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    let mut tracks = BTreeSet::new();
    let mut routes = BTreeMap::new();
    for network in networks {
        if routes
            .insert(network.source.as_str(), network.target.as_deref())
            .is_some()
        {
            return Err(format!(
                "Multiple networks own source '{}'.",
                network.source
            ));
        }
        tracks.insert(network.source.as_str());
        tracks.extend(network.target.as_deref());
        for id in network.owned_ids() {
            if !ids.insert(id) {
                return Err(format!("Duplicate network object ID '{id}'."));
            }
        }
    }
    for node in networks.iter().flat_map(|network| &network.nodes) {
        if tracks.contains(node.id.as_str()) {
            return Err(format!(
                "Node '{}' conflicts with an external track.",
                node.id
            ));
        }
        if node.kind != Kind::Instrument {
            tracks.insert(node.id.as_str());
        }
    }
    if tracks.len() > MAX_TRACKS {
        return Err("Networks exceed the project limit of 1,024 tracks.".into());
    }

    // Each source has one successor at most. Retire completed paths so shared
    // downstream networks are traversed once, even for a long chain of buses.
    while let Some((&source, _)) = routes.first_key_value() {
        let mut path = BTreeSet::new();
        let mut next = Some(source);
        while let Some(track) = next {
            if !path.insert(track) {
                return Err(format!("Network routing creates a cycle at '{track}'."));
            }
            next = routes.remove(track).flatten();
        }
    }
    Ok(())
}

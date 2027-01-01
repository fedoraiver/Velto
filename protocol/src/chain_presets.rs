//! A library selection carries no file names, state bytes or native permissions.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// An explicit omission is distinct from a mapping the user has not reviewed.
pub const SKIP: &str = "@skip";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChainLoad {
    #[schemars(description = "Current destination project revision.")]
    pub revision: u64,
    #[schemars(description = "Append to this track, preserving existing inserts.")]
    pub track: String,
    #[schemars(description = "Immutable local chain ID from list_chain_presets.")]
    pub preset: String,
    #[serde(default)]
    #[schemars(
        description = "Map each external track or track:insert from preview to a destination track or track:insert. Use @skip to omit an optional route and keep the current main output."
    )]
    pub mappings: BTreeMap<String, String>,
    #[serde(default)]
    #[schemars(
        description = "Keep missing or unverified processors as offline placeholders with their original identity. Never starts or authorizes a plug-in."
    )]
    pub allow_missing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Omit for preview. Apply requires the confirmation from an unchanged preview."
    )]
    pub confirmation: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ChainSummary {
    pub id: String,
    pub name: String,
    pub slots: usize,
    pub states: usize,
    pub parameter_curves: usize,
    pub sends: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SlotPreview {
    pub slot: String,
    pub name: Option<String>,
    pub latency_frames: usize,
    pub device: Option<crate::plugins::PluginDevice>,
    pub state_version: Option<u32>,
    /// Evidence for the exact format, class and fingerprint in the local catalog.
    pub pinned_module: Option<String>,
    pub class_fingerprint: Option<String>,
}

impl SlotPreview {
    pub fn needs_acknowledgement(&self) -> bool {
        self.device.is_some() && self.pinned_module.as_deref() != Some("scan_match")
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ChainRouting {
    pub output: Option<String>,
    pub sends: Vec<(String, crate::routing::SendRoute)>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ChainPreview {
    pub revision: u64,
    pub track: String,
    pub preset: String,
    pub owner: String,
    pub slots: Vec<SlotPreview>,
    pub output: Option<String>,
    pub sends: Vec<(String, crate::routing::SendRoute)>,
    pub parts: Vec<crate::plugins::InstrumentPart>,
    /// True for a required instrument part destination. Other endpoints allow @skip.
    pub references: BTreeMap<String, bool>,
    /// Final output and new sends only, read from the validated candidate.
    pub resolved: Option<ChainRouting>,
    pub parameter_curves: usize,
    pub problem: Option<String>,
    pub confirmation: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chain_presets_take_only_a_library_selection_and_mapping_choices() {
        let mut request = json!({"revision":1, "track":"lead", "preset":"selection"});
        let load: ChainLoad = serde_json::from_value(request.clone()).unwrap();
        assert!(!load.allow_missing && load.confirmation.is_none() && load.mappings.is_empty());
        for field in ["path", "bytes", "start", "trusted", "ara", "generation"] {
            request[field] = true.into();
            assert!(serde_json::from_value::<ChainLoad>(request.clone()).is_err());
            request.as_object_mut().unwrap().remove(field);
        }
    }
}

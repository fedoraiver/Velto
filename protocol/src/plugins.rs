//! Local discovery results never carry native execution permissions.
use serde::{Deserialize, Serialize};

/// Stable project identity is independent of the discovery path and current state.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PluginDevice {
    pub instance_id: String,
    pub class_id: String,
    pub fingerprint: Option<String>,
    pub bypassed: bool,
}

impl PluginDevice {
    pub fn vst3(
        instance_id: String,
        class_id: &str,
        fingerprint: Option<&str>,
        bypassed: bool,
    ) -> Result<Self, String> {
        if !crate::identifier(&instance_id)
            || class_id.len() != 32
            || !class_id.bytes().all(|c| c.is_ascii_hexdigit())
            || class_id.bytes().all(|c| c == b'0')
            || fingerprint
                .is_some_and(|s| s.len() != 64 || !s.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err("Expected an instance ID, nonzero VST3 class ID (32 hex digits) and optional SHA-256 fingerprint.".into());
        }
        Ok(Self {
            instance_id,
            class_id: class_id.to_ascii_uppercase(),
            fingerprint: fingerprint.map(str::to_ascii_lowercase),
            bypassed,
        })
    }

    pub fn plugin_id(&self) -> String {
        format!("vst3_{}", self.class_id)
    }
}

impl crate::Project {
    pub fn plugin_devices(
        &self,
    ) -> impl Iterator<Item = (&crate::Track, usize, &crate::routing::Insert, &PluginDevice)> {
        self.tracks.iter().flat_map(|track| {
            track
                .inserts
                .iter()
                .enumerate()
                .filter_map(move |(i, slot)| {
                    slot.device.as_ref().map(|device| (track, i, slot, device))
                })
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PluginCatalog {
    pub busy: bool,
    pub discovered: bool,
    pub error: Option<String>,
    pub modules: Vec<PluginModule>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginModule {
    pub id: String,
    pub path: String,
    pub fingerprint: Option<String>,
    pub source: PluginSource,
    pub classes: Vec<PluginClass>,
    pub duplicates: Vec<String>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginSource {
    File,
    ModuleInfo,
    Factory,
    Cache,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginClass {
    pub cid: String,
    pub name: String,
    pub vendor: String,
}

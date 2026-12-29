//! Local discovery results never carry native execution permissions.
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum PluginFormat {
    #[default]
    Vst3,
    Clap,
}

impl PluginFormat {
    pub fn key(self) -> &'static str {
        match self {
            Self::Vst3 => "vst3",
            Self::Clap => "clap",
        }
    }

    pub fn valid_id(self, id: &str) -> bool {
        match self {
            Self::Vst3 => {
                id.len() == 32
                    && id.bytes().all(|c| c.is_ascii_hexdigit())
                    && id.bytes().any(|c| c != b'0')
            }
            Self::Clap => {
                !id.trim().is_empty() && id.len() <= 256 && !id.chars().any(char::is_control)
            }
        }
    }

    // Native CLAP IDs are case-sensitive UTF-8 strings. Keep the original on
    // the placement and use a bounded, grammar-safe key for opaque resources.
    pub fn plugin_id(self, id: &str) -> String {
        use sha2::{Digest, Sha256};
        match self {
            Self::Vst3 => format!("vst3_{}", id.to_ascii_uppercase()),
            Self::Clap => format!("clap_{:x}", Sha256::digest(id.as_bytes())),
        }
    }
}

/// Stable project identity is independent of the discovery path and current state.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PluginDevice {
    #[serde(default)]
    pub format: PluginFormat,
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
        Self::new(
            PluginFormat::Vst3,
            instance_id,
            class_id,
            fingerprint,
            bypassed,
        )
    }

    pub fn new(
        format: PluginFormat,
        instance_id: String,
        class_id: &str,
        fingerprint: Option<&str>,
        bypassed: bool,
    ) -> Result<Self, String> {
        if !crate::identifier(&instance_id)
            || !format.valid_id(class_id)
            || fingerprint
                .is_some_and(|s| s.len() != 64 || !s.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err(match format {
                PluginFormat::Vst3 => "Expected an instance ID, nonzero VST3 class ID (32 hex digits) and optional SHA-256 fingerprint.",
                PluginFormat::Clap => "Expected an instance ID, nonblank CLAP ID (up to 256 UTF-8 bytes without control characters) and optional SHA-256 fingerprint.",
            }.into());
        }
        Ok(Self {
            instance_id,
            format,
            class_id: match format {
                PluginFormat::Vst3 => class_id.to_ascii_uppercase(),
                PluginFormat::Clap => class_id.to_owned(),
            },
            fingerprint: fingerprint.map(str::to_ascii_lowercase),
            bypassed,
        })
    }

    pub fn plugin_id(&self) -> String {
        self.format.plugin_id(&self.class_id)
    }
}

/// One linear instrument track. Numbering is one-based at the project boundary.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstrumentPart {
    pub id: String,
    pub instance: String,
    pub track: String,
    pub name: String,
    pub midi_channel: u8,
    pub output: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixer_insert: Option<u16>,
}

impl InstrumentPart {
    pub fn send_id(&self) -> String {
        format!("part_{}", self.id)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !crate::identifier(&self.send_id())
            || !crate::identifier(&self.id)
            || !crate::identifier(&self.instance)
            || !crate::identifier(&self.track)
        {
            return Err("Use valid IDs and at most 123 bytes for the part ID.".into());
        }
        if self.name.trim().is_empty()
            || self.name.len() > 256
            || self.name.chars().any(char::is_control)
        {
            return Err("Supply a single-line part name up to 256 bytes.".into());
        }
        if !(1..=16).contains(&self.output)
            || !(1..=16).contains(&self.midi_channel)
            || self.mixer_insert.is_some_and(|i| !(1..=500).contains(&i))
        {
            return Err(
                "Use MIDI channel and stereo output 1..16 and optional mixer insert 1..500.".into(),
            );
        }
        Ok(())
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
    #[serde(default)]
    pub format: PluginFormat,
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

/// A placement hint from discovery metadata. Hosts must still validate runtime
/// capabilities and obtain permission before loading a plug-in.
#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PluginRole {
    Instrument,
    Effect,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PluginClass {
    /// Derived by the engine for public catalog entries, never trusted from the cache.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plugin_id: String,
    pub cid: String,
    pub name: String,
    pub vendor: String,
    #[serde(default)]
    pub role: PluginRole,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_class_defaults_legacy_roles_and_round_trips_catalog_hints() {
        let mut class: PluginClass = serde_json::from_str(
            r#"{"cid":"com.example.test","name":"Instrument","vendor":"Fixture"}"#,
        )
        .unwrap();
        assert_eq!(class.role, PluginRole::Unknown);
        for (role, key) in [
            (PluginRole::Instrument, "instrument"),
            (PluginRole::Effect, "effect"),
            (PluginRole::Unknown, "unknown"),
        ] {
            class.role = role;
            let value = serde_json::to_value(&class).unwrap();
            assert_eq!(value["role"], key);
            assert_eq!(
                serde_json::from_value::<PluginClass>(value).unwrap().role,
                role
            );
        }
    }
}

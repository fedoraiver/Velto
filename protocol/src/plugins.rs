//! Local discovery results never carry native execution permissions.
mod comments;
pub use comments::{is_plugin_device_comment, plugin_device_names};
use serde::{Deserialize, Serialize};

/// Cached admission failures must remain failures until explicit revalidation.
pub const PREVIOUS_VST2_LIMITS: &str =
    "VST2 supports 0 to 8 input channels and 1 to 32 output channels.";

/// Independent budgets for loading a host and opening a native editor.
pub const PLUGIN_LOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum PluginFormat {
    #[default]
    Vst3,
    Clap,
    Vst2,
    #[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), schemars(skip))]
    Auv2,
    #[cfg_attr(not(all(target_os = "macos", target_arch = "aarch64")), schemars(skip))]
    Auv3,
}

impl PluginFormat {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Vst3 => "vst3",
            Self::Clap => "clap",
            Self::Vst2 => "vst2",
            Self::Auv2 => "auv2",
            Self::Auv3 => "auv3",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "vst3" => Some(Self::Vst3),
            "clap" => Some(Self::Clap),
            "vst2" => Some(Self::Vst2),
            "auv2" => Some(Self::Auv2),
            "auv3" => Some(Self::Auv3),
            _ => None,
        }
    }

    pub const fn extension(self) -> &'static str {
        match self {
            Self::Vst2 => "dll",
            Self::Vst3 | Self::Clap => self.key(),
            Self::Auv2 => "component",
            Self::Auv3 => "appex",
        }
    }

    /// Audio Units are discovered through the system registry, never by extension.
    pub const fn is_audio_unit(self) -> bool {
        matches!(self, Self::Auv2 | Self::Auv3)
    }

    /// Existing projects retain all identities on every platform. New Audio
    /// Unit instances require a Mac, including offline placeholders.
    pub const fn can_add(self) -> bool {
        !self.is_audio_unit() || cfg!(all(target_os = "macos", target_arch = "aarch64"))
    }

    /// Project declarations only. The host verifies the instrument, note input
    /// and requested outputs before admitting a particular instance.
    pub fn supports_instrument_parts(self) -> bool {
        matches!(
            self,
            Self::Vst3 | Self::Vst2 | Self::Clap | Self::Auv2 | Self::Auv3
        )
    }

    pub fn valid_id(self, id: &str) -> bool {
        let nonzero_hex = |digits| {
            id.len() == digits
                && id.bytes().all(|c| c.is_ascii_hexdigit())
                && id.bytes().any(|c| c != b'0')
        };
        match self {
            Self::Vst3 => nonzero_hex(32),
            Self::Vst2 => nonzero_hex(8),
            // AudioComponentDescription type, subtype and manufacturer, in order.
            Self::Auv2 | Self::Auv3 => {
                nonzero_hex(24)
                    && id
                        .as_bytes()
                        .chunks_exact(8)
                        .all(|field| field != b"00000000")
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
            Self::Vst3 | Self::Vst2 | Self::Auv2 | Self::Auv3 => {
                format!("{}_{}", self.key(), id.to_ascii_uppercase())
            }
            Self::Clap => format!("clap_{:x}", Sha256::digest(id.as_bytes())),
        }
    }
}

/// Stable project identity is independent of the discovery path and current state.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PluginDevice {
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
                PluginFormat::Vst2 => "Expected an instance ID, nonzero VST2 uniqueID (8 hex digits) and optional SHA-256 fingerprint.",
                PluginFormat::Clap => "Expected an instance ID, nonblank CLAP ID (up to 256 UTF-8 bytes without control characters) and optional SHA-256 fingerprint.",
                PluginFormat::Auv2 | PluginFormat::Auv3 => "Expected an instance ID, Audio Unit type, subtype and manufacturer (8 hex digits each, all nonzero) and optional SHA-256 registry metadata fingerprint.",
            }.into());
        }
        Ok(Self {
            instance_id,
            format,
            class_id: match format {
                PluginFormat::Vst3
                | PluginFormat::Vst2
                | PluginFormat::Auv2
                | PluginFormat::Auv3 => class_id.to_ascii_uppercase(),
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
    /// Output 1 is the main path. Other outputs use auxiliary bus output - 1.
    #[schemars(range(min = 1, max = u32::MAX))]
    pub output: u32,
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
        if self.output == 0
            || !(1..=16).contains(&self.midi_channel)
            || self.mixer_insert.is_some_and(|i| !(1..=500).contains(&i))
        {
            return Err(
                "Use MIDI channel 1..16, a positive output number and optional mixer insert 1..500."
                    .into(),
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
    pub format: PluginFormat,
    pub id: String,
    pub path: String,
    pub fingerprint: Option<String>,
    pub source: PluginSource,
    pub classes: Vec<PluginClass>,
    pub duplicates: Vec<String>,
    pub error: Option<String>,
    /// Native scan only. Classes on a failed module are for display only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan: Option<PluginScan>,
}

impl PluginModule {
    /// Registration metadata identifies a class before a scanner validates it.
    pub fn needs_audio_unit_scan(&self) -> bool {
        self.format.is_audio_unit()
            && (self.error.is_some()
                || !matches!(self.source, PluginSource::Factory | PluginSource::Cache)
                || self.scan.is_none_or(|s| s.outcome != ScanOutcome::Success))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanOutcome {
    Success,
    Timeout,
    Crash,
    UnsupportedLayout,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStage {
    Starting,
    Verifying,
    Loading,
    Initializing,
    Factory,
    Enumerating,
    CheckingLayout,
    Closing,
    Unloading,
    Finalizing,
    Exiting,
    Complete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DeclaredIo {
    /// Raw channel counts, before grouping stereo pairs or checking host limits.
    pub inputs: i32,
    pub outputs: i32,
}

impl DeclaredIo {
    /// Group adjacent VST2 pins into stereo buses, including the main pair.
    /// A final unpaired pin uses one mono bus. The host checks its resource
    /// budget separately before allocating buffers for the declared pins.
    pub fn vst2_buses(self) -> Option<(u32, u32)> {
        let inputs = u32::try_from(self.inputs).ok()?.div_ceil(2);
        let outputs = u32::try_from(self.outputs).ok()?.div_ceil(2);
        (outputs > 0).then_some((inputs, outputs))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PluginScan {
    pub outcome: ScanOutcome,
    /// Last observed native stage. Older cache entries lack progress and timing.
    pub stage: Option<ScanStage>,
    pub elapsed_ms: Option<u64>,
    pub limit_ms: Option<u64>,
    pub declared_io: Option<DeclaredIo>,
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
    pub role: PluginRole,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vst2_buses_group_declared_pins_independently_of_host_budgets() {
        for (inputs, outputs, expected) in [
            (0, 1, Some((0, 1))),
            (1, 2, Some((1, 1))),
            (16, 34, Some((8, 17))),
            (17, 35, Some((9, 18))),
            (64, 128, Some((32, 64))),
            (i32::MAX, i32::MAX, Some((1 << 30, 1 << 30))),
            (0, 0, None),
            (2, 0, None),
            (-1, 2, None),
            (2, -1, None),
            (i32::MIN, 2, None),
            (2, i32::MIN, None),
        ] {
            let io = DeclaredIo { inputs, outputs };
            assert_eq!(io.vst2_buses(), expected, "{io:?}");
        }
    }

    #[test]
    fn instrument_output_numbers_preserve_the_full_unsigned_range() {
        let mut row = serde_json::json!({
            "id":"part", "instance":"rack", "track":"keys", "name":"Keys",
            "midi_channel":1, "output":u32::MAX
        });
        let part: InstrumentPart = serde_json::from_value(row.clone()).unwrap();
        part.validate().unwrap();
        assert_eq!(serde_json::to_value(part).unwrap(), row);
        row["output"] = serde_json::json!(u64::from(u32::MAX) + 1);
        assert!(serde_json::from_value::<InstrumentPart>(row).is_err());
    }

    #[test]
    fn vst2_identity_keeps_the_unsigned_id_separate_from_the_module() {
        let format = PluginFormat::Vst2;
        let new =
            |id: &str, pin: Option<&str>| PluginDevice::new(format, "rack".into(), id, pin, false);
        let device = new("deadBeef", Some(&"A".repeat(64))).unwrap();
        assert_eq!(device.class_id, "DEADBEEF");
        assert_eq!(device.fingerprint, Some("a".repeat(64)));
        assert_eq!(device.plugin_id(), "vst2_DEADBEEF");
        assert_eq!(format.plugin_id("deadbeef"), device.plugin_id());
        assert_eq!(
            new("DEADBEEF", None).unwrap().plugin_id(),
            device.plugin_id()
        );
        assert!(new("FFFFFFFF", None).is_ok());
        assert!(new("00000001", None).is_ok());
        assert!(new("DEADBEEF", Some("1234")).is_err());
        for id in ["00000000", "abcdefg0", "1234567", "012345678", "+0000001"] {
            assert!(new(id, None).is_err(), "{id}");
        }
    }

    #[test]
    fn audio_unit_identity_requires_three_nonzero_fields_and_includes_the_version() {
        let cid = "61756d756162636441424344";
        for format in [PluginFormat::Auv2, PluginFormat::Auv3] {
            assert!(format.is_audio_unit());
            assert!(format.supports_instrument_parts());
            let device = PluginDevice::new(format, "keys".into(), cid, None, false).unwrap();
            assert_eq!(device.class_id, cid.to_ascii_uppercase());
            assert_eq!(
                device.plugin_id(),
                format!("{}_{}", format.key(), device.class_id)
            );
            assert_eq!(format.plugin_id(cid), device.plugin_id());
            assert!(format.valid_id("0000000100000001FFFFFFFF"));
            for invalid in [
                "000000006162636441424344",
                "61756D750000000041424344",
                "61756D756162636400000000",
                "61756D75616263644142434G",
                "61756D75616263644142434",
                "61756D7561626364414243440",
            ] {
                assert!(!format.valid_id(invalid), "{invalid}");
            }
        }
    }

    #[test]
    fn device_and_module_snapshots_require_an_explicit_format() {
        for (format, key, extension) in [
            (PluginFormat::Vst2, "vst2", "dll"),
            (PluginFormat::Vst3, "vst3", "vst3"),
            (PluginFormat::Clap, "clap", "clap"),
            (PluginFormat::Auv2, "auv2", "component"),
            (PluginFormat::Auv3, "auv3", "appex"),
        ] {
            assert_eq!(PluginFormat::from_key(key), Some(format));
            assert_eq!(format.key(), key);
            assert_eq!(format.extension(), extension);
            assert_eq!(serde_json::to_value(format).unwrap(), key);
        }
        assert_eq!(PluginFormat::from_key("dll"), None);
        let mut row = serde_json::json!({
            "instance_id":"rack", "class_id":"1234567890ABCDEF1234567890ABCDEF", "bypassed":false
        });
        assert!(serde_json::from_value::<PluginDevice>(row.clone()).is_err());
        row["format"] = "vst3".into();
        let device: PluginDevice = serde_json::from_value(row).unwrap();
        assert_eq!(device.format, PluginFormat::Vst3);
        assert_eq!(device.plugin_id(), "vst3_1234567890ABCDEF1234567890ABCDEF");
        let mut module = serde_json::json!({
            "id":"fx", "path":"fx.clap", "source":"file", "classes":[], "duplicates":[]
        });
        assert!(serde_json::from_value::<PluginModule>(module.clone()).is_err());
        module["format"] = "clap".into();
        assert_eq!(
            serde_json::from_value::<PluginModule>(module)
                .unwrap()
                .format,
            PluginFormat::Clap
        );
    }

    #[test]
    fn scan_diagnostics_distinguish_zero_channels_from_missing_evidence() {
        let old: PluginScan =
            serde_json::from_value(serde_json::json!({"outcome":"timeout"})).unwrap();
        assert_eq!(
            (old.stage, old.elapsed_ms, old.declared_io),
            (None, None, None)
        );
        let detail = PluginScan {
            outcome: ScanOutcome::UnsupportedLayout,
            stage: Some(ScanStage::CheckingLayout),
            elapsed_ms: Some(0),
            limit_ms: Some(30_000),
            declared_io: Some(DeclaredIo {
                inputs: 0,
                outputs: 33,
            }),
        };
        let value = serde_json::to_value(detail).unwrap();
        assert_eq!(value["outcome"], "unsupported_layout");
        assert_eq!(value["stage"], "checking_layout");
        assert_eq!(value["declared_io"]["inputs"], 0);
        assert_eq!(serde_json::from_value::<PluginScan>(value).unwrap(), detail);
    }

    #[test]
    fn plugin_class_requires_a_role_and_accepts_explicit_unknown() {
        let mut row =
            serde_json::json!({"cid":"com.example.test","name":"Instrument","vendor":"Fixture"});
        assert!(serde_json::from_value::<PluginClass>(row.clone()).is_err());
        for (role, key) in [
            (PluginRole::Instrument, "instrument"),
            (PluginRole::Effect, "effect"),
            (PluginRole::Unknown, "unknown"),
        ] {
            row["role"] = key.into();
            let class: PluginClass = serde_json::from_value(row.clone()).unwrap();
            assert_eq!(class.role, role);
            let value = serde_json::to_value(&class).unwrap();
            assert_eq!(value["role"], key);
        }
    }
}

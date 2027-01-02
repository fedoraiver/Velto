//! Read-only evidence for placed devices. A catalog entry never verifies a
//! restore, grants access or picks a replacement for the pinned processor.
use super::{Manager, PluginDevice, PluginFormat, host::MappingTarget};
use crate::{format::plugin_state_format, plugin_state::StateRef};
use serde::Serialize;
use serde_json::{Value, json};
use velto_protocol::plugins::ScanOutcome;

#[cfg(test)]
mod tests;

/// In increasing order of evidence for *this* pin. Disagreeing successful
/// scans take precedence over either individual claim, regardless of order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Pin {
    Unknown,
    Unpinned,
    Missing,
    FormatMismatch,
    Unverified,
    MetadataMatch,
    ScanFailed,
    ClassIdMismatch,
    ScanMatch,
    ConflictingScans,
}

impl Pin {
    fn merge(self, next: Self) -> Self {
        match (self, next) {
            (Self::ScanMatch, Self::ClassIdMismatch) | (Self::ClassIdMismatch, Self::ScanMatch) => {
                Self::ConflictingScans
            }
            _ => self.max(next),
        }
    }
}

pub(crate) struct ProcessorStatus {
    pub status: &'static str,
    pinned_module: Pin,
    class_fingerprint: &'static str,
    different_fingerprint_modules: Option<usize>,
}

impl Manager {
    /// Check the exact pin independently of other builds advertising the same
    /// class. The public catalog hides some duplicates, so use the originals.
    pub(crate) fn processor_status(
        &self,
        format: PluginFormat,
        cid: &str,
        hash: Option<&str>,
    ) -> ProcessorStatus {
        if self.busy()
            || self.catalog.busy
            || !self.catalog.discovered
            || self.catalog.error.is_some()
        {
            return ProcessorStatus {
                status: "unknown",
                pinned_module: hash.map_or(Pin::Unpinned, |_| Pin::Unknown),
                class_fingerprint: hash.map_or("unpinned", |_| "unknown"),
                different_fingerprint_modules: None,
            };
        }
        let matches_id = |id: &str| match format {
            PluginFormat::Clap => id == cid,
            _ => id.eq_ignore_ascii_case(cid),
        };
        let mut status = "missing";
        let mut different = 0;
        let mut class_without_pin = false;
        let mut pin = hash.map_or(Pin::Unpinned, |_| Pin::Missing);
        for module in &self.catalog.modules {
            let pinned = hash.is_some() && module.fingerprint.as_deref() == hash;
            let outcome = module.scan.map(|s| s.outcome);
            let scanned = outcome == Some(ScanOutcome::Success) && !module.needs_audio_unit_scan();
            if module.format != format {
                if pinned && scanned && module.error.is_none() {
                    pin = pin.merge(Pin::FormatMismatch);
                }
                continue;
            }
            let found = module.classes.iter().any(|c| matches_id(&c.cid));
            // The desktop uses this existing status to offer host controls.
            // Additional diagnostic evidence must not change that decision.
            if found && module.error.is_none() && status != "unauthorized" {
                status = match hash {
                    None => "unpinned",
                    Some(_) if pinned => "unauthorized",
                    Some(_) => "fingerprint_mismatch",
                };
            }
            if module.error.is_some() || (outcome.is_some() && !scanned) {
                if pinned {
                    // A static metadata error is possible before any native scan.
                    pin = pin.merge(if outcome.is_some() {
                        Pin::ScanFailed
                    } else {
                        Pin::Unverified
                    });
                }
                continue;
            }
            if pinned {
                pin = pin.merge(match (scanned, found) {
                    (true, true) => Pin::ScanMatch,
                    (false, true) => Pin::MetadataMatch,
                    (true, false) if !module.duplicates.iter().any(|id| matches_id(id)) => {
                        Pin::ClassIdMismatch
                    }
                    _ => Pin::Unverified,
                });
            } else if found && hash.is_some() {
                if module
                    .fingerprint
                    .as_ref()
                    .is_some_and(|f| f.len() == 64 && f.bytes().all(|b| b.is_ascii_hexdigit()))
                {
                    different += 1;
                } else {
                    class_without_pin = true;
                }
            }
        }
        if format.is_audio_unit() && hash.is_some() && pin != Pin::ScanMatch {
            status = match pin {
                Pin::MetadataMatch | Pin::ScanFailed | Pin::Unverified => "scan_required",
                _ => status,
            };
        }
        let class_fingerprint = match pin {
            Pin::Unpinned => "unpinned",
            Pin::ScanMatch | Pin::MetadataMatch => "match",
            Pin::Missing | Pin::FormatMismatch | Pin::ClassIdMismatch
                if !class_without_pin && different > 0 && status != "unauthorized" =>
            {
                "mismatch"
            }
            _ => "unknown",
        };
        ProcessorStatus {
            status,
            pinned_module: pin,
            class_fingerprint,
            different_fingerprint_modules: hash.map(|_| different),
        }
    }
}

impl ProcessorStatus {
    pub(crate) fn diagnostics(
        &self,
        device: &PluginDevice,
        state: Option<&StateRef>,
        running: Option<&MappingTarget>,
        adapter_target: Option<&str>,
    ) -> Value {
        json!({
            "pinned_module": self.pinned_module,
            "class_fingerprint": self.class_fingerprint,
            "different_fingerprint_modules": self.different_fingerprint_modules,
            "state": state_evidence(device, state),
            "plugin_version": version_evidence(running, adapter_target),
        })
    }
}

/// Mirror the native host's state reference checks. Only a verified restore
/// and readback can establish that the processor accepts the actual bytes.
fn state_evidence(device: &PluginDevice, state: Option<&StateRef>) -> Value {
    let Some(state) = state else {
        return json!({"status":"absent"});
    };
    let expected = device.plugin_id();
    let status = match plugin_state_format(&state.plugin) {
        None => "unknown",
        Some(format) if format != device.format => "format_mismatch",
        Some(_) if state.plugin != expected => "class_id_mismatch",
        Some(_) if state.version != 1 => "state_version_mismatch",
        Some(_) if device.format != PluginFormat::Vst3 && state.controller.is_some() => {
            "unexpected_controller"
        }
        Some(_) => "reference_match",
    };
    json!({"status":status, "expected_plugin_id":expected, "supported_state_version":1})
}

/// The project has no saved product version. Compare only the approved
/// adapter's declared target with the version reported by this generation.
fn version_evidence(running: Option<&MappingTarget>, adapter_target: Option<&str>) -> Value {
    let observed = running
        .map(|t| t.version.as_str())
        .filter(|v| !v.trim().is_empty() && v.len() <= 32 && !v.chars().any(char::is_control));
    let comparison = match (adapter_target, observed) {
        (Some(a), Some(b)) if a == b => "match",
        (Some(_), Some(_)) => "version_changed",
        _ => "unknown",
    };
    json!({
        "adapter_comparison": comparison, "adapter_target": adapter_target,
        "running": observed, "generation": running.map(|t| t.generation),
    })
}

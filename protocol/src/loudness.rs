//! Batch export settings. Each output is measured independently.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MIN_TARGET_LUFS: f64 = -70.;
pub const MIN_TRUE_PEAK_DBTP: f64 = -20.;
/// Eight GiB of stereo f32 scratch space, including the tail.
pub const MAX_LOUDNESS_FRAMES: u64 = 1 << 30;

/// Apply one constant gain per file before encoding. Omit loudness to bypass
/// measurement. Select at least one setting. The peak ceiling takes priority.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("anyOf" = [
    {"required":["target_lufs"], "properties":{"target_lufs":{"type":"number"}}},
    {"required":["true_peak_dbtp"], "properties":{"true_peak_dbtp":{"type":"number"}}}
]))]
pub struct ExportLoudness {
    /// Integrated stereo loudness in LUFS. No loudness gain for files under
    /// 400 ms or with no blocks above the absolute gate.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = MIN_TARGET_LUFS, max = 0))]
    pub target_lufs: Option<f64>,
    /// Maximum estimated true peak in dBTP before encoding. Defaults to 0
    /// with a loudness target. A ceiling alone never raises the level.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = MIN_TRUE_PEAK_DBTP, max = 0))]
    pub true_peak_dbtp: Option<f64>,
}

impl ExportLoudness {
    pub fn validate(self) -> Result<(), &'static str> {
        if self.target_lufs.is_none() && self.true_peak_dbtp.is_none() {
            return Err("Choose a loudness target or a true peak ceiling.");
        }
        if self
            .target_lufs
            .is_some_and(|v| !(MIN_TARGET_LUFS..=0.).contains(&v))
        {
            return Err("Choose a loudness target from -70 to 0 LUFS.");
        }
        if self
            .true_peak_dbtp
            .is_some_and(|v| !(MIN_TRUE_PEAK_DBTP..=0.).contains(&v))
        {
            return Err("Choose a true peak ceiling from -20 to 0 dBTP.");
        }
        Ok(())
    }

    pub fn validate_for_frames(self, frames: u64) -> Result<(), &'static str> {
        self.validate()?;
        if !(1..=MAX_LOUDNESS_FRAMES).contains(&frames) {
            return Err("Loudness processing requires 1 to 1073741824 frames including the tail.");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};

    #[test]
    fn loudness_options_round_trip_independently_and_check_scratch_bounds() {
        for value in [
            json!({"target_lufs":-70.0}),
            json!({"true_peak_dbtp":-20.0}),
            json!({"target_lufs":0.0, "true_peak_dbtp":0.0}),
        ] {
            let options: ExportLoudness = from_value(value.clone()).unwrap();
            assert_eq!(to_value(options).unwrap(), value);
            assert!(options.validate_for_frames(1).is_ok());
            assert!(options.validate_for_frames(MAX_LOUDNESS_FRAMES).is_ok());
            let too_long = MAX_LOUDNESS_FRAMES + 1;
            assert!(options.validate_for_frames(too_long).is_err());
            assert!(options.validate_for_frames(0).is_err());
        }
        assert!(from_value::<ExportLoudness>(json!({"true_peak":-1})).is_err());
        let empty = json!({"target_lufs":null, "true_peak_dbtp":null});
        for value in [json!({}), empty] {
            let options: ExportLoudness = from_value(value).unwrap();
            assert!(options.validate().is_err());
        }
    }

    #[test]
    fn loudness_rejects_nonfinite_and_out_of_range_settings() {
        let invalid = |target, peak| {
            ExportLoudness {
                target_lufs: Some(target),
                true_peak_dbtp: Some(peak),
            }
            .validate()
            .is_err()
        };
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.01] {
            assert!(invalid(bad, -1.));
            assert!(invalid(-23., bad));
        }
        assert!(invalid(-70.1, -1.));
        assert!(invalid(-23., -20.1));
    }
}

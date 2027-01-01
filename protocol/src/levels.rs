//! Session metering before output clipping. All amplitudes are linear, with
//! 1.0 at full scale. Zero denotes silence, including on the JSON wire.
use crate::Project;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const RMS_WINDOW_MS: u32 = 300;
pub const RMS_STEP_MS: u32 = 10;

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Level {
    /// Unweighted RMS per channel over the latest window, or available frames
    /// during startup. No sine-wave reference offset. Display in dBFS.
    pub rms: [f32; 2],
    /// Largest absolute sample on either channel since reset. Display in dBFS.
    pub sample_peak: f32,
    /// Includes intersample peaks and the original samples. Display in dBTP.
    pub true_peak: f32,
    /// Some frames could not be interpolated. Sticky until this strip is reset.
    pub true_peak_incomplete: bool,
    /// Frames since reset with either absolute sample strictly above 1.0.
    pub clipped_frames: u64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Levels {
    pub project: String,
    /// After master gain and metronome, before the preview output clamp.
    pub master: Level,
    /// Post-fader tracks and buses keyed by stable track ID.
    pub tracks: BTreeMap<String, Level>,
}

impl Levels {
    /// Retain only strips that still belong to this project, even at rest.
    pub fn reconcile(&mut self, project: &Project) {
        if self.project != project.id {
            *self = Self {
                project: project.id.clone(),
                ..Default::default()
            };
        }
        let mut old = std::mem::take(&mut self.tracks);
        for track in &project.tracks {
            self.tracks
                .insert(track.id.clone(), old.remove(&track.id).unwrap_or_default());
        }
    }

    /// A session operation. The caller verifies the requested project ID.
    /// Keep the live RMS window and the client's independent peak hold.
    pub fn reset(&mut self, project: &Project, track: Option<&str>) -> Result<(), String> {
        if let Some(id) = track
            && !project.tracks.iter().any(|t| t.id == id)
        {
            return Err(format!("Unknown track '{id}'."));
        }
        if self.project == project.id {
            let target = match track {
                Some(id) => self.tracks.get_mut(id),
                None => Some(&mut self.master),
            };
            if let Some(level) = target {
                *level = Level {
                    rms: level.rms,
                    ..Level::default()
                };
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn levels_reset_is_scoped_and_preserves_live_rms() {
        let project: Project = serde_json::from_value(json!({
            "id":"demo", "id_persisted":true, "title":"Demo", "tempo":120,
            "meter":[4,4], "bars":1, "sections":[], "tracks":[]
        }))
        .unwrap();
        let mut levels = Levels {
            project: project.id.clone(),
            master: Level {
                rms: [0.5, 0.25],
                sample_peak: 1.25,
                true_peak: 1.5,
                true_peak_incomplete: true,
                clipped_frames: 11,
            },
            ..Default::default()
        };
        let wire = serde_json::to_value(&levels).unwrap();
        assert!(levels.reset(&project, Some("missing")).is_err());
        assert_eq!(levels, serde_json::from_value::<Levels>(wire).unwrap());
        levels.reset(&project, None).unwrap();
        assert_eq!(
            levels.master,
            Level {
                rms: [0.5, 0.25],
                ..Default::default()
            }
        );
    }
}

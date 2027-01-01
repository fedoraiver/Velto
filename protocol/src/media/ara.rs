//! Inert, clip-local ARA references. A project never owns a live document or source reader.
use super::{BeatRange, ClipParameter, Project, Region, RegionEdits};
use crate::plugins::PluginFormat;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::{fmt, str::FromStr};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AraBinding {
    pub module_id: String,
    pub class_id: String,
    pub fingerprint: String,
    /// Shared by placements of the same original media and byte snapshot.
    pub source_id: String,
    pub source_fingerprint: String,
    pub sample_rate: u32,
    pub source_frames: i64,
    pub channels: u32,
    /// Unique to one editable copy, independent of the playback clip UID.
    pub modification_id: String,
    /// The immutable document archive contains its own original persistent IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_digest: Option<String>,
    pub bypassed: bool,
}

/// Derived at the current revision. Frame positions are absolute in the original
/// source and playback times are seconds on the project time map.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AraPlayback {
    pub source_rate: f64,
    pub source_frames: i64,
    pub channels: u32,
    pub start_frame: i64,
    pub frame_count: i64,
    pub playback_start: f64,
    pub playback_duration: f64,
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl AraBinding {
    pub fn source_id(media_id: &str, source_fingerprint: &str) -> String {
        let hash = Sha256::new()
            .chain_update(media_id)
            .chain_update([0])
            .chain_update(source_fingerprint);
        format!("s_{:x}", hash.finalize())
    }

    pub fn validate(&self) -> Result<(), String> {
        if !digest(&self.module_id)
            || !PluginFormat::Vst3.valid_id(&self.class_id)
            || self.class_id.bytes().any(|b| b.is_ascii_lowercase())
            || !digest(&self.fingerprint)
        {
            return Err("ARA requires a pinned VST3 module, class and fingerprint.".into());
        }
        if !digest(&self.source_fingerprint)
            || !(1..=768000).contains(&self.sample_rate)
            || !(1..(1i64 << 52)).contains(&self.source_frames)
            || !matches!(self.channels, 1 | 2)
        {
            return Err(
                "Expected a fingerprinted mono or stereo ARA source with valid bounds.".into(),
            );
        }
        if !crate::identifier(&self.source_id)
            || !crate::identifier(&self.modification_id)
            || self.source_id == self.modification_id
        {
            return Err("Use distinct persistent ARA source and modification IDs.".into());
        }
        if self.archive_digest.as_deref().is_some_and(|s| !digest(s)) {
            return Err("Use a lowercase SHA-256 digest for the ARA archive.".into());
        }
        Ok(())
    }
}

// One whitespace-free option value keeps media options in key/value pairs.
impl fmt::Display for AraBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
            self.module_id,
            self.class_id,
            self.fingerprint,
            self.source_id,
            self.source_fingerprint,
            self.sample_rate,
            self.source_frames,
            self.channels,
            self.modification_id,
            self.archive_digest.as_deref().unwrap_or("-"),
            if self.bypassed { "bypass" } else { "on" },
        )
    }
}

impl FromStr for AraBinding {
    type Err = String;

    fn from_str(token: &str) -> Result<Self, String> {
        let mut fields = token.split(':');
        let mut next = || fields.next().ok_or("Incomplete ARA binding.");
        let binding = Self {
            module_id: next()?.into(),
            class_id: next()?.into(),
            fingerprint: next()?.into(),
            source_id: next()?.into(),
            source_fingerprint: next()?.into(),
            sample_rate: next()?.parse().map_err(|_| "Invalid ARA sample rate.")?,
            source_frames: next()?.parse().map_err(|_| "Invalid ARA frame count.")?,
            channels: next()?.parse().map_err(|_| "Invalid ARA channel count.")?,
            modification_id: next()?.into(),
            archive_digest: match next()? {
                "-" => None,
                digest => Some(digest.into()),
            },
            bypassed: match next()? {
                "on" => false,
                "bypass" => true,
                _ => return Err("Use on or bypass for an ARA binding.".into()),
            },
        };
        if fields.next().is_some() {
            return Err("Unexpected trailing ARA fields.".into());
        }
        binding.validate()?;
        Ok(binding)
    }
}

impl RegionEdits {
    pub(super) fn validate_ara_mapping(&self) -> Result<(), String> {
        if self.reverse
            || self.stretch_ratio != 1.
            || self.pitch_semitones != 0.
            || !self.warp.is_empty()
        {
            return Err(
                "ARA clips require forward, original-speed playback without Warp or pitch edits."
                    .into(),
            );
        }
        Ok(())
    }
}

impl Region {
    /// Check even declarations without frame metadata against the pinned native source.
    pub fn ara_frames(&self) -> Result<std::ops::Range<i64>, String> {
        let ara = self.edits.ara.as_ref().ok_or("Expected an ARA binding.")?;
        if ara.source_id != AraBinding::source_id(&self.source, &ara.source_fingerprint) {
            return Err("ARA binding belongs to another media source.".into());
        }
        let end = self.offset_seconds + self.duration_seconds;
        let limit = ara.source_frames as f64 / f64::from(ara.sample_rate);
        if !(self.offset_seconds >= 0. && end.is_finite() && end > self.offset_seconds)
            || end > limit && !BeatRange::same_beat(end, limit)
        {
            return Err("ARA clip exceeds the original source interval.".into());
        }
        let frames = self
            .native_frames(ara.sample_rate, ara.source_frames as u64)
            .ok_or("An ARA clip must contain at least one native source frame.")?;
        Ok(frames.start as i64..frames.end as i64)
    }
}

impl Project {
    /// Run after resolving placements and shared curves, including for text-only edits.
    pub fn validate_ara_bindings(&self) -> Result<(), String> {
        let mut modifications = HashSet::new();
        let mut sources = HashMap::new();
        let mut archives = HashMap::new();
        let mut bound = HashSet::new();
        for clip in self.tracks.iter().flat_map(|t| t.all_clips()) {
            let Some(region) = &clip.media else { continue };
            let Some(ara) = &region.edits.ara else {
                continue;
            };
            bound.insert(clip.uid.as_str());
            if !modifications.insert(&ara.modification_id) {
                return Err(format!(
                    "Duplicate ARA modification on clip '{}'.",
                    clip.uid
                ));
            }
            let native = (
                &ara.source_id,
                ara.sample_rate,
                ara.source_frames,
                ara.channels,
            );
            if sources
                .insert(&region.source, native)
                .is_some_and(|old| old != native)
            {
                return Err(format!(
                    "Inconsistent ARA source for media '{}'.",
                    region.source
                ));
            }
            let owner = (
                &ara.source_id,
                &ara.module_id,
                &ara.class_id,
                &ara.fingerprint,
            );
            if let Some(digest) = &ara.archive_digest
                && archives
                    .insert(digest, owner)
                    .is_some_and(|old| old != owner)
            {
                return Err(
                    "An ARA archive cannot belong to different sources or processors.".into(),
                );
            }
        }
        if !bound.is_empty() {
            for instance in &self.curves.instances {
                if let Some((uid, ClipParameter::Pitch | ClipParameter::Reverse)) =
                    ClipParameter::parse(&instance.target)
                    && bound.contains(uid)
                {
                    return Err(format!(
                        "Remove pitch or reverse automation from ARA clip '{uid}'."
                    ));
                }
            }
        }
        Ok(())
    }
}

//! Stable placement addresses use the original UID even after cross-track moves.
use super::{FadeShape, Region, RegionEdits};
use crate::{Clip, Project, Track, curves::Domain};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClipParameter {
    Gain,
    FadeIn,
    FadeOut,
    FadeInShape,
    FadeOutShape,
    Reverse,
    Offset,
    Duration,
    Envelope,
    Pitch,
    Stretch,
    Warp,
}

impl ClipParameter {
    pub const ALL: [Self; 12] = [
        Self::Gain,
        Self::FadeIn,
        Self::FadeOut,
        Self::FadeInShape,
        Self::FadeOutShape,
        Self::Reverse,
        Self::Offset,
        Self::Duration,
        Self::Envelope,
        Self::Pitch,
        Self::Stretch,
        Self::Warp,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Gain => "gain_db",
            Self::FadeIn => "fade_in_seconds",
            Self::FadeOut => "fade_out_seconds",
            Self::FadeInShape => "fade_in_shape",
            Self::FadeOutShape => "fade_out_shape",
            Self::Reverse => "reverse",
            Self::Offset => "offset_seconds",
            Self::Duration => "duration_seconds",
            Self::Envelope => "envelope",
            Self::Pitch => "pitch_semitones",
            Self::Stretch => "stretch_ratio",
            Self::Warp => "warp",
        }
    }

    pub fn address(self, uid: &str) -> String {
        format!("clip:{uid}:{}", self.key())
    }

    pub fn parse(address: &str) -> Option<(&str, Self)> {
        let (uid, key) = address.strip_prefix("clip:")?.rsplit_once(':')?;
        let (origin, local) = uid.split_once(':')?;
        if !crate::identifier(origin) || !crate::identifier(local) {
            return None;
        }
        Some((uid, Self::ALL.into_iter().find(|p| p.key() == key)?))
    }

    pub fn resolve<'a>(project: &'a Project, address: &str) -> Option<(&'a Track, &'a Clip, Self)> {
        let (uid, parameter) = Self::parse(address)?;
        project.tracks.iter().find_map(|t| {
            let clip = t.clips.iter().find(|c| c.uid == uid && c.media.is_some())?;
            Some((t, clip, parameter))
        })
    }

    pub fn value(self, region: &Region) -> Value {
        let edits = &region.edits;
        match self {
            Self::Gain => json!(edits.gain_db),
            Self::FadeIn => json!(edits.fade_in_seconds),
            Self::FadeOut => json!(edits.fade_out_seconds),
            Self::FadeInShape => json!(edits.fade_in_shape),
            Self::FadeOutShape => json!(edits.fade_out_shape),
            Self::Reverse => json!(edits.reverse),
            Self::Offset => json!(region.offset_seconds),
            Self::Duration => json!(region.duration_seconds),
            Self::Envelope => json!(edits.envelope),
            Self::Pitch => json!(edits.pitch_semitones),
            Self::Stretch => json!(edits.stretch_ratio),
            Self::Warp => json!(edits.warp),
        }
    }

    pub fn domain(self) -> Option<Domain> {
        let (unit, min, max, step) = match self {
            Self::Gain => ("dB", -90., 12., 0.),
            Self::Pitch => ("semitones", -48., 48., 0.),
            Self::FadeIn | Self::FadeOut => ("seconds", 0., f64::MAX, 0.),
            Self::FadeInShape | Self::FadeOutShape => ("index", 0., 2., 1.),
            Self::Reverse => ("boolean", 0., 1., 1.),
            _ => return None,
        };
        Some(Domain {
            unit,
            min,
            max,
            step,
            stepped: step != 0.,
        })
    }

    pub fn describe(self, track: &Track, clip: &Clip, region: &Region) -> Value {
        let domain = self.domain();
        let (kind, unit) = match self {
            Self::Envelope => ("array", "seconds,dB"),
            Self::Warp => ("array", "seconds,source_seconds"),
            Self::Pitch => ("number", "semitones"),
            Self::Stretch => ("number", "ratio"),
            Self::Reverse => ("boolean", "boolean"),
            Self::FadeInShape | Self::FadeOutShape => ("enum", "index"),
            Self::Gain => ("number", "dB"),
            _ => ("number", "seconds"),
        };
        let mut row = json!({"address":self.address(&clip.uid),"track":track.id,"clip":clip.uid,
            "media_id":region.source,"key":self.key(),"unit":unit,"type":kind,
            "value":self.value(region),"writable":true,"automatable":domain.is_some(),
            "min":match self {Self::Offset=>Some(0.),Self::Duration=>Some(f64::EPSILON),
                Self::Stretch=>Some(RegionEdits::MIN_STRETCH),_=>domain.map(|d|d.min)},
            "max":match self {Self::Stretch=>Some(RegionEdits::MAX_STRETCH),
                _=>domain.filter(|d|d.max != f64::MAX).map(|d|d.max)}});
        if kind == "enum" {
            row["choices"] = json!(FadeShape::ALL);
        }
        row
    }

    /// Shared curve instances take precedence over local points inside their own range.
    pub fn at_project(self, project: &Project, clip: &Clip, beat: f64) -> Option<Value> {
        let region = clip.media.as_ref()?;
        if let Some(value) = project.curves.at(&self.address(&clip.uid), beat) {
            return Some(match self {
                Self::Reverse => json!(value != 0.),
                Self::FadeInShape | Self::FadeOutShape => {
                    json!(FadeShape::ALL.get(value as usize)?)
                }
                _ => json!(value),
            });
        }
        if self == Self::Gain && (clip.start..=clip.start + clip.length).contains(&beat) {
            return Some(json!(
                region
                    .edits
                    .gain_at(project.seconds_at(beat) - project.seconds_at(clip.start))
            ));
        }
        Some(self.value(region))
    }
}

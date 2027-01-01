use super::{HashSet, Parsed, Reader};
use crate::model::{
    media::{EnvelopePoint, FadeShape, Region, Source, WarpPoint},
    parameters::Curve,
};

pub(super) fn source(r: &mut Reader, id: String) -> Parsed<Source> {
    let path = r.text()?;
    crate::media::validate_path(&path)?;
    let bounds = MediaBounds::read(r)?;
    Ok(Source {
        id,
        path,
        duration_seconds: bounds.duration_seconds,
        sample_rate: bounds.sample_rate,
        frames: bounds.frames,
        line: r.at,
    })
}

#[derive(Default, serde::Serialize)]
pub(crate) struct MediaBounds {
    pub duration_seconds: Option<f64>,
    pub sample_rate: Option<u32>,
    pub frames: Option<u64>,
}

impl MediaBounds {
    // The pool stores the bounds as text to preserve existing version IDs.
    // Apply the same grammar and limits to retained and live declarations.
    pub(crate) fn retained(attributes: &str) -> Parsed<Self> {
        let mut r = Reader {
            remaining: "",
            at: 0,
            rest: attributes,
        };
        let result = Self::read(&mut r)?;
        if !r.rest.is_empty() {
            return Err("Unexpected trailing media attributes.".into());
        }
        Ok(result)
    }

    fn read(r: &mut Reader) -> Parsed<Self> {
        if !r.more() {
            Ok(Self::default())
        } else if r.rest.split_whitespace().next() == Some("frames") {
            r.word("frames")?;
            let frames = r.number("Source frame count", 1u64, (1u64 << 52) - 1)?;
            let rate = r.number("Source sample rate", 1u32, 768000)?;
            Ok(Self {
                frames: Some(frames),
                sample_rate: Some(rate),
                duration_seconds: Some(frames as f64 / f64::from(rate)),
            })
        } else {
            Ok(Self {
                duration_seconds: Some(r.number(
                    "Source duration in seconds",
                    f64::EPSILON,
                    f64::MAX,
                )?),
                ..Self::default()
            })
        }
    }
}

fn point(word: &str) -> Parsed<EnvelopePoint> {
    let mut fields = word.split(':');
    let error = "Expected id:seconds:gain_db:linear or id:seconds:gain_db:hold.";
    let id = fields.next().ok_or(error)?.to_owned();
    let seconds = fields.next().ok_or(error)?.parse().map_err(|_| error)?;
    let gain_db = fields.next().ok_or(error)?.parse().map_err(|_| error)?;
    let curve = match fields.next() {
        Some("linear") => Curve::Linear,
        Some("hold") => Curve::Hold,
        _ => return Err(error.into()),
    };
    if fields.next().is_some() {
        return Err(error.into());
    }
    Ok(EnvelopePoint {
        id,
        seconds,
        gain_db,
        curve,
    })
}

pub(super) fn option<'a>(
    r: &mut Reader<'a>,
    key: &'a str,
    region: &mut Region,
    seen: &mut HashSet<&'a str>,
    count: &mut usize,
) -> Parsed<()> {
    if !seen.insert(key) {
        return Err(format!("Duplicate media option '{key}'."));
    }
    let edits = &mut region.edits;
    match key {
        "ara" => edits.ara = Some(r.word("ARA binding")?.parse()?),
        "gain_db" => edits.gain_db = r.number("Clip gain in dB", -90., 12.)?,
        "fade_in_seconds" => edits.fade_in_seconds = r.number("Fade in seconds", 0., f64::MAX)?,
        "fade_out_seconds" => {
            edits.fade_out_seconds = r.number("Fade out seconds", 0., f64::MAX)?
        }
        "fade_in_shape" | "fade_out_shape" => {
            let shape = match r.word("fade shape")? {
                "linear" => FadeShape::Linear,
                "equal_power" => FadeShape::EqualPower,
                "s_curve" => FadeShape::SCurve,
                _ => return Err("Use linear, equal_power or s_curve.".into()),
            };
            if key == "fade_in_shape" {
                edits.fade_in_shape = shape
            } else {
                edits.fade_out_shape = shape
            }
        }
        "muted" => {
            edits.muted = r
                .word("muted")?
                .parse()
                .map_err(|_| "Use true or false for muted.")?
        }
        "reverse" => {
            edits.reverse = r
                .word("reverse")?
                .parse()
                .map_err(|_| "Use true or false for reverse.")?
        }
        "pitch_semitones" => {
            edits.pitch_semitones = r.number("Clip pitch in semitones", -48., 48.)?
        }
        "stretch_ratio" => edits.stretch_ratio = r.number("Stretch ratio", 1. / 16., 16.)?,
        "envelope" | "warp" => {
            for value in r.word("clip points")?.split(',') {
                *count += 1;
                if *count > crate::model::curves::MAX_POINTS {
                    return Err("Project exceeds the limit of 20,000 automation points.".into());
                }
                if key == "warp" {
                    let mut parts = value.splitn(3, ':');
                    let error = "Expected id:seconds:source_seconds for a warp point.";
                    edits.warp.push(WarpPoint {
                        id: parts.next().ok_or(error)?.into(),
                        seconds: parts.next().ok_or(error)?.parse().map_err(|_| error)?,
                        source_seconds: parts.next().ok_or(error)?.parse().map_err(|_| error)?,
                    });
                } else {
                    edits.envelope.push(point(value)?);
                }
            }
        }
        _ if key.starts_with("x_") && crate::model::identifier(key) => {
            let value = r.word("extension value")?;
            edits.extensions.insert(key.into(), value.into());
        }
        _ => return Err(format!("Unknown or duplicate media option '{key}'.")),
    }
    Ok(())
}

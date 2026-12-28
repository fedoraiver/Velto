use super::{Project, Value, json};
use crate::api::TimeQuery;
use crate::model::{
    BeatRange, Clip,
    media::{Region, Source},
};

pub(super) struct Placement<'a> {
    pub(super) clip: &'a Clip,
    pub(super) region: &'a Region,
    source: &'a Source,
}

impl<'a> Placement<'a> {
    pub(super) fn find(project: &'a Project, uid: &str) -> Result<Self, String> {
        let clip = project
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .find(|c| c.uid == uid)
            .ok_or("Unknown clip UID.")?;
        let region = clip.media.as_ref().ok_or("Expected a media clip UID.")?;
        let source = project
            .media
            .iter()
            .find(|s| s.id == region.source)
            .ok_or("Unknown media ID.")?;
        Ok(Self {
            clip,
            region,
            source,
        })
    }

    fn beat(&self, project: &Project, q: &TimeQuery) -> Result<f64, String> {
        let r = self.region;
        let local = match (q.local_seconds, q.source_seconds, q.source_frame) {
            (Some(time), None, None) => time,
            (None, time, frame) => {
                let absolute = match (time, frame) {
                    (Some(t), None) => t,
                    (None, Some(f)) => r.seconds_at_frame(self.source, f)?,
                    _ => return Err("Supply only one source position.".into()),
                };
                let end = r.offset_seconds + r.duration_seconds;
                if !(r.offset_seconds..=end).contains(&absolute) {
                    return Err("Source seconds outside the media placement.".into());
                }
                r.local_at(absolute)
            }
            _ => return Err("Supply only one media position.".into()),
        };
        if BeatRange::same_beat(local, 0.) {
            return Ok(self.clip.start);
        }
        if BeatRange::same_beat(local, r.output_seconds()) {
            return Ok(self.clip.start + self.clip.length);
        }
        if !(0. ..r.output_seconds()).contains(&local) {
            return Err("Local seconds outside the media placement.".into());
        }
        Ok(project.beat_at_seconds(project.seconds_at(self.clip.start) + local))
    }

    pub(super) fn local(&self, project: &Project, beat: f64) -> Result<f64, String> {
        let start = self.clip.start;
        let end = start + self.clip.length;
        Ok(if BeatRange::same_beat(start, beat) {
            0.
        } else if BeatRange::same_beat(end, beat) {
            self.region.output_seconds()
        } else if (start..end).contains(&beat) {
            project.seconds_at(beat) - project.seconds_at(start)
        } else {
            return Err("Project position outside the media placement.".into());
        })
    }

    fn describe(&self, project: &Project, beat: f64, result: &mut Value) -> Result<(), String> {
        let local = self.local(project, beat)?;
        let absolute = self.region.source_at(local);
        result["clip"] = json!(self.clip.uid);
        result["local_seconds"] = json!(local);
        result["source_seconds"] = json!(absolute);
        result["source_sample_rate"] = json!(self.source.sample_rate);
        result["source_frame"] = json!(
            self.source
                .sample_rate
                .map(|hz| (absolute * f64::from(hz)).round() as u64)
        );
        Ok(())
    }
}

fn project_beat(
    p: &Project,
    q: &TimeQuery,
    hz: f64,
    placement: Option<&Placement<'_>>,
) -> Result<f64, String> {
    let end = p.beats();
    Ok(match (q.beat, q.seconds, q.frame, q.bar, q.beat_in_bar) {
        (Some(beat), None, None, None, None) => beat,
        (None, Some(seconds), None, None, None) => {
            if !(0. ..=p.seconds_at(end)).contains(&seconds) {
                return Err("Seconds are outside the project.".into());
            }
            p.beat_at_seconds(seconds).min(end)
        }
        (None, None, Some(frame), None, None) => {
            if frame > p.frame_at(end, hz) {
                return Err("Frame is outside the project.".into());
            }
            if let Some(media) = placement
                && let Some(edge) = [media.clip.start, media.clip.start + media.clip.length]
                    .into_iter()
                    .find(|&b| p.frame_at(b, hz) == frame)
            {
                edge
            } else {
                p.beat_at_frame(frame, hz)
            }
        }
        (None, None, None, Some(bar), offset) => p.position_beat(bar, offset.unwrap_or(1.))?,
        _ => {
            return Err(
                "Supply exactly one of beat, seconds, frame or bar. Only bar accepts beat_in_bar."
                    .into(),
            );
        }
    })
}

pub(super) fn convert(p: &Project, revision: u64, q: TimeQuery) -> Result<Value, String> {
    let rate = q.sample_rate.unwrap_or(48_000);
    if !(1..=768_000).contains(&rate) {
        return Err("Sample rate must be between 1 and 768000 Hz.".into());
    }
    let hz = f64::from(rate);
    let end = p.beats();
    if p.frame_at(end, hz) == 0 {
        return Err("Choose a sample rate that gives the project at least one frame.".into());
    }
    let placement = q
        .clip
        .as_deref()
        .map(|uid| Placement::find(p, uid))
        .transpose()?;
    let beat =
        if q.local_seconds.is_some() || q.source_seconds.is_some() || q.source_frame.is_some() {
            if q.beat.is_some()
                || q.seconds.is_some()
                || q.frame.is_some()
                || q.bar.is_some()
                || q.beat_in_bar.is_some()
            {
                return Err("Specify one project or media position.".into());
            }
            placement
                .as_ref()
                .ok_or("A media position requires a clip UID.")?
                .beat(p, &q)?
        } else {
            project_beat(p, &q, hz, placement.as_ref())?
        };
    if !(0. ..=end).contains(&beat) {
        return Err("Beat is outside the project.".into());
    }
    let (bar, beat_in_bar) = p.bar_position(beat);
    let grouping = p.grouping_at(beat);
    let mut result = json!({"revision":revision,"beat":beat,"bar":bar,"beat_in_bar":beat_in_bar,
        "groups":grouping.groups,"accents":grouping.accent_lengths(),
        "quarter":p.quarter_at(beat),"seconds":p.seconds_at(beat),"frame":p.frame_at(beat,hz),
        "sample_rate":rate,"tempo":p.tempo_at(beat),"meter":p.meter_at(beat)});
    if let Some(media) = placement {
        media.describe(p, beat, &mut result)?;
    }
    Ok(result)
}

#[cfg(test)]
#[path = "time_map/tests.rs"]
mod tests;

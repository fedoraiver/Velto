use super::{Project, Value, json};
use crate::api::TimeQuery;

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
    let beat =
        match (q.beat, q.seconds, q.frame, q.bar, q.beat_in_bar) {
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
                p.beat_at_frame(frame, hz)
            }
            (None, None, None, Some(bar), offset) => p.position_beat(bar, offset.unwrap_or(1.))?,
            _ => return Err(
                "Supply exactly one of beat, seconds, frame or bar. Only bar accepts beat_in_bar."
                    .into(),
            ),
        };
    if !(0. ..=end).contains(&beat) {
        return Err("Beat is outside the project.".into());
    }
    let (bar, beat_in_bar) = p.bar_position(beat);
    Ok(
        json!({"revision":revision,"beat":beat,"bar":bar,"beat_in_bar":beat_in_bar,
        "quarter":p.quarter_at(beat),"seconds":p.seconds_at(beat),"frame":p.frame_at(beat,hz),
        "sample_rate":rate,"tempo":p.tempo_at(beat),"meter":p.meter_at(beat)}),
    )
}

#[cfg(test)]
#[path = "time_map/tests.rs"]
mod tests;

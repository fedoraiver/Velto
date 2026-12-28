//! End offsets of the beats immediately before the requested start. There
//! is no project map before zero, so extend the first meter and tempo there.
use super::{Outcome, Project, invalid};
use crate::model::MAX_COUNT_IN_BEATS;

#[derive(Default)]
pub(super) struct CountIn {
    ends: Vec<u64>,
}

impl CountIn {
    pub(super) fn new(project: &Project, beat: f64, beats: u8, rate: f64) -> Outcome<Self> {
        if beats > MAX_COUNT_IN_BEATS {
            return Err(invalid("Use a count-in of 0 to 32 beats."));
        }
        let tick = |b: f64| {
            let seconds = if b < 0. {
                b * project.seconds_per_beat()
            } else {
                project.seconds_at(b)
            };
            (seconds * rate).round() as i64
        };
        let first = tick(beat - f64::from(beats));
        Ok(Self {
            ends: (0..beats)
                .rev()
                .map(|left| (tick(beat - f64::from(left)) - first) as u64)
                .collect(),
        })
    }

    pub(super) fn duration(&self) -> u64 {
        self.ends.last().copied().unwrap_or_default()
    }

    pub(super) fn remaining(&self, elapsed: u64) -> u8 {
        (self.ends.len() - self.ends.partition_point(|end| *end <= elapsed)) as u8
    }
}

//! Live transport stamps come from the most recent engine report. Independent
//! input keeps its original clock resolution until the transaction is built.
use crate::model::{BeatRange, Project, Status};

#[derive(Clone, Copy)]
pub(super) enum Stamp {
    Elapsed(u64),
    Transport(Position),
}

#[derive(Clone, Copy)]
pub(super) struct Position {
    pub beat: f64,
    pub pass: u64,
    pub region: Option<BeatRange>,
}

impl Position {
    pub fn transport(state: &Status, length: f64, pass: u64) -> Self {
        let region = state.looping.then_some(BeatRange {
            start: state.loop_start,
            end: if state.loop_end == 0. {
                length
            } else {
                state.loop_end
            },
        });
        let beat = if let Some(r) = region.filter(|_| state.playing) {
            state.beat.clamp(r.start, r.end)
        } else {
            state.beat
        };
        Self { beat, pass, region }
    }

    pub fn distance(self, end: Self) -> f64 {
        let width = self.region.map_or(0., |r| r.end - r.start);
        (end.beat - self.beat + end.pass.saturating_sub(self.pass) as f64 * width).max(0.)
    }

    pub fn lane_end(self, end: Self) -> f64 {
        if self.pass < end.pass
            && let Some(r) = self.region
        {
            r.end
        } else {
            end.beat
        }
    }

    // Split before clipping to the destination. Skip whole passes outside
    // the placement and reject unbounded expansion before allocating edits.
    pub fn split(
        self,
        end: Self,
        clip: BeatRange,
        budget: usize,
    ) -> Result<Vec<BeatRange>, &'static str> {
        let mut ranges = Vec::new();
        let mut push = |start: f64, end: f64, count: u64| {
            let span = BeatRange {
                start: start.max(clip.start) - clip.start,
                end: end.min(clip.end) - clip.start,
            };
            if span.within(clip.end - clip.start) {
                if count > (budget - ranges.len()) as u64 {
                    return Err("Looped notes exceed the 8192 edit limit.");
                }
                ranges.extend(std::iter::repeat_n(span, count as usize));
            }
            Ok(())
        };
        if let Some(r) = self.region
            && self.pass < end.pass
        {
            push(self.beat, r.end, 1)?;
            push(r.start, r.end, end.pass - self.pass - 1)?;
            push(r.start, end.beat, 1)?;
        } else {
            push(self.beat, end.beat, 1)?;
        }
        Ok(ranges)
    }
}

pub(super) struct Follow {
    pub cursor: Position,
    pub playing: bool,
    pub ready: bool,
    pub remaining: f64,
}

impl Follow {
    pub fn advance(&mut self, position: Position) {
        if !self.ready && self.playing {
            self.remaining = (self.remaining - self.cursor.distance(position)).max(0.);
            self.cursor = position;
        }
    }
}

pub(super) struct Map<'a> {
    pub project: &'a Project,
    pub beat: f64,
    pub region: Option<BeatRange>,
}

impl Map<'_> {
    pub fn resolve(&self, stamp: Stamp) -> Position {
        let mut us = match stamp {
            Stamp::Transport(position) => return position,
            Stamp::Elapsed(elapsed) => elapsed,
        };
        let mut start = self.beat;
        let mut pass = 0;
        if let Some(r) = self.region {
            let tick = |beat| self.project.frame_at(beat, 1_000_000.);
            let first = tick(r.end) - tick(start);
            if us >= first {
                let width = tick(r.end) - tick(r.start);
                us -= first;
                pass = 1 + us / width;
                us %= width;
                start = r.start;
            }
        }
        let beat = if us == 0 {
            start
        } else {
            self.project
                .beat_at_seconds(self.project.seconds_at(start) + us as f64 * 1e-6)
        };
        Position {
            beat,
            pass,
            region: self.region,
        }
    }
}

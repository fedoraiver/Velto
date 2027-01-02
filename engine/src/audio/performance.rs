//! Block-boundary control for a running graph. A pause belongs to one plan.
//! A cut follows the session through plan replacement, using stable track IDs.
use super::{Audio, Playback, Report, live};
use ringbuf::{
    HeapCons, HeapProd, HeapRb,
    traits::{Consumer, Observer, Producer, Split},
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

const CAPACITY: usize = 32;

#[derive(Clone, Copy)]
struct Cut {
    track: Option<live::TrackId>,
    through: u64,
}

pub(super) struct Sender {
    cuts: HeapProd<Cut>,
    issued: u64,
    request: Arc<AtomicU64>,
    paused: bool,
    observed: u64,
}

pub(super) struct Receiver {
    cuts: HeapCons<Cut>,
    received: u64,
}

pub(super) struct Control {
    request: Arc<AtomicU64>,
    applied: u64,
    tracks: Vec<live::TrackId>,
    hosted: bool,
}

pub(super) fn pair() -> (Sender, Receiver) {
    let (cuts, reader) = HeapRb::new(CAPACITY).split();
    (
        Sender {
            cuts,
            issued: 0,
            request: Arc::default(),
            paused: false,
            observed: 0,
        },
        Receiver {
            cuts: reader,
            received: 0,
        },
    )
}

impl Sender {
    pub(super) fn bind(&mut self, project: &super::Project, hosted: bool) -> Control {
        self.request = Arc::default();
        self.paused = false;
        self.observed = 0;
        Control {
            request: self.request.clone(),
            applied: 0,
            hosted,
            tracks: project
                .tracks
                .iter()
                .map(|t| live::TrackId::new(&t.id))
                .collect(),
        }
    }

    pub(super) fn pending(&self, report: &Report) -> bool {
        self.issued != report.cuts || self.request.load(Ordering::Relaxed) != report.transport
    }

    // Keep a command's immediate response authoritative until an acknowledged
    // block reports its actual frame. Do not re-round unrelated idle seeks.
    pub(super) fn acknowledge(&mut self, report: &Report) -> Option<bool> {
        if self.request.load(Ordering::Relaxed) != report.transport {
            return None;
        }
        let changed = self.observed != report.transport;
        self.observed = report.transport;
        Some(changed)
    }
}

impl Audio {
    pub(crate) fn resume_without_chase(&mut self) {
        self.skip_chase = true;
    }

    pub(crate) fn pause_timeline(&mut self) {
        if self.reports.is_some() && !self.performance.paused {
            self.performance.paused = true;
            self.performance.request.fetch_add(1, Ordering::Release);
        }
    }

    pub(crate) fn resume_timeline(&mut self) -> bool {
        if !self.performance.paused {
            return false;
        }
        self.performance.paused = false;
        self.performance.request.fetch_add(1, Ordering::Release);
        true
    }

    pub(crate) fn can_stop_sounds(&self) -> bool {
        self.performance.cuts.vacant_len() > 0
    }

    /// The control thread is the only producer and checks capacity before
    /// clearing held keys. A newly pressed key must follow this cut.
    pub(crate) fn stop_sounds(&mut self, track: Option<&str>) {
        let cut = Cut {
            track: track.map(live::TrackId::new),
            through: self.live.published,
        };
        assert!(self.performance.cuts.try_push(cut).is_ok());
        self.performance.issued = self.performance.issued.wrapping_add(1);
    }
}

impl Receiver {
    pub(super) fn begin(
        &mut self,
        control: &mut Control,
        playback: &mut Playback,
        voices: &mut live::Voices,
        changed: bool,
        rate: f64,
    ) {
        let mut count = voices.pending_count();
        let request = control.request.load(Ordering::Acquire);
        if request != control.applied {
            if request & 1 == 1 && playback.playing {
                playback.playing = false;
                let remaining = playback.graph.pause(playback.input_frame);
                // Include the offset-zero release when a note ends exactly at
                // the preceding block boundary, then let the signal drain.
                let tail = playback.host_tail.max(if control.hosted {
                    (2. * rate) as usize
                } else {
                    0
                });
                playback.drain.remaining = playback
                    .drain
                    .remaining
                    .max(remaining.saturating_add(1 + playback.latency + tail));
            } else if request & 1 == 0
                && control.applied & 1 == 1
                && playback.frame < playback.loop_end
            {
                playback.graph.resume();
                playback.playing = true;
            }
            control.applied = request;
        }
        // Snapshot once. A producer cannot prolong a callback by refilling it.
        let pending = self.cuts.occupied_len();
        for _ in 0..pending {
            let Some(cut) = self.cuts.try_pop() else {
                break;
            };
            self.received = self.received.wrapping_add(1);
            let behind = cut.through.wrapping_sub(voices.received) as i64;
            if behind > 0 {
                count = count.max(behind as usize);
            }
            let track = match cut.track {
                None => None,
                Some(id) => match control.tracks.iter().position(|t| *t == id) {
                    Some(index) => Some(index),
                    None => continue,
                },
            };
            playback
                .graph
                .stop_sounds(track, playback.input_frame, rate);
            let fade = (rate * 0.002).ceil() as usize + 1;
            if track.is_none() {
                playback.drain.remaining = fade;
            } else {
                playback.drain.remaining = playback.drain.remaining.max(fade);
            }
        }
        voices.begin_block_through(&playback.graph, changed, rate, count);
    }

    pub(super) fn acknowledge(&self, control: &Control, report: &mut Report) {
        report.cuts = self.received;
        report.transport = control.applied;
    }
}

#[cfg(test)]
mod tests;

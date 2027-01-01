//! Segment on demand so changing the pause setting also affects earlier input.
use super::{
    Transport,
    stream::{Message, Stamp, Stream},
};
use crate::{
    model::{BeatRange, Clip, Note, Project},
    session::{
        Outcome, invalid,
        midi::controls::{Control, Controls, Kind},
    },
};
use std::{collections::HashMap, time::Instant};

struct Key {
    start: Stamp,
    end: Option<Stamp>,
    midi: u8,
    velocity: u8,
}

pub(super) struct Phrase {
    pub first: Stamp,
    pub before: Option<u64>,
    pub floor: u64,
    pub through: u64,
    end: Stamp,
    tail_seconds: f64,
    keys: Vec<Key>,
    controls: Vec<(Stamp, Control)>,
}

impl Stream {
    pub fn phrase(
        &self,
        prepend: bool,
        pause_seconds: u16,
        now: Instant,
        state: &Transport,
    ) -> Outcome<Phrase> {
        let unavailable = || invalid("No MIDI performance is available.");
        let latest = self.latest.ok_or_else(unavailable)?;
        let (floor, until, through) = if prepend {
            let r = self
                .receipt()
                .filter(|_| self.can_prepend())
                .ok_or_else(unavailable)?;
            (r.floor, r.first.sequence, r.through)
        } else {
            if !self.can_recover() {
                return Err(unavailable());
            }
            (
                self.receipt().map_or(0, |r| r.through),
                u64::MAX,
                latest.sequence,
            )
        };
        let pause = u64::from(pause_seconds) * 1_000_000;
        let mut keys: Vec<Key> = Vec::new();
        let mut held: HashMap<(u8, u8), usize> = HashMap::new();
        let mut pedals = [0_i16; 16];
        let mut controls = Vec::new();
        let mut before = None;
        let mut idle: Option<Stamp> = None;
        let mut last = latest;
        for packet in self.events.iter().filter(|p| {
            p.stamp.run == latest.run && p.stamp.sequence > floor && p.stamp.sequence < until
        }) {
            let stamp = packet.stamp;
            last = stamp;
            let channel = packet.channel;
            let lane = usize::from(channel - 1);
            match packet.message {
                Message::Press(midi, velocity) => {
                    if held.contains_key(&(channel, midi)) {
                        continue;
                    }
                    if idle.is_some_and(|end| stamp.us - end.us >= pause) {
                        before = keys.last().map(|key| key.start.sequence);
                        keys.clear();
                        controls.clear();
                    }
                    if keys.is_empty() {
                        // A pedal already down at the first onset belongs to
                        // the performance. It cannot start one on its own.
                        for (i, &value) in pedals.iter().enumerate().filter(|(_, v)| **v >= 64) {
                            controls.push((
                                stamp,
                                Control {
                                    channel: i as u8 + 1,
                                    kind: Kind::Cc(64),
                                    value,
                                },
                            ));
                        }
                    }
                    idle = None;
                    held.insert((channel, midi), keys.len());
                    keys.push(Key {
                        start: stamp,
                        end: None,
                        midi,
                        velocity,
                    });
                }
                Message::Release(midi) => {
                    if let Some(i) = held.remove(&(channel, midi)) {
                        keys[i].end = Some(stamp);
                    }
                }
                Message::Control(control) => {
                    if control.kind == Kind::Cc(64) {
                        pedals[lane] = control.value;
                        if control.value >= 64 && idle.is_some_and(|end| stamp.us - end.us < pause)
                        {
                            idle = None;
                        }
                    }
                    if !keys.is_empty() {
                        controls.push((stamp, control));
                    }
                }
                Message::Panic => {
                    for midi in 0..=127 {
                        if let Some(i) = held.remove(&(channel, midi)) {
                            keys[i].end = Some(stamp);
                        }
                    }
                    if pedals[lane] >= 64 {
                        pedals[lane] = 0;
                        if !keys.is_empty() {
                            controls.push((
                                stamp,
                                Control {
                                    channel,
                                    kind: Kind::Cc(64),
                                    value: 0,
                                },
                            ));
                        }
                    }
                }
            }
            if !keys.is_empty()
                && idle.is_none()
                && held.is_empty()
                && pedals.iter().all(|&v| v < 64)
            {
                idle = Some(stamp);
            }
        }
        let first = keys.first().ok_or_else(unavailable)?.start;
        let mut end = idle.unwrap_or(last);
        let mut tail_seconds = 0.;
        if idle.is_none() && !prepend {
            let delta = self
                .cut
                .unwrap_or(now)
                .saturating_duration_since(last.arrived);
            let extra = delta.as_micros() as u64;
            end.us = last.us.saturating_add(extra);
            if let Some(beat) = last.beat {
                if self.cut.is_none() && state.playing {
                    end.beat = Some(beat.max(state.beat));
                } else {
                    // Stop and seek can already have replaced the playhead.
                    // Close held input at the old run's boundary.
                    tail_seconds = delta.as_secs_f64();
                }
            }
        }
        // Ignore trailing controller motion once all keys and pedals are up.
        controls.retain(|(stamp, _)| stamp.sequence <= end.sequence);
        if idle.is_none() {
            for (i, value) in pedals.into_iter().enumerate() {
                if value >= 64 {
                    controls.push((
                        end,
                        Control {
                            channel: i as u8 + 1,
                            kind: Kind::Cc(64),
                            value: 0,
                        },
                    ));
                }
            }
        }
        Ok(Phrase {
            first,
            before,
            floor,
            through,
            end,
            tail_seconds,
            keys,
            controls,
        })
    }
}

impl Phrase {
    pub fn place(
        &self,
        project: &Project,
        track: &str,
        playhead: f64,
        previous: Option<(&Clip, Stamp)>,
    ) -> Outcome<(f64, f64, Vec<Note>, Controls)> {
        let elapsed = |stamp: Stamp| (stamp.us - self.first.us) as f64 * 1e-6;
        let (seconds, offset) = match previous {
            Some((clip, anchor)) => (
                project.seconds_at(clip.start) - elapsed(anchor),
                anchor.beat.map_or(0., |beat| clip.start - beat),
            ),
            None => (project.seconds_at(playhead), 0.),
        };
        if self.first.beat.is_none() && seconds < -1e-10 {
            return Err(invalid(
                "Move the recovered clip to the right to make room before it.",
            ));
        }
        let at = |stamp: Stamp| match stamp.beat {
            Some(beat) => beat + offset,
            None => project.beat_at_seconds(seconds.max(0.) + elapsed(stamp)),
        };
        let start = at(self.first);
        if start < 0. {
            return Err(invalid(
                "Move the recovered clip to the right to make room before it.",
            ));
        }
        let mut end = at(self.end);
        if self.tail_seconds > 0. {
            end = project.beat_at_seconds(project.seconds_at(end) + self.tail_seconds);
        }
        let held_end = end;
        let mut notes = Vec::with_capacity(self.keys.len());
        for key in &self.keys {
            let onset = at(key.start);
            let release = key.end.unwrap_or(self.end);
            let mut stop = key.end.map_or(held_end, at);
            // Several packets can share one transport report. Use the
            // original duration, with one microsecond for a simultaneous tap.
            if BeatRange::same_beat(onset, stop) {
                let duration = (release.us - key.start.us).max(1) as f64 * 1e-6;
                stop = project.beat_at_seconds(project.seconds_at(onset) + duration);
            }
            end = end.max(stop);
            notes.push(Note {
                start: onset,
                length: stop - onset,
                midi: key.midi,
                velocity: key.velocity,
                ..Default::default()
            });
        }
        let mut controls = Controls::default();
        for (i, &(stamp, control)) in self.controls.iter().enumerate() {
            let beat = if stamp.sequence == self.end.sequence && stamp.us == self.end.us {
                held_end
            } else {
                at(stamp)
            };
            controls.push(track, control, beat, end, i as u32 + 1);
        }
        Ok((start, end, notes, controls))
    }
}

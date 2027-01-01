//! A gesture belongs to the strip's original track until release. Touch and bank
//! changes are session state. Only a completed move or a switch press is an edit.
use super::protocol::{Adapter, Control, Feedback, MAX_POSITION, STRIPS, Switch};
use crate::{
    api::Command,
    model::{Project, Track, midi_ports::MidiConsole},
};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const ECHO_WINDOW: Duration = Duration::from_millis(100);
const ECHO_LIMIT: usize = 4 * STRIPS * 3;

// Match the vertical fader in ui/src/music_controls/paint.rs.
fn position(db: f32) -> u16 {
    let fraction = ((f64::from(db) + 90.) / 102.).clamp(0., 1.);
    (fraction.sqrt() * f64::from(MAX_POSITION)).round() as u16
}

fn millidb(raw: u16) -> i32 {
    let fraction = f64::from(raw) / f64::from(MAX_POSITION);
    (fraction * fraction * 102_000.).round() as i32 - 90_000
}

struct Gesture {
    track: String,
    start: f32,
    value: Option<i32>,
}

impl Gesture {
    fn matches(&self, track: &Track) -> bool {
        self.track == track.id && self.start == track.gain_db
    }
}

#[derive(Default)]
struct Strip {
    touched: bool,
    gesture: Option<Gesture>,
    mute_down: bool,
    solo_down: bool,
    sent: [Option<Feedback>; 3],
}

#[derive(Default)]
pub(super) struct Surface {
    bank: usize,
    bank_down: [bool; 2],
    strips: [Strip; STRIPS],
    echoes: VecDeque<(Instant, [u8; 3])>,
}

impl Surface {
    pub(super) fn snapshot(&self, status: &mut MidiConsole) {
        status.bank = self.bank;
        for (i, strip) in self.strips.iter().enumerate() {
            if strip.touched {
                status.touched.push(i as u8 + 1);
            }
            if let Some(gesture) = &strip.gesture
                && let Some(db) = gesture.value
            {
                status.preview.insert(gesture.track.clone(), db);
            }
        }
    }

    fn bank_limit(project: &Project) -> usize {
        project.tracks.len().saturating_sub(1) / STRIPS * STRIPS
    }

    fn change_bank(&mut self, bank: usize) {
        if bank != self.bank {
            self.bank = bank;
            for strip in &mut self.strips {
                strip.sent = [None; 3];
            }
        }
    }

    // A reorder, undo or another client changing the same gain cancels the
    // preview. A later release must never write through a stale strip index.
    pub(super) fn reconcile(&mut self, project: &Project) {
        self.change_bank(self.bank.min(Self::bank_limit(project)));
        for (i, strip) in self.strips.iter_mut().enumerate() {
            if let Some(gesture) = &strip.gesture
                && !project
                    .tracks
                    .get(self.bank + i)
                    .is_some_and(|track| gesture.matches(track))
            {
                strip.gesture = None;
                strip.sent[0] = None;
            }
        }
    }

    pub(super) fn receive(
        &mut self,
        adapter: &dyn Adapter,
        arrived: Instant,
        bytes: &[u8],
        project: &Project,
        revision: u64,
    ) -> Option<Command> {
        let control = adapter.decode(bytes)?;
        // Unheld motors are ignored below. During touch the motor is paused,
        // and the user can legitimately return to its last transmitted value.
        // Filter only lamp-on echoes. Lamp-off always releases the latch.
        if matches!(control, Control::Switch(_, _, true))
            && self.echoes.iter().rev().any(|(at, packet)| {
                bytes == packet
                    && arrived
                        .checked_duration_since(*at)
                        .is_some_and(|age| age <= ECHO_WINDOW)
            })
        {
            return None;
        }
        let mut gain = None;
        let mut mute = None;
        let mut solo = None;
        let track = match control {
            Control::Bank { next, down } => {
                let held = &mut self.bank_down[usize::from(next)];
                if !std::mem::replace(held, down) && down && self.strips.iter().all(|s| !s.touched)
                {
                    self.change_bank(if next {
                        (self.bank + STRIPS).min(Self::bank_limit(project))
                    } else {
                        self.bank.saturating_sub(STRIPS)
                    });
                }
                return None;
            }
            Control::Touch(i, down) => {
                let strip = self.strips.get_mut(i)?;
                if std::mem::replace(&mut strip.touched, down) == down {
                    return None;
                }
                if down {
                    let track = project.tracks.get(self.bank + i)?;
                    strip.gesture = Some(Gesture {
                        track: track.id.clone(),
                        start: track.gain_db,
                        value: None,
                    });
                    return None;
                }
                strip.sent[0] = None;
                let gesture = strip.gesture.take()?;
                let track = project.tracks.get(self.bank + i)?;
                if !gesture.matches(track) {
                    return None;
                }
                gain = Some(gesture.value? as f32 / 1000.);
                track
            }
            Control::Fader(i, raw) => {
                // An unheld motor can report its own travel, including values
                // between the start and target. None of those packets is a drag.
                let gesture = self.strips.get_mut(i)?.gesture.as_mut()?;
                if raw <= MAX_POSITION {
                    gesture.value = (raw != position(gesture.start)).then(|| millidb(raw));
                }
                return None;
            }
            Control::Switch(i, switch, down) => {
                let strip = self.strips.get_mut(i)?;
                let held = match switch {
                    Switch::Mute => &mut strip.mute_down,
                    Switch::Solo => &mut strip.solo_down,
                };
                if std::mem::replace(held, down) || !down {
                    return None;
                }
                let track = project.tracks.get(self.bank + i)?;
                match switch {
                    Switch::Mute => mute = Some(!track.mute),
                    Switch::Solo => solo = Some(!track.solo),
                }
                track
            }
        };
        Some(Command::SetTrack {
            revision,
            track: track.id.clone(),
            gain,
            mute,
            solo,
            pan: None,
        })
    }

    pub(super) fn feedback(
        &mut self,
        adapter: &dyn Adapter,
        project: &Project,
        mut send: impl FnMut(&[u8; 3]) -> Result<(), String>,
    ) -> Result<(), String> {
        self.reconcile(project);
        for (i, strip) in self.strips.iter_mut().enumerate() {
            let track = project.tracks.get(self.bank + i);
            let values = [
                Feedback::Motor(i, track.map_or(0, |t| position(t.gain_db))),
                Feedback::Lamp(i, Switch::Mute, track.is_some_and(|t| t.mute)),
                Feedback::Lamp(i, Switch::Solo, track.is_some_and(|t| t.solo)),
            ];
            for (slot, value) in values.into_iter().enumerate() {
                if strip.sent[slot] == Some(value) || (slot == 0 && strip.touched) {
                    continue;
                }
                let packet = adapter.encode(value);
                let at = Instant::now();
                send(&packet)?;
                strip.sent[slot] = Some(value);
                if matches!(value, Feedback::Lamp(_, _, true)) {
                    if self.echoes.len() == ECHO_LIMIT {
                        self.echoes.pop_front();
                    }
                    self.echoes.push_back((at, packet));
                }
            }
        }
        Ok(())
    }
}

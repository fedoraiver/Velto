//! The control loop owns schedules after the worker exits. Only prepared
//! presses and releases cross the existing bounded live input queue.
use super::*;
use crate::{
    audio::live::POLYPHONY,
    model::live::{MidiAction, MidiInput},
};
use std::time::Duration;

#[cfg(test)]
mod tests;

pub(super) const LIMIT: usize = POLYPHONY;
pub(super) const MAX_MS: u64 = 60_000;
const SOURCE: &str = "\0timed";

pub(super) fn descriptors() -> [Value; 2] {
    [
        registry::descriptor(
            "midi.play_note",
            "timed_midi",
            "midi.write",
            "Schedule an internal track note with automatic release. Supply delay_ms or at_us on the get_context MIDI clock. Returns notes with schedule IDs.",
            json!({"target":{"type":"string","default":"selected_track"},
            "note":{"type":"integer","minimum":0,"maximum":127},
            "velocity":{"type":"integer","minimum":1,"maximum":127,"default":100},
            "channel":{"type":"integer","minimum":1,"maximum":16,"default":1},
            "duration_ms":{"type":"integer","minimum":1,"maximum":MAX_MS,"default":250},
            "delay_ms":{"type":"integer","minimum":0,"maximum":MAX_MS},
            "at_us":{"type":"integer","minimum":0}}),
            &["note"],
        ),
        registry::descriptor(
            "midi.cancel",
            "timed_midi",
            "midi.write",
            "Cancel a scheduled or active timed note by its schedule ID.",
            json!({"schedule":{"type":"integer","minimum":1}}),
            &["schedule"],
        ),
    ]
}

#[derive(Default)]
pub(super) struct Queue {
    pub(super) stop_epoch: u64,
    notes: Vec<Scheduled>,
}

impl Queue {
    fn timeout(&self, elapsed: Duration, interval: Duration) -> Duration {
        self.notes.first().map_or(interval, |n| {
            interval.min(Duration::from_micros(n.deadline()).saturating_sub(elapsed))
        })
    }

    fn order(&mut self) {
        // A late poll can span several deadlines. Lift before attacking at
        // the same instant, then keep admission order across script batches.
        self.notes
            .sort_unstable_by_key(|n| (n.deadline(), !n.active, n.id));
    }
}

struct Scheduled {
    id: u64,
    script: Option<Script>,
    mcp: bool,
    start: u64,
    end: u64,
    active: bool,
    track: String,
    note: u8,
    velocity: u8,
    channel: u8,
}

struct Script {
    id: String,
    catalog: u64,
    draft_epoch: u64,
}

impl Script {
    fn approved(&self, catalog: u64, authority: Option<u64>) -> bool {
        self.catalog == catalog && Some(self.draft_epoch) == authority
    }
}

#[test]
fn draft_authority_for_scheduled_scripts_expires_with_grant_or_catalog() {
    let mut script = Script {
        id: "schedule".into(),
        catalog: 3,
        draft_epoch: 9,
    };
    assert!(script.approved(3, Some(9)));
    assert!(!script.approved(3, None));
    assert!(!script.approved(3, Some(10)));
    assert!(!script.approved(4, Some(9)));
    script.draft_epoch = 0;
    assert!(script.approved(3, Some(0)));
    assert!(!script.approved(4, Some(0)));
}

impl Scheduled {
    fn deadline(&self) -> u64 {
        if self.active { self.end } else { self.start }
    }

    fn message(&self) -> MidiInput {
        // Network sources cannot contain control characters.
        MidiInput {
            action: MidiAction::NoteOn,
            time_us: None,
            source: SOURCE.into(),
            window: None,
            trigger_id: Some(self.id.to_string()),
            target: Some(self.track.clone()),
            targets: None,
            note: Some(self.note),
            velocity: Some(self.velocity),
            channel: Some(self.channel),
            notes: None,
            controller: None,
            value: None,
            release_value: None,
            program: None,
        }
    }
    fn cancel(&self, input: &mut crate::audio::live::Input) {
        if self.active {
            // A normal lift preserves a queued tap. Cancellation must also
            // withdraw an attack the consumer has not seen yet.
            let trigger = self.id.to_string();
            input.release(|h| {
                h.connection == 0
                    && h.input.source == SOURCE
                    && h.input.trigger_id.as_deref() == Some(trigger.as_str())
            });
        } else {
            input.unreserve();
        }
    }
}

impl Session {
    pub(in crate::session) fn has_timed_midi(&self) -> bool {
        !self.automation.timed.notes.is_empty()
    }

    pub(in crate::session) fn midi_time_us(&self) -> u64 {
        self.automation.started.elapsed().as_micros() as u64
    }

    pub(crate) fn control_timeout(&self) -> Duration {
        let interval = self.midi_port_poll_interval();
        self.automation
            .timed
            .timeout(self.automation.started.elapsed(), interval)
    }

    pub(in crate::session) fn stop_timed(&mut self) {
        self.automation.timed.stop_epoch += 1;
        for n in self.automation.timed.notes.drain(..) {
            if let Some(audio) = &mut self.audio {
                n.cancel(&mut audio.live);
            }
        }
    }

    // The live queue cuts the active voices. Retire their scheduled releases
    // without cancelling later attacks or consuming their reservations.
    pub(in crate::session) fn forget_active_timed(&mut self, track: Option<&str>) {
        self.automation
            .timed
            .notes
            .retain(|n| !n.active || track.is_some_and(|id| n.track != id));
    }

    pub(in crate::session) fn poll_timed(&mut self, now: u64) {
        if self.automation.timed.notes.is_empty() {
            return;
        }
        let authority = self.draft_authority();
        let Some(audio) = &mut self.audio else { return };
        let catalog = self.automation.catalog;
        let mut started = false;
        self.automation.timed.notes.retain_mut(|n| {
            let track = self
                .doc
                .project
                .as_ref()
                .and_then(|p| p.tracks.iter().find(|t| t.id == n.track));
            if track.is_none()
                || n.script
                    .as_ref()
                    .is_some_and(|s| !s.approved(catalog, authority))
            {
                n.cancel(&mut audio.live);
                return false;
            }
            if now >= n.end {
                if n.active {
                    audio.live.lift(0, &n.message());
                } else {
                    audio.live.unreserve();
                }
                return false;
            }
            if !n.active && now >= n.start {
                audio.live.unreserve();
                // Admission reserved both queue entries and a voice on this input.
                if audio
                    .live
                    .press(0, &n.message(), &[(n.track.clone(), track.unwrap().sound)])
                    .is_err()
                {
                    return false;
                }
                n.active = true;
                started = true;
            }
            true
        });
        if started {
            // A start changes the next deadline to the note's original end.
            self.automation.timed.order();
        }
    }

    pub(super) fn timed_actions(
        &mut self,
        cause: &events::Cause,
        script: Option<&str>,
        calls: &[Value],
    ) -> Outcome<Value> {
        self.timed_actions_with_clock(cause, script, calls, Self::midi_time_us)
    }

    fn timed_actions_with_clock(
        &mut self,
        cause: &events::Cause,
        script: Option<&str>,
        calls: &[Value],
        mut clock: impl FnMut(&Self) -> u64,
    ) -> Outcome<Value> {
        let mcp = cause.source == "mcp";
        let mut pending = Vec::with_capacity(calls.len());
        let mut cancel = Vec::new();
        let now = clock(self);
        for call in calls {
            let id = call["id"].as_str().ok_or_else(denied)?;
            let args = &call["arguments"];
            registry::check_args(&self.automation.registry[id].info["inputSchema"], args)?;
            if id == "midi.cancel" {
                cancel.push(
                    args["schedule"]
                        .as_u64()
                        .ok_or_else(|| invalid("Invalid schedule ID."))?,
                );
                continue;
            }
            let track = match args["target"].as_str().unwrap_or("selected_track") {
                "selected_track" => self
                    .state
                    .track
                    .as_deref()
                    .ok_or_else(|| invalid("No selected track."))?,
                track => track,
            };
            if !self.project()?.tracks.iter().any(|t| t.id == track) {
                return Err(invalid("Unknown internal track."));
            }
            let start = if let Some(at) = args["at_us"].as_u64() {
                if args.get("delay_ms").is_some() || !(now..=now + MAX_MS * 1000).contains(&at) {
                    return Err(invalid(
                        "Use either delay_ms or an engine at_us within the next 60 seconds.",
                    ));
                }
                at
            } else {
                now + args["delay_ms"].as_u64().unwrap_or(0) * 1000
            };
            let end = start + args["duration_ms"].as_u64().unwrap_or(250) * 1000;
            pending.push(Scheduled {
                id: 0,
                script: script.map(|id| Script {
                    id: id.to_owned(),
                    catalog: self.automation.catalog,
                    draft_epoch: cause.draft_epoch,
                }),
                mcp,
                start,
                end,
                active: false,
                track: track.to_owned(),
                note: args["note"].as_u64().unwrap() as u8,
                velocity: args["velocity"].as_u64().unwrap_or(100) as u8,
                channel: args["channel"].as_u64().unwrap_or(1) as u8,
            });
        }
        if !cancel.is_empty() {
            if !pending.is_empty() {
                return Err(invalid("Send cancellations separately from new notes."));
            }
            let mut cancelled = 0;
            self.automation.timed.notes.retain(|n| {
                if cancel.contains(&n.id)
                    && (!mcp || n.mcp)
                    && script.is_none_or(|id| n.script.as_ref().is_some_and(|s| s.id == id))
                {
                    if let Some(audio) = &mut self.audio {
                        n.cancel(&mut audio.live);
                    }
                    cancelled += 1;
                    false
                } else {
                    true
                }
            });
            return Ok(json!({"cancelled":cancelled}));
        }
        if self.automation.timed.notes.len() + pending.len() > LIMIT {
            return Err(("busy", "Timed MIDI queue full.".into()));
        }
        self.ensure_input()?;
        let accepted = clock(self);
        // Opening the first device may take time. Relative requests share
        // one admission timestamp, absolute requests never silently slide.
        for (n, c) in pending.iter_mut().zip(calls) {
            if c["arguments"].get("at_us").is_none() {
                n.start += accepted - now;
                n.end += accepted - now;
            } else if n.start < accepted {
                return Err((
                    "unavailable",
                    "The MIDI deadline has already passed.".into(),
                ));
            }
        }
        self.audio
            .as_mut()
            .unwrap()
            .live
            .reserve(pending.len())
            .map_err(|msg| ("busy", msg.to_owned()))?;
        let mut notes = vec![];
        for mut n in pending {
            self.automation.next += 1;
            n.id = self.automation.next;
            notes.push(
                json!({"schedule":n.id,"target":n.track,"note":n.note,"velocity":n.velocity,
                "channel":n.channel,"at_us":n.start,"release_us":n.end}),
            );
            self.automation.timed.notes.push(n);
        }
        self.automation.timed.order();
        self.poll_timed(clock(self));
        Ok(json!({"notes":notes}))
    }
}

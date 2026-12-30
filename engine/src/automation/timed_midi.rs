//! The control loop owns schedules after the worker exits. Only prepared
//! presses and releases cross the existing bounded live input queue.
use super::*;
use crate::{
    audio::live::POLYPHONY,
    model::live::{MidiAction, MidiInput},
};
use std::time::Duration;

pub(super) const LIMIT: usize = POLYPHONY;
pub(super) const MAX_MS: u64 = 60_000;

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
    fn message(&self) -> MidiInput {
        // Network sources cannot contain control characters.
        MidiInput {
            action: MidiAction::NoteOn,
            time_us: None,
            source: "\0timed".into(),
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
    fn release(&self, input: &mut crate::audio::live::Input) {
        if self.active {
            input.lift(0, &self.message());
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
        let now = self.midi_time_us();
        let next = self
            .automation
            .timed
            .notes
            .iter()
            .map(|n| if n.active { n.end } else { n.start })
            .min();
        let interval = self.midi_port_poll_interval();
        next.map_or(interval, |deadline| {
            interval.min(Duration::from_micros(deadline.saturating_sub(now)))
        })
    }

    pub(in crate::session) fn stop_timed(&mut self) {
        self.automation.timed.stop_epoch += 1;
        for n in self.automation.timed.notes.drain(..) {
            if let Some(audio) = &mut self.audio {
                n.release(&mut audio.live);
            }
        }
    }

    pub(in crate::session) fn poll_timed(&mut self, now: u64) {
        if self.automation.timed.notes.is_empty() {
            return;
        }
        let authority = self.draft_authority();
        let Some(audio) = &mut self.audio else { return };
        let catalog = self.automation.catalog;
        self.automation.timed.notes.retain_mut(|n| {
            let track = self
                .doc
                .project
                .as_ref()
                .and_then(|p| p.tracks.iter().find(|t| t.id == n.track));
            if now >= n.end
                || track.is_none()
                || n.script
                    .as_ref()
                    .is_some_and(|s| !s.approved(catalog, authority))
            {
                n.release(&mut audio.live);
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
            }
            true
        });
    }

    pub(super) fn timed_actions(
        &mut self,
        cause: &events::Cause,
        script: Option<&str>,
        calls: &[Value],
    ) -> Outcome<Value> {
        let mcp = cause.source == "mcp";
        let mut pending = Vec::with_capacity(calls.len());
        let mut cancel = Vec::new();
        let now = self.midi_time_us();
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
                        n.release(&mut audio.live);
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
        let accepted = self.midi_time_us();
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
        self.poll_timed(accepted);
        Ok(json!({"notes":notes}))
    }
}

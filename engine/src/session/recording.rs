//! Recording lives on the control thread. Only stop and explicit batch
//! commits can enter the ordinary transaction and history path.
#[path = "recording/take.rs"]
mod take;
#[cfg(test)]
#[path = "recording/tests.rs"]
mod tests;
#[path = "recording/timeline.rs"]
mod timeline;

use super::{Outcome, Session, Value, conflict, invalid, json};
use crate::model::Status;
use crate::model::live::{MidiInput, MidiRecording, RecordingAction};
use crate::model::midi_ports::MidiPortEvent;
use std::{collections::HashMap, time::Instant};
use take::Take;
use timeline::{Follow, Position};

#[derive(Default)]
pub(super) struct Recordings {
    next: u64,
    pass: u64,
    active: HashMap<u64, Take>,
}

impl Recordings {
    pub(super) fn is_recording(&self) -> bool {
        !self.active.is_empty()
    }

    pub(super) fn following_port(&self) -> bool {
        self.active
            .values()
            .any(|t| t.port.is_some() && t.follow.is_some())
    }

    pub(super) fn observe(&mut self, state: &Status, length: f64, pass: u64) {
        self.pass = pass;
        let position = Position::transport(state, length, pass);
        for take in self.active.values_mut() {
            if let Some(f) = &mut take.follow
                && f.playing
            {
                f.advance(position);
                if !state.playing {
                    take.transition(position, false, true);
                }
            }
        }
    }

    pub(super) fn lost_transport(&mut self) {
        for take in self.active.values_mut() {
            take.lost_transport();
        }
        self.pass = 0;
    }

    pub(super) fn clear(&mut self) {
        self.active.clear();
    }

    pub(super) fn disconnect(&mut self, connection: u64) {
        self.active.remove(&connection);
    }

    /// Feed only admitted messages, after resolving any selected track.
    /// An invalid take must never prevent the live release from succeeding.
    pub(super) fn input(&mut self, connection: u64, input: &MidiInput, now: u64) {
        if input.source != crate::model::live::AUDITION_SOURCE
            && let Some(take) = self.active.get_mut(&connection)
            && take.port.is_none()
        {
            take.input(input, now);
        }
    }

    pub(super) fn port_input(&mut self, event: &MidiPortEvent, arrived: Instant) {
        for take in self.active.values_mut() {
            take.port_input(event, arrived);
        }
    }

    pub(super) fn lost_stream(&mut self, stream: u64) {
        for take in self.active.values_mut() {
            if take.port.as_ref().is_some_and(|p| p.stream == stream) {
                take.lost_stream();
            }
        }
    }
}

impl Session {
    pub(super) fn recording_transition(&mut self, stop: bool) {
        self.retrospective.transition(&self.state);
        let Some(project) = &self.doc.project else {
            return;
        };
        let position = Position::transport(&self.state, project.beats(), self.recordings.pass);
        for take in self.recordings.active.values_mut() {
            take.transition(position, self.state.playing, stop);
        }
    }

    fn recording_base(&self, project_id: &str, revision: u64) -> Outcome<()> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        if project_id != self.project()?.id {
            return Err(conflict());
        }
        Ok(())
    }

    pub(super) fn midi_recording(&mut self, request: MidiRecording) -> Outcome<Value> {
        use RecordingAction::*;
        let MidiRecording {
            action,
            project_id,
            revision,
            take_id,
            beat,
            count_in_beats,
            follow_transport,
            loop_range,
            targets,
            input_port,
            overlap,
            time_us,
            events,
        } = request;
        let now = self.midi_time_us();
        let connection = self
            .connection
            .ok_or_else(|| invalid("Live recording requires a persistent connection."));
        let arming = matches!(action, Start | Commit);
        let writing = matches!(action, Start | Stop | Commit);
        let follow = follow_transport.unwrap_or(false);
        if (arming && !follow) != beat.is_some()
            || (!arming && count_in_beats.is_some())
            || (follow_transport.is_some() && action != Start)
            || (follow && time_us.is_some())
            || (loop_range.is_some() && action != Commit)
            || (input_port.is_some() && action != Start)
            || arming != targets.is_some()
            || (!arming && overlap.is_some())
            || (action == Commit) != events.is_some()
            || writing != revision.is_some()
            || writing != project_id.is_some()
            || (!writing && time_us.is_some())
            || matches!(action, Stop | Cancel) != take_id.is_some()
        {
            return Err(invalid(
                "Missing or unexpected fields for this MIDI recording action.",
            ));
        }
        if let (Some(project), Some(revision)) = (&project_id, revision) {
            self.recording_base(project, revision)?;
        }
        if let Some(port) = self
            .connection
            .and_then(|id| self.recordings.active.get(&id))
            .and_then(|take| take.port.as_ref())
        {
            self.ports.approved(&port.id, self.trusted_device_request)?;
        }
        match action {
            Status => match self.recordings.active.get(&connection?) {
                Some(take) => Ok(take.status(self.project()?, now)),
                None => Ok(json!({"active":false})),
            },
            Stop | Cancel => {
                let connection = connection?;
                let take = self
                    .recordings
                    .active
                    .get(&connection)
                    .filter(|t| Some(t.id) == take_id)
                    .ok_or_else(|| invalid("Unknown recording on this connection."))?;
                if action == Cancel {
                    self.recordings.disconnect(connection);
                    return Ok(json!({"active":false,"cancelled":true,"take_id":take_id}));
                }
                if Some(&take.project_id) != project_id.as_ref() || Some(take.revision) != revision
                {
                    return Err(conflict());
                }
                let stream = take.port.as_ref().map(|p| (p.id.clone(), p.stream));
                let epoch = self
                    .midi_edit_epoch()
                    .ok_or_else(|| ("denied", "MIDI recording permission changed.".to_owned()))?;
                if let Some((id, number)) = &stream {
                    self.merge_midi_inputs(Instant::now(), Some((id, *number)));
                }
                // Draining can invalidate or remove a take. Do not consume
                // a replacement, or commit against a changed grant or source.
                let take = self
                    .recordings
                    .active
                    .get(&connection)
                    .filter(|t| Some(t.id) == take_id)
                    .ok_or_else(conflict)?;
                self.recording_base(&take.project_id, take.revision)?;
                if self.midi_edit_epoch() != Some(epoch) {
                    return Err(("denied", "MIDI recording permission changed.".into()));
                }
                let valid_stream = if let Some((id, number)) = &stream {
                    self.ports.approved(id, self.trusted_device_request)?;
                    self.ports
                        .input_stream(id, self.trusted_device_request)
                        .is_ok_and(|(current, _)| current == *number)
                        && take
                            .port
                            .as_ref()
                            .is_some_and(|p| p.id == *id && p.stream == *number)
                } else {
                    take.port.is_none()
                };
                let mut take = self
                    .recordings
                    .active
                    .remove(&connection)
                    .ok_or_else(conflict)?;
                if !valid_stream {
                    take.lost_stream();
                }
                self.commit_take(take, time_us, now)
            }
            Start | Commit => {
                self.verify_source()?;
                let batch = action == Commit;
                let project = self.project()?;
                let beats = count_in_beats.unwrap_or_default();
                let follower = follow.then(|| Follow {
                    cursor: Position::transport(&self.state, project.beats(), self.recordings.pass),
                    playing: self.state.playing,
                    ready: false,
                    remaining: f64::from(beats),
                });
                let mut take = Take::arm(
                    &self.doc,
                    targets.unwrap(),
                    beat.unwrap_or(self.state.beat),
                    overlap.unwrap_or_default(),
                    if batch { Some(0) } else { time_us },
                    now,
                )?;
                take.timing(project, beats, loop_range, follower)?;
                if let Some(events) = events {
                    if events.len() > 16_384 || time_us.is_none() {
                        return Err(invalid(
                            "Supply a take duration in time_us and at most 16384 messages.",
                        ));
                    }
                    let project = self.project()?;
                    for input in &events {
                        input.validate().map_err(invalid)?;
                        for track in input.target.iter().chain(input.targets.iter().flatten()) {
                            if track == "selected_track"
                                || !project.tracks.iter().any(|t| t.id == *track)
                            {
                                return Err(invalid(
                                    "Recorded messages require explicit existing track IDs.",
                                ));
                            }
                        }
                        take.input(input, now);
                    }
                    return self.commit_take(take, time_us, now);
                }
                let connection = connection?;
                if let Some(id) = input_port {
                    let (stream, reported_stream) =
                        self.ports.input_stream(&id, self.trusted_device_request)?;
                    if self
                        .recordings
                        .active
                        .values()
                        .any(|t| t.port.as_ref().is_some_and(|p| p.stream == stream))
                    {
                        return Err(("busy", "This MIDI input already belongs to a take.".into()));
                    }
                    take.port = Some(take::Port {
                        id,
                        stream,
                        reported_stream,
                        started: Instant::now(),
                        anchor: None,
                    });
                }
                if self.recordings.active.contains_key(&connection)
                    || self.recordings.active.len() >= 8
                {
                    return Err((
                        "busy",
                        "A recording is active here or the session already has eight takes.".into(),
                    ));
                }
                self.realtime.acquire()?;
                self.recordings.next += 1;
                take.id = self.recordings.next;
                let status = take.status(self.project()?, now);
                self.recordings.active.insert(connection, take);
                Ok(status)
            }
        }
    }

    fn commit_take(&mut self, take: Take, time_us: Option<u64>, now: u64) -> Outcome<Value> {
        let revision = take.revision;
        let (edits, controls) =
            take.edits(self.project()?, time_us, now, &self.retained_curve_ids()?)?;
        let recorded = edits.iter().filter(|edit| edit["action"] == "add").count();
        let mut result = if edits.is_empty() {
            self.verify_source()?;
            json!({"revision":revision,"changed":false,"count":0})
        } else {
            self.transaction(revision, edits, false)?
        };
        result["recorded"] = json!(recorded);
        result["controls"] = json!(controls);
        result["active"] = json!(false);
        Ok(result)
    }
}

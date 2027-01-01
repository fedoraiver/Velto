//! Private per-connection state on the control thread. The only producer is
//! the approved hardware input drain, before MIDI transforms and routing.
#[path = "retrospective/phrase.rs"]
mod phrase;
#[path = "retrospective/stream.rs"]
mod stream;
#[cfg(test)]
#[path = "retrospective/tests.rs"]
mod tests;

use super::{Outcome, Session, Value, conflict, invalid, json, midi_ports::Ports};
use crate::model::{
    Status as Transport,
    midi_ports::MidiPortEvent,
    retrospective::{Action, Request, Settings, Status},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use stream::{Receipt, Stream};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Owner {
    connection: u64,
    source: &'static str,
    desktop: bool,
}

#[derive(Default)]
pub(super) struct Buffer {
    settings: Settings,
    streams: BTreeMap<u64, Stream>,
    caller: Option<Owner>,
    direct: Option<Owner>,
}

impl Buffer {
    pub(super) fn identify(&mut self, connection: u64, source: &'static str, desktop: bool) {
        let owner = Owner {
            connection,
            source,
            desktop,
        };
        self.streams
            .retain(|_, s| s.owner.connection != connection || s.owner == owner);
        self.caller = Some(owner);
        self.direct = None;
    }

    // One dispatch only. Never inherit authority from an outer execute_action.
    pub(super) fn authorize(&mut self, connection: u64, desktop: bool) {
        self.direct = self
            .caller
            .filter(|o| o.connection == connection && o.desktop == desktop);
    }

    pub(super) fn authorized_input(&mut self, connection: u64, desktop: bool) -> bool {
        self.direct
            .take()
            .is_some_and(|o| o.connection == connection && o.desktop == desktop)
    }

    pub(super) fn revoke(&mut self) {
        self.direct = None;
        self.caller = None;
    }

    pub(super) fn configure(&mut self, settings: Settings) {
        if self.settings == settings {
            return;
        }
        let was_enabled = self.settings.enabled;
        self.settings = settings;
        if !was_enabled || !settings.enabled {
            self.clear();
        } else {
            self.expire();
        }
    }

    pub(super) fn connect(&mut self, number: u64, connection: u64, desktop: bool, port: &str) {
        if connection != super::midi_ports::DRIVER
            && let Some(owner) = self
                .caller
                .filter(|o| o.connection == connection && o.desktop == desktop)
        {
            self.streams
                .entry(number)
                .or_insert_with(|| Stream::new(owner, port, Instant::now()));
        }
    }

    pub(super) fn disconnect(&mut self, connection: u64) {
        self.streams
            .retain(|_, stream| stream.owner.connection != connection);
    }

    pub(super) fn lost_stream(&mut self, number: u64) {
        self.streams.remove(&number);
    }

    pub(super) fn clear(&mut self) {
        let now = Instant::now();
        for stream in self.streams.values_mut() {
            stream.clear(now);
        }
    }

    pub(super) fn expire(&mut self) {
        let now = Instant::now();
        let window = self.window();
        for stream in self.streams.values_mut() {
            stream.expire(now, window);
        }
    }

    fn window(&self) -> Duration {
        Duration::from_secs(60 * u64::from(self.settings.buffer_minutes))
    }

    pub(super) fn transition(&mut self, state: &Transport) {
        let now = Instant::now();
        for stream in self.streams.values_mut() {
            stream.transition(state, now);
        }
    }

    pub(super) fn input(&mut self, event: &MidiPortEvent, arrived: Instant, state: &Transport) {
        let window = self.window();
        if self.settings.enabled
            && let Some(stream) = self.streams.get_mut(&event.stream)
        {
            stream.push(event, arrived, state, window);
        }
    }

    pub(super) fn history(&mut self, id: u64, redo: bool) {
        for stream in self.streams.values_mut() {
            stream.history(id, redo);
        }
    }

    pub(super) fn check_streams(&mut self, ports: &Ports, desktop: Option<u64>) {
        self.expire();
        self.streams.retain(|&number, stream| {
            let owner = stream.owner;
            (!owner.desktop || desktop == Some(owner.connection))
                && ports
                    .input_stream(&stream.port, owner.desktop)
                    .is_ok_and(|(active, _)| active == number)
        });
    }

    fn latest(&self, owner: Owner) -> Option<(u64, &Stream)> {
        // Driver timestamps from different streams have unrelated epochs.
        self.streams
            .iter()
            .filter(|(_, s)| s.owner == owner)
            .filter_map(|(&number, s)| Some((number, s, s.latest?)))
            .max_by_key(|(_, _, stamp)| (stamp.arrived, stamp.sequence))
            .map(|(number, s, _)| (number, s))
    }

    fn status(&self, owner: Owner) -> Status {
        let latest = self.latest(owner).map(|(_, stream)| stream);
        Status {
            settings: self.settings,
            can_recover: latest.is_some_and(Stream::can_recover),
            can_prepend: latest.is_some_and(Stream::can_prepend),
            can_clear: self
                .streams
                .values()
                .any(|s| s.owner == owner && !s.events.is_empty()),
        }
    }
}

fn denied() -> (&'static str, String) {
    (
        "denied",
        "Retrospective MIDI requires a direct request on the original connection.".into(),
    )
}

impl Session {
    fn retrospective_owner(&mut self) -> Option<Owner> {
        let connection = self.connection?;
        let desktop = self.trusted_device_request;
        self.retrospective
            .check_streams(&self.ports, self.desktop_connection);
        self.retrospective.caller.filter(|o| {
            self.managed.is_none()
                && o.connection == connection
                && o.desktop == desktop
                && if desktop {
                    self.desktop_connection == Some(connection)
                } else {
                    self.retrospective.streams.values().any(|s| s.owner == *o)
                }
        })
    }

    pub(super) fn retrospective_status(&mut self) -> Option<Status> {
        let owner = self.retrospective.direct.take()?;
        (self.retrospective_owner() == Some(owner)).then(|| self.retrospective.status(owner))
    }

    pub(super) fn set_retrospective_midi(&mut self, settings: Settings) -> Outcome<Value> {
        let owner = self.retrospective.direct.take().ok_or_else(denied)?;
        if !owner.desktop || self.retrospective_owner() != Some(owner) {
            return Err(denied());
        }
        settings.validate().map_err(invalid)?;
        self.settings
            .set_retrospective_midi(settings)
            .map_err(|error| ("settings", error))?;
        self.retrospective.configure(settings);
        Ok(json!(self.retrospective.status(owner)))
    }

    pub(super) fn retrospective_midi(&mut self, request: Request) -> Outcome<Value> {
        let owner = self.retrospective.direct.take().ok_or_else(denied)?;
        if self.retrospective_owner() != Some(owner) {
            return Err(denied());
        }
        let Request {
            action,
            project_id,
            revision,
            track,
            clip_uid,
        } = request;
        let write = matches!(action, Action::Recover | Action::Prepend);
        if write != project_id.is_some()
            || write != revision.is_some()
            || write != track.is_some()
            || (action == Action::Prepend) != clip_uid.is_some()
        {
            return Err(invalid(
                "Missing or unexpected fields for this retrospective MIDI action.",
            ));
        }
        if !write {
            if action == Action::Clear {
                let now = Instant::now();
                for stream in self
                    .retrospective
                    .streams
                    .values_mut()
                    .filter(|s| s.owner == owner)
                {
                    stream.clear(now);
                }
            }
            return Ok(json!(self.retrospective.status(owner)));
        }

        let revision = revision.ok_or_else(conflict)?;
        self.check(revision)?;
        if self.doc.error.is_some() || Some(&self.project()?.id) != project_id.as_ref() {
            return Err(conflict());
        }
        self.verify_source()?;
        // The shared drain can process a console edit. Check both the
        // document and the original owner's live stream again afterwards.
        if self.state.playing {
            self.refresh();
        }
        self.merge_midi_inputs(Instant::now(), None);
        if self.retrospective_owner() != Some(owner) {
            return Err(denied());
        }
        self.check(revision)?;
        self.verify_source()?;
        let (number, stream) = self
            .retrospective
            .latest(owner)
            .ok_or_else(|| invalid("No MIDI performance is available."))?;
        let project = self.project()?;
        let track = project
            .tracks
            .iter()
            .find(|t| Some(&t.id) == track.as_ref())
            .ok_or_else(|| invalid("Choose an existing destination track."))?;
        let previous = if let Some(uid) = clip_uid {
            let receipt = stream
                .receipt()
                .filter(|r| r.track == track.id && uid == r.uid)
                .ok_or_else(conflict)?;
            let clip = track
                .clips
                .iter()
                .find(|c| c.uid == uid && c.media.is_none())
                .filter(|c| {
                    c.pattern == receipt.pattern
                        && c.notes.first().is_some_and(|n| n.id == receipt.note)
                })
                .ok_or_else(conflict)?;
            Some((clip, receipt.first))
        } else {
            None
        };
        let pause = self.retrospective.settings.pause_seconds;
        let phrase = stream.phrase(previous.is_some(), pause, Instant::now(), &self.state)?;
        let (start, end, notes, controls) =
            phrase.place(project, &track.id, self.state.beat, previous)?;
        let (uid, mut edits) = crate::edit::retrospective::placement(
            project,
            track,
            previous.map(|(clip, _)| clip),
            start,
            end,
            &notes,
        )
        .map_err(invalid)?;
        let (curves, _) = controls
            .edits(&project.curves, &self.retained_curve_ids()?)
            .map_err(invalid)?;
        edits.extend(curves);
        if self.ports.input_stream(&stream.port, owner.desktop)?.0 != number
            || phrase.first.arrived.elapsed() > self.retrospective.window()
        {
            return Err(conflict());
        }
        let track_id = track.id.clone();
        let mut result = self.transaction(revision, edits, false)?;
        // No cursor advance before the revision-checked save succeeds.
        if let Some(stream) = self.retrospective.streams.get_mut(&number)
            && let Some(clip) = self
                .doc
                .project
                .as_ref()
                .and_then(|p| p.tracks.iter().find(|t| t.id == track_id))
                .and_then(|t| t.clips.iter().find(|c| c.uid == uid))
            && let Some(note) = clip.notes.first()
        {
            stream.commit(Receipt {
                revision: self.doc.revision,
                track: track_id,
                uid: uid.clone(),
                pattern: clip.pattern.clone(),
                note: note.id.clone(),
                first: phrase.first,
                before: phrase.before,
                floor: phrase.floor,
                through: phrase.through,
            });
        }
        result["clip_uid"] = json!(uid);
        Ok(result)
    }
}

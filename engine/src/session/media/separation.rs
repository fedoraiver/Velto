//! One handoff belongs to one verified desktop, workspace and prepared load.
//! Workers own only copies. Only a foreground desktop status request can
//! finish launching a window, and only Import can write the project.
#[path = "separation/exchange.rs"]
mod exchange;
#[path = "separation/lifecycle.rs"]
mod lifecycle;

use super::super::{conflict, time_map::Placement, transaction::Publication};
use super::{Outcome, Session, Value, invalid, json};
use crate::{
    api::{Command, PrepareAction},
    audio::{
        media::separation::{Audition, Cursor, Review},
        wav::{FreezeOutput, FreezeTarget},
    },
    edit::separation::{can_mute, edits},
    model::BeatRange,
};
use lifecycle::{State, Window};
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};
use velto_protocol::separation::{Inspection, Request, Stem};

#[derive(Default)]
pub(crate) struct Jobs {
    active: Option<Job>,
    retiring: Weak<Review>,
}

struct Job {
    id: String,
    owner: u64,
    epoch: u64,
    executable: String,
    region: crate::model::media::Region,
    start: f64,
    path: PathBuf,
    project: String,
    revision: u64,
    generation: u64,
    source: String,
    fingerprint: String,
    uid: String,
    range: BeatRange,
    duration: f64,
    can_mute: bool,
    state: State,
    window: Option<Window>,
    cursor: Arc<Cursor>,
    error: Option<String>,
}

impl Jobs {
    pub(crate) fn clear(&mut self) {
        if let Some(State::Ready(review)) = self.active.as_ref().map(|job| &job.state) {
            self.retiring = Arc::downgrade(review);
        }
        self.active = None;
    }

    pub(crate) fn playing(&self) -> bool {
        self.active.as_ref().is_some_and(|job| job.cursor.playing())
    }

    fn get(&self, id: &str, owner: u64) -> Outcome<&Job> {
        self.active
            .as_ref()
            .filter(|job| job.owner == owner && job.id == id)
            .ok_or_else(ended)
    }
}

fn ended() -> (&'static str, String) {
    ("separation_ended", "This UVR6 handoff has ended.".into())
}

impl Job {
    fn current(&self, s: &Session) -> bool {
        s.separation_epoch(self.owner) == Some(self.epoch)
            && s.settings.uvr6_path() == Some(self.executable.as_str())
            && self.path == s.path
            && s.workspace.is_some()
            && s.doc.error.is_none()
            && s.check(self.revision).is_ok()
            && self.generation == s.media.generation()
            && s.doc.project.as_ref().is_some_and(|p| {
                p.id == self.project
                    && Placement::find(p, &self.uid).is_ok_and(|placement| {
                        placement.clip.start == self.start
                            && placement.region == &self.region
                            && placement.region.source == self.source
                            && s.media.loaded(&self.source).is_some_and(|m| {
                                m.fingerprint == self.fingerprint
                                    && p.media.iter().any(|source| m.matches(source))
                            })
                    })
            })
    }

    fn review(&self) -> Outcome<&Arc<Review>> {
        if let State::Ready(review) = &self.state {
            Ok(review)
        } else {
            Err(invalid("Check the UVR6 results before audition or import."))
        }
    }
}

impl Session {
    pub(crate) fn poll_separation(&mut self) {
        // Cycle stale triple-buffer slots on the control thread. The
        // callback never destroys the last reference to decoded samples.
        if self.separation.retiring.strong_count() != 0
            && !self.separation.playing()
            && let Some(audio) = &mut self.audio
        {
            audio.separation.write(None);
        }
        let Some(job) = &self.separation.active else {
            return;
        };
        if !job.current(self) {
            self.separation.clear();
        } else if self.state.playing
            || self.recording_active()
            || self.capture.is_some()
            || self
                .audio
                .as_ref()
                .is_none_or(|audio| audio.stream_info().is_none())
            || (self.managed.is_some() && !self.has_capability(job.owner, "devices"))
        {
            job.cursor.pause();
        }
    }

    pub(in crate::session) fn separation_request(&mut self, request: Request) -> Outcome<Value> {
        let owner = self
            .connection
            .filter(|c| self.trusted_desktop() && self.desktop_connection == Some(*c))
            .ok_or_else(|| ("denied", "Only the verified desktop can use UVR6.".into()))?;
        self.poll_separation();
        let epoch = self.separation_epoch(owner).ok_or_else(ended)?;
        if let Request::Status { job }
        | Request::Collect { job }
        | Request::Audition { job, .. }
        | Request::Import { job, .. } = &request
        {
            self.separation.get(job, owner)?;
            if self.verify_source().is_err() {
                self.separation.clear();
                return Err(ended());
            }
        }
        match request {
            Request::Cancel { job } => {
                self.separation.get(&job, owner)?;
                self.separation.clear();
                return Ok(json!({"cancelled":true}));
            }
            Request::Status { job } => {
                self.separation.get(&job, owner)?;
                let mut current = self.separation.active.take().unwrap();
                if let Err(message) = current.advance(self.settings.uvr6_path(), || {
                    self.verify_source().map_err(|e| e.1)
                }) {
                    current.window = None;
                    current.state = State::Failed;
                    current.error = Some(message);
                    return Ok(json!(current.status()));
                }
                self.separation.active = Some(current);
            }
            Request::Collect { job } => {
                self.separation.get(&job, owner)?;
                self.separation
                    .active
                    .as_mut()
                    .unwrap()
                    .collect()
                    .map_err(invalid)?;
            }
            Request::Audition {
                job,
                listen,
                seconds,
            } => {
                let current = self.separation.get(&job, owner)?;
                let review = current.review()?;
                if listen.is_some() {
                    if self.managed.is_some() && !self.has_capability(owner, "devices") {
                        return Err(invalid("Audition requires audio device access."));
                    }
                    if self.state.playing || self.recording_active() || self.capture.is_some() {
                        return Err(invalid(
                            "Stop playback and disarm recording before audition.",
                        ));
                    }
                    let audio = self
                        .audio
                        .as_mut()
                        .filter(|a| a.stream_info().is_some())
                        .ok_or_else(|| invalid("Enable audio output before audition."))?;
                    current
                        .cursor
                        .set(review, listen.as_ref(), seconds)
                        .map_err(invalid)?;
                    audio.separation.write(Some(Audition {
                        review: review.clone(),
                        cursor: current.cursor.clone(),
                    }));
                } else {
                    current.cursor.set(review, None, seconds).map_err(invalid)?;
                }
            }
            Request::Import {
                revision,
                job,
                stems,
                group,
                mute_original,
            } => {
                self.check(revision)?;
                let current = self.separation.get(&job, owner)?;
                let review = current.review()?.clone();
                Stem::validate(&review.stems(), &stems).map_err(invalid)?;
                current.cursor.pause();
                let chosen = review
                    .results
                    .iter()
                    .filter(|item| stems.contains(&item.stem))
                    .collect::<Vec<_>>();
                let sources = chosen
                    .iter()
                    .map(|item| (item.stem, &item.loaded.native))
                    .collect::<Vec<_>>();
                let changes = edits(
                    self.project()?,
                    &current.uid,
                    current.range,
                    &sources,
                    group,
                    mute_original,
                )
                .map_err(invalid)?;
                self.verify_source()?;
                self.media
                    .check_capacity(
                        chosen
                            .iter()
                            .map(|r| r.loaded.native.frames.unwrap() as usize)
                            .sum(),
                    )
                    .map_err(invalid)?;
                let mut outputs = Vec::with_capacity(chosen.len());
                for item in chosen {
                    let bytes = item.package_bytes().map_err(invalid)?;
                    self.workspace
                        .as_ref()
                        .ok_or_else(conflict)?
                        .check_freeze(&item.loaded.native.path, bytes.len() as u64)
                        .map_err(invalid)?;
                    outputs.push(FreezeOutput {
                        target: FreezeTarget::Package(bytes),
                        loaded: item.loaded.clone(),
                    });
                }
                let result = self.transaction_with_publication(
                    revision,
                    changes,
                    false,
                    Some(Publication::Stems(&outputs)),
                )?;
                self.separation.clear();
                return Ok(result);
            }
            Request::Inspect {
                revision,
                clip_uid,
                prepare,
            } => {
                self.check(revision)?;
                if self.workspace.is_none() || self.doc.error.is_some() {
                    return Err(invalid("Open a valid project package before using UVR6."));
                }
                let project = self.project()?;
                let placement = Placement::find(project, &clip_uid).map_err(invalid)?;
                if placement.region.edits.ara.is_some() || placement.region.edits.muted {
                    return Err(invalid("Use an unmuted media clip without an ARA binding."));
                }
                let id = placement.region.source.clone();
                if prepare && !self.media.prepared(&id) {
                    let path = project
                        .media
                        .iter()
                        .find(|m| m.id == id)
                        .ok_or_else(conflict)?
                        .path
                        .clone();
                    self.check_realtime_command(&Command::PrepareMedia {
                        revision,
                        id: id.clone(),
                        action: PrepareAction::Load,
                        path: Some(path.clone()),
                        fingerprint: None,
                    })?;
                    self.prepare_media(revision, &id, PrepareAction::Load, Some(&path), None)?;
                }
                return Ok(json!(Inspection {
                    executable: self.settings.uvr6_path().map(str::to_owned),
                    media_generation: self.media.generation(),
                    fingerprint: self.media.loaded(&id).map(|m| m.fingerprint.clone()),
                }));
            }
            Request::Configure { executable } => {
                if self.separation.active.is_some() {
                    return Err(invalid(
                        "Finish this UVR6 handoff before changing location.",
                    ));
                }
                exchange::executable(&executable).map_err(invalid)?;
                self.settings.set_uvr6_path(executable).map_err(invalid)?;
                return Ok(json!({"executable":self.settings.uvr6_path()}));
            }
            Request::Start {
                revision,
                clip_uid,
                media_generation,
                fingerprint,
                executable,
                selection,
                authorized,
            } => {
                if !authorized || self.settings.uvr6_path() != Some(executable.as_str()) {
                    return Err(("denied", "Authorize this local UVR6 copy first.".into()));
                }
                if self.separation.active.is_some() {
                    return Err(invalid("Finish or cancel the existing UVR6 handoff first."));
                }
                self.check(revision)?;
                if self.workspace.is_none() || self.doc.error.is_some() {
                    return Err(invalid("Open a valid project package before using UVR6."));
                }
                self.verify_source()?;
                let project = self.project()?;
                let placement = Placement::find(project, &clip_uid).map_err(invalid)?;
                let clip = placement.clip;
                let range = selection.unwrap_or(BeatRange {
                    start: clip.start,
                    end: clip.start + clip.length,
                });
                if !range.within(project.beats()) {
                    return Err(invalid("Choose a range inside the media clip."));
                }
                let local = placement.local(project, range.start).map_err(invalid)?
                    ..placement.local(project, range.end).map_err(invalid)?;
                let duration = local.end - local.start;
                let input = self
                    .media
                    .separation_input(project, clip, local, media_generation, &fingerprint)
                    .map_err(invalid)?;
                let approved = exchange::executable(&executable).map_err(invalid)?;
                self.separation.active = Some(Job {
                    id: format!("{:032x}", rand::random::<u128>()),
                    owner,
                    epoch,
                    executable: executable.clone(),
                    region: placement.region.clone(),
                    start: clip.start,
                    path: self.path.clone(),
                    project: project.id.clone(),
                    revision,
                    generation: media_generation,
                    source: placement.region.source.clone(),
                    fingerprint,
                    uid: clip_uid,
                    range,
                    duration,
                    can_mute: can_mute(project, clip, range),
                    state: State::prepare(executable, approved, input).map_err(invalid)?,
                    window: None,
                    cursor: Arc::default(),
                    error: None,
                });
            }
        }
        Ok(json!(self.separation.active.as_ref().unwrap().status()))
    }
}

#[cfg(test)]
#[path = "separation/tests.rs"]
mod tests;

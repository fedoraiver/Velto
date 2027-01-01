//! Restore placement focus only after a version edit or a history step commits.
use super::{Outcome, Session, edit, invalid};
use crate::model::track_versions::TrackVersionEdit;

#[cfg(test)]
#[path = "track_versions/tests.rs"]
mod tests;

#[derive(Clone, Debug, PartialEq)]
struct Focus {
    track: Option<String>,
    uid: Option<String>,
}

impl Focus {
    fn capture(session: &Session) -> Self {
        let state = &session.state;
        let uid = session
            .doc
            .project
            .as_ref()
            .and_then(|p| {
                p.tracks
                    .iter()
                    .find(|t| Some(&t.id) == state.track.as_ref())
            })
            .and_then(|t| t.clips.iter().find(|c| Some(&c.id) == state.clip.as_ref()))
            .map(|clip| clip.uid.clone());
        Self {
            track: state.track.clone(),
            uid,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct VersionFocus {
    client: Option<String>,
    before: Focus,
    after: Focus,
}

pub(super) struct PendingFocus {
    before: Focus,
    track: String,
    previous: String,
    duplicate: bool,
}

impl Session {
    fn version_connection(&self) -> Option<u64> {
        self.contexts.connection().or(self.connection)
    }

    pub(super) fn prepare_version_focus(
        &self,
        request: &TrackVersionEdit,
    ) -> Outcome<PendingFocus> {
        use crate::model::track_versions::{MAIN, TrackVersionAction};
        if self.recordings.is_recording() || self.take.is_some() {
            return Err(invalid("Finish recording before editing track versions."));
        }
        let previous = self
            .project()?
            .tracks
            .iter()
            .find(|t| t.id == request.track)
            .and_then(|t| t.active_version())
            .map_or(MAIN, |v| &v.id);
        Ok(PendingFocus {
            before: Focus::capture(self),
            track: request.track.clone(),
            previous: previous.to_owned(),
            duplicate: request.action == TrackVersionAction::Duplicate,
        })
    }

    pub(super) fn edit_track_version(&mut self, request: TrackVersionEdit) -> Outcome<()> {
        self.check(request.revision)?;
        let pending = self.prepare_version_focus(&request)?;
        let revision = request.revision;
        let selected = self
            .state
            .clip
            .clone()
            .filter(|_| self.state.track.as_ref() == Some(&request.track));
        let direct = self.managed.is_none();
        self.arrange(revision, |project, source| {
            edit::track_versions::edit(project, source, request, selected.as_deref(), direct)
        })?;
        self.commit_version_focus(revision, pending);
        Ok(())
    }

    pub(super) fn commit_version_focus(&mut self, revision: u64, pending: PendingFocus) {
        if self.doc.revision == revision {
            return;
        }
        let PendingFocus {
            before,
            track,
            previous,
            duplicate,
        } = pending;
        let client = if self.managed.is_some() {
            let Some(connection) = self.version_connection() else {
                return;
            };
            let Some(client) = self.participant_client_id(connection).map(str::to_owned) else {
                return;
            };
            // Only direct clients share the selection encoded in project text.
            if self.state.track.as_ref() == Some(&track)
                && self
                    .doc
                    .project
                    .as_ref()
                    .and_then(|p| p.tracks.iter().find(|t| t.id == track))
                    .and_then(|t| t.active_version())
                    .is_some_and(|v| v.id != previous)
            {
                let uid = before
                    .uid
                    .clone()
                    .filter(|_| before.track.as_ref() == Some(&track));
                let restored = self.version_selection(connection, &track, &previous, uid);
                if !duplicate {
                    self.state.clip = restored;
                }
            }
            Some(client)
        } else {
            None
        };
        let after = Focus::capture(self);
        if before != after
            && let Some(step) = self.undo.last_mut()
            && step.id == self.doc.revision
        {
            step.version_focus = Some(VersionFocus {
                client,
                before,
                after,
            });
        }
    }

    pub(super) fn restore_version_focus(&mut self, focus: &VersionFocus, redo: bool) {
        // Numeric socket IDs can be reused. Registration issues a new client ID.
        if self.managed.is_some() {
            let Some(client) = self
                .version_connection()
                .and_then(|id| self.participant_client_id(id))
            else {
                return;
            };
            if focus.client.as_deref() != Some(client) {
                return;
            }
        } else if focus.client.is_some() {
            return;
        }
        let focus = if redo { &focus.after } else { &focus.before };
        let track = self.doc.project.as_ref().and_then(|p| {
            p.tracks
                .iter()
                .find(|track| Some(&track.id) == focus.track.as_ref())
        });
        self.state.track = track.map(|t| t.id.clone());
        self.state.clip = track
            .and_then(|t| t.clips.iter().find(|c| Some(&c.uid) == focus.uid.as_ref()))
            .map(|c| c.id.clone());
    }
}

//! Restore placement focus only after a version edit or a history step commits.
use super::{Outcome, Session, edit, invalid};
use crate::model::track_versions::TrackVersionEdit;
use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "track_versions/tests.rs"]
mod tests;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct VersionFocus {
    actor: String,
    before: Focus,
    after: Focus,
}

impl Session {
    pub(super) fn edit_track_version(&mut self, request: TrackVersionEdit) -> Outcome<()> {
        self.check(request.revision)?;
        if self.recordings.is_recording() || self.take.is_some() {
            return Err(invalid("Finish recording before editing track versions."));
        }
        let revision = request.revision;
        let before = Focus::capture(self);
        let selected = if self.state.track.as_ref() == Some(&request.track) {
            self.state.clip.clone()
        } else {
            None
        };
        // Keep the normal candidate parse, package checks, live ARA save guard,
        // resource retention and final source comparison on every path.
        self.arrange(revision, |project, source| {
            edit::track_versions::edit(project, source, request, selected.as_deref())
        })?;
        if self.doc.revision != revision {
            let after = Focus::capture(self);
            if before != after
                && let Some(step) = self.undo.last_mut()
                && step.id == self.doc.revision
            {
                step.version_focus = Some(VersionFocus {
                    actor: self.actor_id.clone(),
                    before,
                    after,
                });
            }
        }
        Ok(())
    }

    pub(super) fn restore_version_focus(&mut self, focus: &VersionFocus, redo: bool) {
        if self.actor_id != focus.actor {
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

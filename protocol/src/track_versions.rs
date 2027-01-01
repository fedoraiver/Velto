//! Arrangement alternatives belong to one track. Mix and routing stay on the track.
use crate::{
    Clip, Project, Track,
    curves::{CurveChange, CurveInstance},
    media::ClipParameter,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const MAIN: &str = "main";
pub const MAX_VERSIONS: usize = 128;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrackVersion {
    /// Track-local, independent of the display name and row order.
    pub id: String,
    pub name: String,
    pub active: bool,
    /// Local placement ID to focus when this version becomes active again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    /// Active placements live only in Track::clips, including during freeze.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<Clip>,
    pub line: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackVersionAction {
    /// Activate a new empty arrangement.
    Create,
    /// Activate a copy with independent placements referencing the same sources.
    Duplicate,
    Activate,
    Rename,
    /// Deleting the current version activates its previous neighbor, or the next at the start.
    Delete,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackVersionEdit {
    pub revision: u64,
    #[schemars(description = "Stable track ID. Linked mix controls are unaffected.")]
    pub track: String,
    pub action: TrackVersionAction,
    #[schemars(description = "Version ID for activate, rename or delete. Implicit ID is main.")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[schemars(description = "Single-line version name for create, duplicate or rename.")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Track {
    /// A track without declarations has one implicit, unnamed main arrangement.
    pub fn active_version(&self) -> Option<&TrackVersion> {
        self.versions.iter().find(|v| v.active)
    }

    pub fn inactive_clips(&self) -> impl Iterator<Item = &Clip> {
        self.versions.iter().flat_map(|v| &v.clips)
    }

    /// Compare archived arrangements for access checks and change notifications.
    /// Unrelated edits may shift both placement and pattern line numbers.
    pub fn same_versions(&self, other: &Self) -> bool {
        self.versions.len() == other.versions.len()
            && self.versions.iter().zip(&other.versions).all(|(a, b)| {
                a.id == b.id
                    && a.name == b.name
                    && a.active == b.active
                    && a.selected == b.selected
                    && a.clips.len() == b.clips.len()
                    && a.clips.iter().zip(&b.clips).all(|(a, b)| {
                        a.uid == b.uid
                            && a.id == b.id
                            && a.pattern == b.pattern
                            && a.media == b.media
                            && a.start == b.start
                            && a.length == b.length
                            && a.notes == b.notes
                    })
            })
    }
}

impl Project {
    /// Resolving a stored binding must not make an inactive placement editable.
    pub(crate) fn check_version_curves(&self, changes: &[CurveChange]) -> Result<(), String> {
        use CurveChange::*;
        let hidden: std::collections::HashSet<_> = self
            .tracks
            .iter()
            .flat_map(Track::inactive_clips)
            .map(|c| c.uid.as_str())
            .collect();
        if hidden.is_empty() {
            return Ok(());
        }
        let note_hidden = |note: &str| {
            note.rsplit_once(':')
                .is_some_and(|(uid, _)| hidden.contains(uid))
        };
        let clip_hidden = |target: &str| {
            ClipParameter::parse(target).is_some_and(|(uid, _)| hidden.contains(uid))
        };
        let inactive = |i: &CurveInstance| {
            i.note_id.as_deref().is_some_and(note_hidden) || clip_hidden(&i.target)
        };
        let hidden_instance = |id: &str| {
            self.curves
                .instances
                .iter()
                .any(|i| i.id == id && inactive(i))
        };
        for change in changes {
            let blocked = match change {
                AddInstance { instance } => inactive(instance),
                UpdateInstance { id, target, .. } => {
                    hidden_instance(id) || target.as_deref().is_some_and(clip_hidden)
                }
                BindNote { id, note_id } => {
                    hidden_instance(id) || note_id.as_deref().is_some_and(note_hidden)
                }
                Brush { id, .. }
                | Detach { id, .. }
                | SetLink { id, .. }
                | SetChain { id, .. }
                | LinkedCopy { id, .. }
                | Bake { id, .. }
                | ApplyPreset { id, .. }
                | DeleteInstance { id } => hidden_instance(id),
                // A shape is shared deliberately. The grant must cover every user.
                _ => false,
            };
            if blocked {
                return Err("Activate the track version before editing its curve binding.".into());
            }
        }
        Ok(())
    }
}

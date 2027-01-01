//! Keep note selection local to this canvas. Never reinstate indices by position.
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(in crate::arrangement) struct NoteMemory {
    document: Option<Id>,
    revision: u64,
    last: Option<Focus>,
    saved: VecDeque<(Id, piano::Selection)>,
}

struct Focus {
    track: String,
    version: String,
    local: Option<String>,
    placement: Option<Id>,
}

impl Focus {
    fn capture(project: &Project, status: &Status) -> Option<Self> {
        let track = project
            .tracks
            .iter()
            .find(|t| Some(&t.id) == status.track.as_ref())?;
        let version = track.active_version().map_or(MAIN, |v| &v.id);
        let placement = track
            .clips
            .iter()
            .find(|c| c.media.is_none() && Some(&c.id) == status.clip.as_ref())
            .map(|c| Id::new((&track.id, version, &c.uid)));
        Some(Self {
            track: track.id.clone(),
            version: version.into(),
            local: status.clip.clone(),
            placement,
        })
    }
}

impl Canvas {
    pub(in crate::arrangement) fn sync_version_notes(&mut self, doc: &Document, status: &Status) {
        let Some(project) = doc.project.as_ref() else {
            self.version_notes = NoteMemory::default();
            return;
        };
        let memory = &mut self.version_notes;
        let document = Id::new((&doc.file, &project.id));
        if memory.document != Some(document) {
            *memory = NoteMemory {
                document: Some(document),
                ..Default::default()
            };
        }
        if memory.revision == doc.revision
            && memory.last.as_ref().is_some_and(|old| {
                Some(&old.track) == status.track.as_ref() && old.local == status.clip
            })
        {
            return;
        }
        let current = Focus::capture(project, status);
        let switched = memory.revision != doc.revision
            && memory.last.as_ref().is_some_and(|old| {
                project.tracks.iter().any(|t| {
                    t.id == old.track
                        && t.active_version().map_or(MAIN, |v| v.id.as_str()) != old.version
                })
            });
        if switched {
            if let Some(key) = memory.last.as_ref().and_then(|f| f.placement) {
                memory.saved.retain(|(id, _)| *id != key);
                memory
                    .saved
                    .push_back((key, std::mem::take(&mut self.selection)));
                if memory.saved.len() > MAX_VERSIONS {
                    memory.saved.pop_front();
                }
            }
            if let Some(key) = current.as_ref().and_then(|f| f.placement)
                && let Some(index) = memory.saved.iter().position(|(id, _)| *id == key)
                && let Some((_, mut selection)) = memory.saved.remove(index)
            {
                selection.refresh(doc, status);
                self.selection = selection;
            }
        }
        memory.last = current;
        memory.revision = doc.revision;
    }
}

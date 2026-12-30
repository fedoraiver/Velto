//! A release projects one placement. The source document and its indices stay intact.
use super::*;
use crate::preview::{self, Until};
use std::sync::Arc;

#[derive(Clone)]
struct Pending {
    revision: u64,
    original_len: usize,
    clip: Arc<Clip>,
}

pub(super) fn key(doc: &Document, clip: &Clip) -> Id {
    Id::new((
        "piano-notes",
        &doc.file,
        doc.project.as_ref().map(|p| &p.id),
        &clip.uid,
    ))
}

impl Canvas {
    /// Read-only while waiting. New occurrences at the end have no engine ID yet.
    pub(crate) fn pending_notes(ctx: &Context, doc: &Document, clip: &Clip) -> Option<Arc<Clip>> {
        let key = key(doc, clip);
        let pending = preview::get::<Pending>(ctx, key)?;
        if doc.error.is_some()
            || doc.project.is_none()
            || pending.revision != doc.revision
            || clip.media.is_some()
            || pending.clip.id != clip.id
            || pending.original_len != clip.notes.len()
            || clip
                .notes
                .iter()
                .zip(&pending.clip.notes)
                .any(|(a, b)| a.id != b.id)
        {
            preview::clear(ctx, key);
            return None;
        }
        Some(pending.clip)
    }
}

pub(super) fn stage(
    ctx: &Context,
    doc: &Document,
    original: &Clip,
    request: &Value,
    clip: Clip,
) -> Arc<Clip> {
    let clip = Arc::new(clip);
    preview::stage(
        ctx,
        key(doc, original),
        request,
        Until::Document(doc.revision),
        Pending {
            revision: doc.revision,
            original_len: original.notes.len(),
            clip: clip.clone(),
        },
    );
    clip
}

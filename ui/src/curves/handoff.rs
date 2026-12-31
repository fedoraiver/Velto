//! Keep a validated batch available to every view of each affected source.
use super::*;
use crate::preview::{self, Until};
use std::{collections::BTreeSet, sync::Arc};

pub(super) fn project_key(doc: &Document) -> Id {
    Id::new(("curves", &doc.file, doc.project.as_ref().map(|p| &p.id)))
}

pub(super) struct Display {
    project: Id,
    revision: u64,
    sources: BTreeSet<String>,
    created: BTreeSet<String>,
    pub(super) curves: Curves,
}

impl Display {
    pub(super) fn new(doc: &Document, batch: &Batch, curves: Curves) -> Self {
        let sources = batch
            .changes
            .iter()
            .filter_map(|change| match change {
                CurveChange::ReplaceRange { source, .. } => Some(source.clone()),
                CurveChange::Brush { id, .. } => Some(Lane::get(&curves, id)?.s.id.clone()),
                _ => None,
            })
            .collect();
        Self {
            project: project_key(doc),
            revision: doc.revision,
            sources,
            created: batch
                .changes
                .iter()
                .filter_map(|change| match change {
                    CurveChange::AddSource { source } => Some(source.id.clone()),
                    _ => None,
                })
                .collect(),
            curves,
        }
    }

    pub(super) fn valid(&self, doc: &Document) -> bool {
        self.project == project_key(doc)
            && self.revision == doc.revision
            && doc.error.is_none()
            && doc.project.as_ref().is_some_and(|p| {
                self.sources
                    .iter()
                    .all(|id| p.curves.source(id).is_some() != self.created.contains(id))
            })
    }

    pub(super) fn affects(&self, lane: Lane<'_>) -> bool {
        // An axis link reads the driver's input even on a different source.
        self.sources.contains(&lane.s.id)
            || lane.i.link.as_ref().is_some_and(|link| {
                Lane::get(lane.curves, &link.driver)
                    .is_some_and(|driver| self.sources.contains(&driver.s.id))
            })
    }
}

// Keep only lookup keys in the editor. The ticket owns the display and can
// discard it even while all the curve panels are hidden.
#[derive(Default)]
pub(super) struct Submitted(Vec<Id>);

pub(super) struct View(Vec<Arc<Display>>);

impl Submitted {
    pub(super) fn stage(&mut self, ctx: &Context, request: &Value, display: Display) {
        let key = display.project.with(("sources", &display.sources));
        self.0
            .retain(|&id| id != key && preview::get::<Arc<Display>>(ctx, id).is_some());
        self.0.push(key);
        preview::stage(
            ctx,
            key,
            request,
            Until::Document(display.revision),
            Arc::new(display),
        );
    }

    pub(super) fn read(&self, ctx: &Context, doc: &Document) -> View {
        let mut visible = Vec::new();
        for &key in self.0.iter().rev() {
            let Some(batch) = preview::get::<Arc<Display>>(ctx, key) else {
                continue;
            };
            if batch.valid(doc) {
                visible.push(batch);
            } else {
                preview::clear(ctx, key);
            }
        }
        View(visible)
    }
}

impl View {
    pub(super) fn lane<'a>(&'a self, curves: &'a Curves, id: &str) -> Option<Lane<'a>> {
        let lane = Lane::get(curves, id)?;
        for batch in &self.0 {
            if batch.affects(lane)
                && let Some(next) = Lane::get(&batch.curves, id)
                && next.i == lane.i
            {
                return Some(next);
            }
        }
        Some(lane)
    }
}

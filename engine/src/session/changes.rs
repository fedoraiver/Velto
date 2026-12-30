//! Selective undo is a new, revision-checked edit. Global history still owns
//! the source snapshots for undo and redo.
use super::{Change, Document, Outcome, Project, Session, Value, format, invalid, json};
use crate::model::history::{Edit, Operation, Receipt};
use patch::Patch;
pub(in crate::session) use rebase::rebase_draft;
pub(in crate::session) use revert::reverse_edit;
use rows::Rows;

#[path = "changes/effects.rs"]
mod effects;
#[path = "changes/patch.rs"]
mod patch;
#[path = "changes/rebase.rs"]
mod rebase;
#[path = "changes/revert.rs"]
mod revert;
#[path = "changes/rows.rs"]
mod rows;

const LIMIT: usize = 20;

#[derive(Default)]
pub(super) struct Changes {
    file: String,
    project: String,
    managed: bool,
    entries: Vec<Entry>,
}

struct Entry {
    id: String,
    actor: String,
    revision: u64,
    edit: Edit,
    patch: Result<Patch, &'static str>,
}

impl Entry {
    fn overlap<'a>(&'a self, other: &'a Self) -> Option<&'a str> {
        match (&self.patch, &other.patch) {
            (Ok(a), Ok(b)) => a.effects.overlap(&b.effects),
            _ => Some("an unclassified project change"),
        }
    }
}

impl Changes {
    fn current(&self, doc: &Document, managed: bool) -> &[Entry] {
        // External saves, resource cleanup, switches and unrecorded revisions
        // break the chain. Never resurrect data from discarded history.
        if self.managed == managed
            && self.file == doc.file
            && doc.error.is_none()
            && doc.project.as_ref().is_some_and(|p| p.id == self.project)
            && self
                .entries
                .last()
                .is_some_and(|e| e.revision == doc.revision)
        {
            &self.entries
        } else {
            &[]
        }
    }

    pub(super) fn record(
        &mut self,
        actor: &str,
        before: &Document,
        after: &Document,
        managed: bool,
        mut edit: Edit,
    ) -> Edit {
        let project = after.project.as_ref().map_or("", |p| p.id.as_str());
        if self.current(before, managed).is_empty()
            || self.file != after.file
            || self.project != project
        {
            self.entries.clear();
            self.file.clone_from(&after.file);
            self.project = project.to_owned();
            self.managed = managed;
        }
        if self.entries.len() == LIMIT {
            self.entries.remove(0);
        }
        let patch = Patch::identify(before, after, managed);
        if edit.targets.is_empty()
            && let Ok(patch) = &patch
        {
            for object in patch.effects.objects.iter().take(4) {
                super::history::target(&mut edit, object);
            }
        }
        self.entries.push(Entry {
            id: format!("tx_{:032x}", rand::random::<u128>()),
            actor: actor.into(),
            revision: after.revision,
            edit: edit.clone(),
            patch,
        });
        edit
    }
}

fn blocked(reason: impl Into<String>) -> (&'static str, String) {
    ("conflict", reason.into())
}

impl Session {
    // The list and the write path must agree about dependencies, identity and
    // the caller's *current* scope. Do not stage adapters or load blobs to list.
    fn inverse(
        &self,
        entry: &Entry,
        later: &[Entry],
        current: Option<&Rows<'_>>,
    ) -> Outcome<(String, Change)> {
        let patch = entry.patch.as_ref().map_err(|why| invalid(*why))?;
        let effects = &patch.effects;
        if let Some(reason) = effects.blocked {
            return Err(invalid(reason));
        }
        if let Some((id, key)) = later
            .iter()
            .find_map(|e| entry.overlap(e).map(|key| (&e.id, key)))
        {
            return Err(blocked(format!("Later transaction {id} depends on {key}.")));
        }
        let rows = current
            .ok_or_else(|| blocked("The current document has no reliable object identities."))?;
        let source = patch.apply(&self.doc.source, rows).map_err(blocked)?;
        if self.managed.is_none() {
            return Ok((source, Change::Edit));
        }
        let before = self.project()?;
        let (after, states) = format::parse_document(&source, &self.temporary_id)
            .map_err(|e| blocked(format!("The remaining project would be invalid. {e}")))?;
        if after.id != before.id || after.id_persisted != before.id_persisted {
            return Err(blocked("The project identity would change."));
        }
        if !patch.same_objects(&source, &after, rows) {
            return Err(blocked(
                "Restoring the original rows would affect different objects or references.",
            ));
        }
        self.check_undo_scope(&entry.actor, before, &after)?;
        effects.check_rows(self, before, &after)?;
        self.check_package_media(&after)?;
        let device = !effects.devices.is_empty();
        for (needed, capability) in [(device, "plugins"), (effects.files, "files")] {
            if needed
                && !(self.trusted_desktop()
                    && self
                        .connection
                        .is_some_and(|c| self.has_capability(c, capability)))
            {
                return Err((
                    "denied",
                    format!(
                        "This change requires the verified desktop with the {capability} capability."
                    ),
                ));
            }
        }
        if device {
            if self.hosts.busy() || self.editor_request_pending() {
                return Err(blocked(
                    "Wait for pending plugin host or editor requests to finish.",
                ));
            }
            if let Some(id) = effects.devices.iter().find(|id| self.hosts.running(id)) {
                return Err(blocked(format!(
                    "Save the state of plugin {id} and stop its host before undoing this change."
                )));
            }
            // Device saves validate both snapshots and bindings, preserve pool
            // versions and add one global edit. They must never start a host.
            self.hosts.check_buses(&after).map_err(blocked)?;
        } else if states != self.plugins.index {
            return Err(blocked(
                "The inverse would change an unrelated plugin checkpoint.",
            ));
        }
        Ok((source, if device { Change::Device } else { Change::Edit }))
    }

    pub(super) fn list_changes(&self) -> Outcome<Value> {
        let managed = self.managed.is_some();
        let entries = self.changes.current(&self.doc, managed);
        let stale = managed
            && !entries.is_empty()
            && (self.read_error.is_some() || self.verify_source().is_err());
        let rows = (!stale && !entries.is_empty())
            .then(|| Rows::read(&self.doc, managed))
            .flatten();
        let mut changes = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let related = |slice: &[Entry]| {
                slice
                    .iter()
                    .filter(|e| entry.overlap(e).is_some())
                    .map(|e| e.id.clone())
                    .collect::<Vec<_>>()
            };
            let later = &entries[index + 1..];
            let blocked_reason = if stale {
                Some(
                    "The project on disk differs from the current revision or cannot be read."
                        .into(),
                )
            } else {
                self.inverse(entry, later, rows.as_ref())
                    .err()
                    .map(|(_, message)| message)
            };
            let effects = entry.patch.as_ref().ok().map(|p| &p.effects);
            changes.push(json!({
                "transaction_id": entry.id, "actor": entry.actor, "revision": entry.revision,
                "parameters": effects.into_iter().flat_map(|e| &e.parameters).collect::<Vec<_>>(),
                "objects": effects.into_iter().flat_map(|e| &e.objects).collect::<Vec<_>>(),
                "dependencies": related(&entries[..index]),
                "can_undo": blocked_reason.is_none(), "blocked_reason": blocked_reason,
                "blocked_by": related(later),
            }));
        }
        Ok(json!({"revision": self.doc.revision, "changes": changes}))
    }

    pub(super) fn undo_change(
        &mut self,
        revision: u64,
        transaction_id: Option<&str>,
        actor: Option<&str>,
    ) -> Outcome<Value> {
        self.check(revision)?;
        let actor = actor.unwrap_or(&self.actor_id);
        let entries = self.changes.current(&self.doc, self.managed.is_some());
        let index = entries
            .iter()
            .rposition(|e| e.actor == actor && transaction_id.is_none_or(|id| e.id == id))
            .ok_or_else(|| {
                invalid("No matching transaction for this actor in the current history.")
            })?;
        let entry = &entries[index];
        let rows = Rows::read(&self.doc, self.managed.is_some());
        let (source, change) = self.inverse(entry, &entries[index + 1..], rows.as_ref())?;
        let undone = entry.id.clone();
        let history = Receipt {
            id: entry.revision,
            redo: false,
            edit: entry.edit.clone(),
        };
        let edit = Edit {
            operation: Operation::UndoChange,
            targets: history.edit.targets.clone(),
            ..Edit::default()
        };
        self.verify_source()?;
        self.with_history_edit(Some(edit), |s| s.save(source, change))?;
        Ok(
            json!({"revision": self.doc.revision, "undone": undone, "status": self.state, "history": history}),
        )
    }
}

#[cfg(test)]
#[path = "changes/tests.rs"]
mod tests;

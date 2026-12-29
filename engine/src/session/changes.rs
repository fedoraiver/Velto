//! Selective undo is a new, revision-checked edit. Global history still owns
//! the source snapshots for undo and redo.
use super::{Change, Document, Outcome, Session, Value, conflict, invalid, json};
use crate::model::parameters::Parameter;
use std::collections::BTreeMap;

const LIMIT: usize = 20;

#[derive(Default)]
pub(super) struct Changes {
    entries: Vec<Entry>,
}

struct Entry {
    id: String,
    actor: String,
    revision: u64,
    // Empty means that independence could not be proved for this transaction.
    fields: BTreeMap<String, Patch>,
}

struct Patch {
    before: String,
    after: String,
}

// Parsed track locations are one-based. Use public parameter addresses as
// keys, since inserting a property may shift every subsequent line.
type Rows<'a> = BTreeMap<String, (usize, &'a str)>;

fn rows(doc: &Document) -> Option<Rows<'_>> {
    let mut tracks = doc.project.as_ref()?.tracks.iter().peekable();
    let mut track = None;
    let mut rows = Rows::new();
    let mut offset = 0;
    for (index, line) in doc.source.split_inclusive('\n').enumerate() {
        if let Some(next) = tracks.next_if(|t| t.line == index + 1) {
            track = Some(next.id.as_str());
        } else if let Some(id) = track {
            let key = line.split("//").next()?.split_whitespace().next();
            if key == Some("end") {
                track = None;
            } else if let Some(parameter @ (Parameter::Gain | Parameter::Pan)) =
                key.and_then(Parameter::from_key)
            {
                rows.insert(parameter.address(id), (offset, line));
            }
        }
        offset += line.len();
    }
    Some(rows)
}

fn inverse(source: &str, rows: &Rows<'_>, fields: &BTreeMap<String, Patch>) -> Option<String> {
    let mut replacements = Vec::new();
    for (address, patch) in fields {
        let &(start, line) = rows.get(address)?;
        if line != patch.after {
            return None;
        }
        replacements.push((start, line.len(), patch.before.as_str()));
    }
    Some(replace_rows(source, replacements))
}

fn replace_rows(source: &str, mut replacements: Vec<(usize, usize, &str)>) -> String {
    replacements.sort_unstable_by_key(|r| r.0);
    let mut result = String::with_capacity(source.len());
    let mut cursor = 0;
    for (start, len, previous) in replacements {
        result.push_str(&source[cursor..start]);
        result.push_str(previous);
        cursor = start + len;
    }
    result.push_str(&source[cursor..]);
    result
}

fn identify(before: &Document, after: &Document) -> Option<BTreeMap<String, Patch>> {
    if before.error.is_some()
        || after.error.is_some()
        || before.file != after.file
        || before.project.as_ref()?.id != after.project.as_ref()?.id
    {
        return None;
    }
    let mut old = rows(before)?;
    let new = rows(after)?;
    let mut fields = BTreeMap::new();
    for (address, &(_, line)) in &new {
        let previous = old.remove(address).map_or("", |r| r.1);
        if previous != line {
            fields.insert(
                address.clone(),
                Patch {
                    before: previous.into(),
                    after: line.into(),
                },
            );
        }
    }
    // A partial match (e.g. gain plus a plug-in checkpoint) must never allow
    // selectively reverting just part of a transaction.
    if fields.is_empty() && old.is_empty() {
        return None;
    }
    let restored = inverse(&after.source, &new, &fields)?;
    if old.is_empty() {
        return (restored == before.source).then_some(fields);
    }
    // Undoing an insertion removes a row. Keep its exact dependencies so
    // unrelated edits remain undoable, but never guess where to reinsert it.
    let mut removed = Vec::new();
    for (address, (start, line)) in old {
        removed.push((start, line.len(), ""));
        fields.insert(
            address,
            Patch {
                before: line.into(),
                after: String::new(),
            },
        );
    }
    if restored != replace_rows(&before.source, removed) {
        return None;
    }
    Some(fields)
}

impl Entry {
    fn supported(&self) -> bool {
        !self.fields.is_empty() && self.fields.values().all(|patch| !patch.after.is_empty())
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.fields.is_empty()
            || other.fields.is_empty()
            || self.fields.keys().any(|key| other.fields.contains_key(key))
    }
}

impl Changes {
    fn current(&self, doc: &Document) -> &[Entry] {
        // External saves, project switches and unrecorded revisions break the chain.
        if self
            .entries
            .last()
            .is_some_and(|e| e.revision == doc.revision)
        {
            &self.entries
        } else {
            &[]
        }
    }

    pub(super) fn record(&mut self, actor: &str, before: &Document, after: &Document) {
        if self.current(before).is_empty() || before.file != after.file {
            self.entries.clear();
        }
        if self.entries.len() == LIMIT {
            self.entries.remove(0);
        }
        self.entries.push(Entry {
            id: format!("tx_{:032x}", rand::random::<u128>()),
            actor: actor.into(),
            revision: after.revision,
            fields: identify(before, after).unwrap_or_default(),
        });
    }
}

impl Session {
    pub(super) fn list_changes(&self) -> Outcome<Value> {
        let entries = self.changes.current(&self.doc);
        let mut changes = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let related = |slice: &[Entry]| {
                slice
                    .iter()
                    .filter(|e| entry.overlaps(e))
                    .map(|e| e.id.clone())
                    .collect::<Vec<_>>()
            };
            let blocked_by = related(&entries[index + 1..]);
            let can_undo = entry.supported()
                && blocked_by.is_empty()
                && (self.contexts.connection().is_none() || entry.actor == self.actor_id)
                && self.check_inverse_scope(entry.fields.keys()).is_ok();
            changes.push(json!({
                "transaction_id": entry.id, "actor": entry.actor, "revision": entry.revision,
                "parameters": entry.fields.keys().collect::<Vec<_>>(),
                "dependencies": related(&entries[..index]),
                "can_undo": can_undo,
                "blocked_by": blocked_by,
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
        let entries = self.changes.current(&self.doc);
        let index = entries
            .iter()
            .rposition(|e| e.actor == actor && transaction_id.is_none_or(|id| e.id == id))
            .ok_or_else(|| invalid("No matching transaction in the current history."))?;
        let entry = &entries[index];
        if !entry.supported() {
            return Err(invalid("This transaction cannot be selectively undone."));
        }
        if entries[index + 1..].iter().any(|e| entry.overlaps(e)) {
            return Err((
                "conflict",
                "A later transaction may depend on this change.".into(),
            ));
        }
        self.check_inverse_scope(entry.fields.keys())?;
        let source = inverse(
            &self.doc.source,
            &rows(&self.doc).ok_or_else(conflict)?,
            &entry.fields,
        )
        .ok_or_else(conflict)?;
        let undone = entry.id.clone();
        self.save(source, Change::Edit)?;
        self.state.can_undo = !self.undo.is_empty();
        self.state.can_redo = !self.redo.is_empty();
        Ok(json!({"revision": self.doc.revision, "undone": undone, "status": self.state}))
    }
}

#[cfg(test)]
#[path = "changes/tests.rs"]
mod tests;

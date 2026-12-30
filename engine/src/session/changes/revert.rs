//! Reverse a recorded edit against a draft without touching history or storage.
//! The caller authorizes and publishes the final, fully resolved candidate.
use super::{
    Document, Outcome, Patch, Project, Rows, Value, blocked, effects::Effects, format, invalid,
    json, rebase_draft, rows::Row,
};
use serde_json::Map;
use std::collections::HashMap;

fn project(doc: &Document) -> Outcome<&Project> {
    doc.project
        .as_ref()
        .filter(|_| doc.error.is_none())
        .ok_or_else(|| blocked("Reverting requires three valid project snapshots."))
}

fn same_project(a: &Project, b: &Project) -> bool {
    a.id == b.id && a.id_persisted == b.id_persisted
}

struct Preview<'a> {
    choices: &'a Map<String, Value>,
    used: usize,
    conflicts: Vec<Value>,
}

impl Preview<'_> {
    fn choose(&mut self, id: &str, current: &str, original: &str) -> Outcome<Option<String>> {
        let Some(choice) = self.choices.get(id) else {
            self.conflicts.push(json!({
                "id": id, "current": current, "original": original
            }));
            return Ok(None);
        };
        self.used += 1;
        match choice {
            Value::String(value) if value == "current" => Ok(None),
            Value::String(value) if value == "original" => Ok(Some(original.into())),
            Value::Object(map) if map.len() == 1 => {
                let text = map
                    .get("manual")
                    .and_then(Value::as_str)
                    .ok_or_else(|| invalid("A manual resolution must contain a string."))?;
                if id == "project:source" {
                    return Ok(Some(text.into()));
                }
                let template = if current.is_empty() {
                    original
                } else {
                    current
                };
                manual(template, text).map(Some)
            }
            _ => Err(invalid("Choose current, original or a manual string.")),
        }
    }

    fn finish(self, current: &Document, source: String) -> Outcome<Value> {
        if self.used != self.choices.len() {
            return Err(invalid("A resolution does not match a current conflict."));
        }
        Ok(json!({
            "changed": source != current.source,
            "source": source,
            "conflicts": self.conflicts,
        }))
    }

    // Without reliable identities, even a syntactically valid splice could
    // affect another object. Expose the full scope of the choice explicitly.
    fn whole(mut self, before: &Document, current: &Document) -> Outcome<Value> {
        let source = self
            .choose("project:source", &current.source, &before.source)?
            .unwrap_or_else(|| current.source.clone());
        let expected = project(current)?;
        if !format::parse_with_id(&source, &expected.id).is_ok_and(|p| same_project(&p, expected)) {
            return Err(invalid(
                "The resolution must preserve a valid project identity.",
            ));
        }
        self.finish(current, source)
    }
}

// Accept the exact row shown in the preview, or just the value for scalar
// properties. A manual decision must never introduce a second source row.
fn manual(template: &str, text: &str) -> Outcome<String> {
    let body = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    if body.trim().is_empty() || body.contains(['\r', '\n']) {
        return Err(invalid(
            "Provide one nonempty source row or a scalar value.",
        ));
    }
    let key = template.split_whitespace().next().unwrap_or("");
    if matches!(
        key,
        "gain"
            | "pan"
            | "mute"
            | "solo"
            | "midi_channel"
            | "sound"
            | "color"
            | "tempo"
            | "bars"
            | "meter"
    ) && !body.trim().contains(char::is_whitespace)
        && !body.contains("//")
    {
        let mut row = template.to_owned();
        crate::edit::property(&mut row, None, key, body.trim());
        return Ok(row);
    }
    if text.ends_with('\n') {
        return Ok(text.to_owned());
    }
    let ending = &template[template.trim_end_matches(['\r', '\n']).len()..];
    Ok(format!("{body}{ending}"))
}

fn ordered(left: &Rows<'_>, right: &Rows<'_>) -> bool {
    left.lines
        .iter()
        .filter_map(|row| right.positions.get(&row.key))
        .is_sorted()
}

// Reinsert missing rows next to surviving original anchors, in source order.
// Reparse and compare *every* key, event binding and byte slice. This catches
// implicit ID shifts, changed parents and comments coalescing across deletions.
fn compose(
    base: &Document,
    rows: &Rows<'_>,
    original: &Rows<'_>,
    edits: &HashMap<&str, String>,
) -> Option<Document> {
    let mut insertions = Vec::new();
    let mut anchor = rows.lines.len();
    for old in original.lines.iter().rev() {
        if let Some(&position) = rows.positions.get(&old.key) {
            anchor = position;
        } else if edits.contains_key(old.key.as_str()) {
            insertions.push((anchor, old));
        }
    }
    let mut expected = Vec::with_capacity(rows.lines.len() + insertions.len());
    let mut cursor = 0;
    for (position, row) in insertions.into_iter().rev() {
        expected.extend(rows.lines.get(cursor..position)?);
        expected.push(row);
        cursor = position;
    }
    expected.extend(&rows.lines[cursor..]);

    let mut source = String::new();
    let mut plan = Vec::with_capacity(expected.len());
    for row in expected {
        let (owner, text) = match edits.get(row.key.as_str()) {
            Some(text) if text.is_empty() => continue,
            Some(text) => (original.get(&row.key).unwrap_or(row), text.as_str()),
            None => (row, row.text),
        };
        source.push_str(text);
        plan.push((owner, text));
    }
    let prior = base.project.as_ref()?;
    let project = format::parse_with_id(&source, &prior.id).ok()?;
    if !same_project(prior, &project) {
        return None;
    }
    let result = Rows::index(&source, &project, true)?;
    if plan.len() != result.lines.len()
        || plan.iter().zip(&result.lines).any(|((owner, text), row)| {
            owner.key != row.key || owner.notes != row.notes || *text != row.text
        })
    {
        return None;
    }
    Some(Document {
        file: base.file.clone(),
        revision: base.revision,
        source,
        project: Some(project),
        error: None,
    })
}

fn equivalent(a: Option<&Row<'_>>, b: Option<&Row<'_>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.text == b.text && a.notes == b.notes,
        (None, None) => true,
        _ => false,
    }
}

pub(in crate::session) fn reverse_edit(
    before: &Document,
    after: &Document,
    current: &Document,
    resolutions: &Value,
) -> Outcome<Value> {
    let mut preview = Preview {
        choices: resolutions
            .as_object()
            .ok_or_else(|| invalid("Resolutions must be an object."))?,
        used: 0,
        conflicts: Vec::new(),
    };
    let active = project(current)?;
    for doc in [before, after] {
        if doc.file != current.file || !same_project(project(doc)?, active) {
            return Err(blocked("The project file or identity changed."));
        }
    }

    // Treat the recorded result as the common base. This handles clean
    // reversals including moves and checks indirect consumers on both sides.
    if let Ok(source) = rebase_draft(after, before, current) {
        return preview.finish(current, source);
    }
    let (Some(old), Some(post), Some(now)) = (
        Rows::read(before, true),
        Rows::read(after, true),
        Rows::read(current, true),
    ) else {
        return preview.whole(before, current);
    };
    if !ordered(&old, &post) {
        return preview.whole(before, current);
    }

    let later = Patch::between(&now, &post).effects;
    let mut fields = Vec::new();
    let mut edits = HashMap::new();
    let mut missing = false;
    // Visit every original key once, then the rows created by the edit.
    for row in old
        .lines
        .iter()
        .chain(post.lines.iter().filter(|r| old.get(&r.key).is_none()))
    {
        let id = row.key.as_str();
        let (a, b, c) = (old.get(id), post.get(id), now.get(id));
        if equivalent(a, b) || equivalent(a, c) {
            continue;
        }
        missing |= c.is_none();
        let mut effects = Effects::default();
        for part in [a, b].into_iter().flatten() {
            effects.touch(part, a.is_none() || b.is_none());
        }
        let original = a.map_or("", |r| r.text);
        fields.push((id, c.map_or("", |r| r.text), original));
        if equivalent(b, c) && effects.blocked.is_none() && effects.overlap(&later).is_none() {
            edits.insert(id, original.to_owned());
        }
    }

    if missing && !ordered(&old, &now) {
        return preview.whole(before, current);
    }

    // Removing conflicting rows from the inverse can break the remaining
    // transaction. Prove the subset against the full dependency graph again.
    if !edits.is_empty()
        && !compose(after, &post, &old, &edits)
            .is_some_and(|draft| rebase_draft(after, &draft, current).is_ok())
    {
        edits.clear();
    }
    for (id, text, original) in fields {
        if !edits.contains_key(id)
            && let Some(value) = preview.choose(id, text, original)?
        {
            edits.insert(id, value);
        }
    }
    let source = if edits.is_empty() {
        current.source.clone()
    } else {
        compose(current, &now, &old, &edits)
            .ok_or_else(|| {
                invalid("The resolutions would change other rows or invalidate the project.")
            })?
            .source
    };
    preview.finish(current, source)
}

#[cfg(test)]
#[path = "revert/tests.rs"]
mod tests;

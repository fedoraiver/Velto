//! Keep only the changed rows. A stable row can move in the file when an
//! unrelated editor inserts text, so never replay an old byte offset.
use super::{Document, Project, effects::Effects, rows::Rows};

#[derive(Default)]
pub(super) struct Patch {
    pub effects: Effects,
    replacements: Vec<Replacement>,
    insertions: Vec<Insertion>,
}

#[derive(PartialEq)]
struct Replacement {
    key: String,
    expected: String,
    previous: String,
}

struct Insertion {
    left: Option<String>,
    right: Option<String>,
    text: String,
}

// With unique keys the longest common subsequence is the increasing
// subsequence of new positions. A moved block becomes a removal and insertion.
fn stationary(old: &Rows<'_>, new: &Rows<'_>) -> Vec<bool> {
    let mut tails = Vec::<(usize, usize)>::new();
    let mut previous = vec![None; old.lines.len()];
    for (i, row) in old.lines.iter().enumerate() {
        let Some(&j) = new.positions.get(&row.key) else {
            continue;
        };
        let slot = tails.partition_point(|&(pos, _)| pos < j);
        if slot > 0 {
            previous[i] = Some(tails[slot - 1].1);
        }
        if slot == tails.len() {
            tails.push((j, i));
        } else {
            tails[slot] = (j, i);
        }
    }
    let mut keep = vec![false; old.lines.len()];
    let mut next = tails.last().map(|&(_, i)| i);
    while let Some(i) = next {
        keep[i] = true;
        next = previous[i];
    }
    keep
}

impl Patch {
    pub fn identify(
        before: &Document,
        after: &Document,
        managed: bool,
    ) -> Result<Self, &'static str> {
        let (Some(a), Some(b)) = (&before.project, &after.project) else {
            return Err("No valid project was available before and after the transaction.");
        };
        if before.file != after.file || a.id != b.id || a.id_persisted != b.id_persisted {
            return Err("The project file or project identity changed.");
        }
        let (Some(old), Some(new)) = (Rows::read(before, managed), Rows::read(after, managed))
        else {
            return Err("The transaction contains invalid text or ambiguous object identities.");
        };
        let mut patch = Self::between(&old, &new);
        // In ordinary sessions only gain/pan rows are indexed. Removing one is
        // still a dependency, but there is no reliable anchor for reinsertion.
        if !managed && !patch.insertions.is_empty() {
            let mut stripped = before.source.clone();
            for row in old.lines.iter().rev() {
                if new.get(&row.key).is_none() {
                    stripped.replace_range(row.offset..row.offset + row.text.len(), "");
                }
            }
            patch.insertions.clear();
            patch.effects.blocked = Some("A removed mixer row has no stable insertion point.");
            if patch.apply(&after.source, &new).as_deref() != Ok(stripped.as_str()) {
                return Err(
                    "Only independent gain and pan changes are available in an ordinary session.",
                );
            }
        } else if patch.apply(&after.source, &new).as_deref() != Ok(before.source.as_str()) {
            return Err("The complete original text cannot be recovered from the identified rows.");
        }
        if patch.effects.objects.is_empty() {
            return Err("The transaction has no independently identifiable project objects.");
        }
        Ok(patch)
    }

    pub(super) fn between(old: &Rows<'_>, new: &Rows<'_>) -> Self {
        let mut patch = Self::default();
        let keep = stationary(old, new);
        let mut i = 0;
        while i < old.lines.len() {
            if keep[i] {
                i += 1;
                continue;
            }
            let start = i;
            let mut text = String::new();
            while i < old.lines.len() && !keep[i] {
                let row = &old.lines[i];
                patch.effects.touch(row, true);
                text.push_str(row.text);
                i += 1;
            }
            patch.insertions.push(Insertion {
                left: start.checked_sub(1).map(|n| old.lines[n].key.clone()),
                right: old.lines.get(i).map(|row| row.key.clone()),
                text,
            });
        }
        for row in &new.lines {
            let original = old
                .positions
                .get(&row.key)
                .filter(|&&i| keep[i])
                .map(|&i| &old.lines[i]);
            if let Some(old) = original {
                if row.text == old.text && row.notes == old.notes {
                    continue;
                }
                patch.effects.touch(old, false);
            }
            patch.effects.touch(row, original.is_none());
            patch.replacements.push(Replacement {
                key: row.key.clone(),
                expected: row.text.into(),
                previous: original.map_or("", |row| row.text).into(),
            });
        }
        patch
    }

    // Independent insertions can share a gap, changing its immediate anchors.
    // Check the actual inserted bytes and the resolved objects on both sides.
    pub(super) fn same_edits(&self, target: &Rows<'_>, from: &Rows<'_>) -> bool {
        let actual = Self::between(target, from);
        self.effects == actual.effects
            && self.replacements == actual.replacements
            && self
                .insertions
                .iter()
                .map(|gap| &gap.text)
                .eq(actual.insertions.iter().map(|gap| &gap.text))
    }

    // Valid syntax alone cannot prove a removed line went back into the right
    // parent, or that implicit note numbering did not rekey a later sibling.
    pub fn same_objects(&self, source: &str, project: &Project, current: &Rows<'_>) -> bool {
        if self.insertions.is_empty()
            && !self
                .effects
                .objects
                .iter()
                .any(|key| key.starts_with("note:"))
        {
            return true;
        }
        Rows::index(source, project, true)
            .is_some_and(|candidate| Self::between(&candidate, current).effects == self.effects)
    }

    pub fn apply(&self, source: &str, current: &Rows<'_>) -> Result<String, String> {
        let mut edits = Vec::with_capacity(self.replacements.len() + self.insertions.len());
        for r in &self.replacements {
            let Some(row) = current.get(&r.key) else {
                return Err(format!("The edited row {} no longer exists.", r.key));
            };
            if row.text != r.expected {
                return Err(format!(
                    "The current text of {} differs from the recorded change.",
                    r.key
                ));
            }
            edits.push((row.offset, row.text.len(), r.previous.as_str()));
        }
        for gap in &self.insertions {
            let left = gap.left.as_deref().and_then(|key| current.get(key));
            let right = gap.right.as_deref().and_then(|key| current.get(key));
            let start = match (left, right) {
                (Some(a), Some(b)) if a.offset >= b.offset => {
                    return Err(format!("The order of {} and {} changed.", a.key, b.key));
                }
                (_, Some(b)) => b.offset,
                (Some(a), None) => a.offset + a.text.len(),
                _ => return Err("Both insertion anchors are missing.".into()),
            };
            edits.push((start, 0, gap.text.as_str()));
        }
        edits.sort_by_key(|&(start, len, _)| (start, len));
        let mut result = String::with_capacity(source.len());
        let mut cursor = 0;
        for (start, len, previous) in edits {
            result.push_str(&source[cursor..start]);
            result.push_str(previous);
            cursor = start + len;
        }
        result.push_str(&source[cursor..]);
        Ok(result)
    }
}

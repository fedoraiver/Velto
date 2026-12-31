//! Purge only removes definitions and entries owned by this project. A Store
//! can serve other projects, their history, snapshots and templates. Its keys
//! describe content, never exclusive ownership or permission to unlink it.
use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(crate) struct References {
    pub history: BTreeSet<String>,
    pub backups: BTreeSet<String>,
    pub interrupted: bool,
}

pub(crate) type Recovery = BTreeMap<String, References>;

pub(crate) struct Plan {
    pub source: String,
    pub resources: Vec<Value>,
    pub candidates: BTreeSet<String>,
    pub affected_history: BTreeSet<String>,
    pub reclaimable_bytes: usize,
    archive: Manifest,
    changed: bool,
}

impl Plan {
    pub fn verify(&self) -> io::Result<()> {
        self.archive.verify()
    }

    pub fn publish(&mut self, verify: impl Fn() -> io::Result<()>) -> io::Result<()> {
        if self.changed {
            self.archive.save(verify)?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Links {
    // Unlike a blob, a child resource can become unused when its last
    // parent is purged. Include edges from *all* retained versions.
    children: BTreeSet<String>,
    blobs: BTreeSet<String>,
}

type Graph = BTreeMap<String, Links>;

fn candidates(
    graph: &Graph,
    blocked: &BTreeSet<String>,
    recursive: bool,
) -> io::Result<BTreeSet<String>> {
    let mut parents: BTreeMap<_, usize> = graph.keys().map(|id| (id, 0)).collect();
    for links in graph.values() {
        for child in &links.children {
            *parents
                .get_mut(child)
                .ok_or_else(|| invalid("Unknown resource dependency."))? += 1;
        }
    }
    let mut queue: VecDeque<_> = parents
        .iter()
        .filter(|(id, n)| **n == 0 && !blocked.contains(**id))
        .map(|(&id, _)| id)
        .collect();
    let mut result = BTreeSet::new();
    while let Some(id) = queue.pop_front() {
        result.insert(id.clone());
        if recursive {
            for child in &graph[id].children {
                let n = parents.get_mut(child).unwrap();
                *n -= 1;
                if *n == 0 && !blocked.contains(child) {
                    queue.push_back(child);
                }
            }
        }
    }
    // Cycles and anything reachable from a retained parent stay in the pool.
    Ok(result)
}

fn dependencies(graph: &Graph, id: &str, recursive: bool) -> BTreeSet<String> {
    let mut pending = vec![id];
    let mut keys = BTreeSet::new();
    while let Some(key) = pending.pop() {
        let links = &graph[key];
        keys.extend(links.blobs.iter().cloned());
        for child in &links.children {
            if keys.insert(child.clone()) && recursive {
                pending.push(child);
            }
        }
    }
    keys
}

impl Pool<'_> {
    /// A pattern in the source need not have a stored block yet. All archived
    /// versions and all live plugin declarations must resolve beside their owner.
    pub(crate) fn verify_dependencies(&self) -> io::Result<()> {
        let mut checked = BTreeSet::new();
        for (id, entry) in &self.archive.entries {
            for version in &entry.versions {
                if let Content::Pattern { block, beats } = version {
                    let bytes = self.archive.store.read(block)?;
                    let text = std::str::from_utf8(&bytes)
                        .map_err(|_| invalid("Invalid pattern encoding."))?;
                    format::validate_pattern_block(
                        text,
                        id.strip_prefix("pattern:").unwrap(),
                        *beats,
                    )
                    .map_err(invalid)?;
                    checked.insert(block);
                }
                for key in version.dependencies() {
                    if checked.insert(key) {
                        self.archive.store.read(key)?;
                    }
                }
            }
        }
        for live in self
            .current
            .values()
            .filter(|d| d.source_rows().next().is_none())
        {
            for key in live.content.dependencies() {
                if checked.insert(key) {
                    self.archive.store.read(key)?;
                }
            }
        }
        self.archive.verify()
    }

    pub(crate) fn manifest_stamp(&self) -> Option<[u8; 32]> {
        self.archive
            .original
            .as_ref()
            .map(|bytes| Sha256::digest(bytes).into())
    }

    pub(crate) fn backup_ids(&self) -> impl Iterator<Item = &String> {
        self.archive.entries.keys().chain(self.current.keys())
    }

    pub(crate) fn plan(
        mut self,
        source: &str,
        recovery: &Recovery,
        recursive: bool,
        include_history: bool,
    ) -> io::Result<Plan> {
        let mut entries = self.archive.entries.clone();
        Self::select_current(&mut entries, &self.current);
        let mut graph = Graph::new();
        let mut owners = BTreeMap::<String, usize>::new();
        let mut blocked = BTreeSet::new();
        let mut rows = Vec::new();
        let empty = References::default();
        for (id, entry) in &entries {
            let live = self.current.get(id);
            let mut links = Links::default();
            for content in &entry.versions {
                links
                    .blobs
                    .extend(content.dependencies().map(Resource::to_string));
                links
                    .children
                    .extend(content.resource_dependencies().iter().cloned());
            }
            for key in &links.blobs {
                *owners.entry(key.clone()).or_default() += 1;
            }
            graph.insert(id.clone(), links);
            let refs = recovery.get(id).unwrap_or(&empty);
            let mut reasons = Vec::new();
            if live.is_some_and(|d| !d.references.is_empty()) {
                reasons.push("in_use");
            } else if live.is_some_and(|d| d.source_rows().next().is_none()) {
                return Err(invalid(
                    "Cannot locate the unused definition in the source.",
                ));
            }
            if entry.protected {
                reasons.push("protected");
            }
            if refs.interrupted {
                reasons.push("backup");
            }
            if !include_history && !refs.history.is_empty() {
                reasons.push("history");
            }
            if !reasons.is_empty() {
                blocked.insert(id.clone());
            }
            let mut row = Self::row(id, entry, live);
            row["history"] = json!(refs.history);
            row["backups"] = json!(refs.backups);
            row["reasons"] = json!(reasons);
            rows.push(row);
        }
        let candidates = candidates(&graph, &blocked, recursive)?;
        let mut affected_history = BTreeSet::new();
        let mut ranges = Vec::new();
        for (id, row) in entries.keys().zip(&mut rows) {
            let remove = candidates.contains(id);
            row["candidate"] = json!(remove);
            row["dependencies"] = json!(dependencies(&graph, id, false));
            row["recursive_dependencies"] = json!(dependencies(&graph, id, true));
            row["shared_dependencies"] = json!(
                graph[id]
                    .blobs
                    .iter()
                    .filter(|k| owners[*k] > 1)
                    .collect::<Vec<_>>()
            );
            if !blocked.contains(id) {
                row["reasons"] = if remove {
                    json!(["unused"])
                } else {
                    json!(["dependency"])
                };
            }
            if remove {
                if let Some(refs) = recovery.get(id) {
                    affected_history.extend(refs.history.iter().cloned());
                }
                if let Some(live) = self.current.get(id) {
                    for (start, block) in live.source_rows() {
                        let end = start + block.len();
                        if source.get(start..end) != Some(block) {
                            return Err(invalid("Resource definition does not match the source."));
                        }
                        ranges.push(start..end);
                    }
                }
            }
        }
        ranges.sort_by_key(|r| r.start);
        let mut text = String::with_capacity(source.len());
        let mut offset = 0;
        for range in ranges {
            if range.start < offset {
                return Err(invalid("Overlapping resource definitions."));
            }
            text.push_str(&source[offset..range.start]);
            offset = range.end;
        }
        text.push_str(&source[offset..]);
        let before = self.archive.entries.len();
        self.archive
            .entries
            .retain(|id, _| !candidates.contains(id));
        let changed = before != self.archive.entries.len();
        let mut reclaimed = source.len() - text.len();
        if changed {
            reclaimed += self.archive.original.as_ref().unwrap().len();
            reclaimed = reclaimed.saturating_sub(self.archive.encode()?.len());
        }
        Ok(Plan {
            source: text,
            resources: rows,
            candidates,
            affected_history,
            reclaimable_bytes: reclaimed,
            archive: self.archive,
            changed,
        })
    }
}

/// Undo and redo contain source strings, not snapshots of the entire archive.
pub(crate) fn history_ids(
    path: &Path,
    project: &Project,
    source: &str,
    states: &Index,
) -> io::Result<Vec<String>> {
    let store = Store::beside(path);
    for key in plugin_state::referenced_resources(states) {
        store.read(key)?;
    }
    let rows = definitions(path, project, source, states, false, None)?;
    for key in archive_keys(&rows) {
        store.read(key)?;
    }
    Ok(rows.into_keys().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recursive_purge_waits_for_every_parent_and_keeps_unknown_edges_closed() {
        let node = |children: &[&str]| Links {
            children: children.iter().map(|s| s.to_string()).collect(),
            blobs: BTreeSet::new(),
        };
        let mut graph = Graph::from([
            ("a".into(), node(&["b"])),
            ("b".into(), node(&["c"])),
            ("c".into(), node(&[])),
            ("d".into(), node(&["c"])),
        ]);
        let blocked = BTreeSet::from(["d".into()]);
        assert_eq!(
            candidates(&graph, &blocked, false).unwrap(),
            BTreeSet::from(["a".into()])
        );
        assert_eq!(
            candidates(&graph, &blocked, true).unwrap(),
            BTreeSet::from(["a".into(), "b".into()])
        );
        assert_eq!(
            dependencies(&graph, "a", true),
            BTreeSet::from(["b".into(), "c".into()])
        );
        assert_eq!(candidates(&graph, &BTreeSet::new(), true).unwrap().len(), 4);
        graph.insert("c".into(), node(&["b"]));
        assert_eq!(candidates(&graph, &blocked, true).unwrap().len(), 1);
        graph.insert("c".into(), node(&["unknown"]));
        assert!(candidates(&graph, &blocked, true).is_err());
    }
}

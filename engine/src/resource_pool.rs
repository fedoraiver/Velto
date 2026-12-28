//! Persistent resources are independent of the undo stacks. The current text
//! selects live versions. Save the preimage before replacing that text, so
//! either side of a failed rename can be opened without a two-file commit.
mod manifest;

use crate::{
    format,
    model::Project,
    plugin_state::{
        self, Index, StateRef,
        resources::{Resource, Store},
    },
};
use manifest::Manifest;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::Path,
};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Content {
    Pattern { block: Resource, beats: u32 },
    PluginState { state: StateRef },
}

impl Content {
    fn version(&self) -> String {
        let canonical = match self {
            Self::Pattern { block, beats } => format!("pattern {beats} {block}"),
            Self::PluginState { state } => state.declaration("_"),
        };
        format!("{:x}", Sha256::digest(canonical.as_bytes()))
    }

    pub(crate) fn plugin_id(&self) -> String {
        format!("plugin_state:{}", self.version())
    }

    fn valid_for(&self, id: &str) -> bool {
        match self {
            Self::Pattern { block, beats } => {
                id.strip_prefix("pattern:").is_some_and(format::identifier)
                    && (1..=32).contains(beats)
                    && block.len() <= 4 * 1024 * 1024
            }
            Self::PluginState { state } => {
                format::identifier(&state.plugin) && state.version != 0 && id == self.plugin_id()
            }
        }
    }

    pub(crate) fn dependencies(&self) -> impl Iterator<Item = &Resource> {
        let (first, second) = match self {
            Self::Pattern { block, .. } => (block, None),
            Self::PluginState { state } => (&state.component, state.controller.as_ref()),
        };
        std::iter::once(first).chain(second)
    }
}

#[derive(Default, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    protected: bool,
    // Most recently selected version last. Never prune on history eviction.
    versions: Vec<Content>,
}

impl Entry {
    fn select(&mut self, content: &Content) {
        if self.versions.last() == Some(content) {
            return;
        }
        if let Some(i) = self.versions.iter().position(|v| v == content) {
            self.versions[i..].rotate_left(1);
        } else {
            self.versions.push(content.clone());
        }
    }

    fn head(&self) -> &Content {
        self.versions.last().expect("validated resource")
    }
}

struct Definition<'a> {
    content: Content,
    block: Option<&'a str>,
    references: Vec<Value>,
}

type Definitions<'a> = BTreeMap<String, Definition<'a>>;

fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split("//").next().unwrap().split_whitespace()
}

/// Only called with a successfully parsed document. Retain the exact pattern
/// text, including comments, note IDs, whitespace and local line endings.
fn definitions<'a>(
    project: &Project,
    text: &'a str,
    states: &Index,
) -> io::Result<Definitions<'a>> {
    let mut rows = Definitions::new();
    let mut offset = 0;
    let mut lines = text.split_inclusive('\n').enumerate();
    while let Some((line, row)) = lines.next() {
        let start = offset;
        offset += row.len();
        let mut tokens = words(row);
        match tokens.next() {
            Some("pattern") => {
                let name = tokens
                    .next()
                    .ok_or_else(|| invalid("Missing pattern ID."))?;
                for (_, inner) in lines.by_ref() {
                    offset += inner.len();
                    if words(inner).next() == Some("end") {
                        break;
                    }
                }
                let block = &text[start..offset];
                rows.insert(
                    format!("pattern:{name}"),
                    Definition {
                        content: Content::Pattern {
                            block: Resource::of(block.as_bytes()).map_err(invalid)?,
                            beats: project.meter.0,
                        },
                        block: Some(block),
                        references: vec![],
                    },
                );
            }
            Some("plugin_state") => {
                let instance = tokens
                    .next()
                    .ok_or_else(|| invalid("Missing plugin instance."))?;
                let state = states
                    .get(instance)
                    .ok_or_else(|| invalid("Unknown plugin state."))?;
                let content = Content::PluginState {
                    state: state.clone(),
                };
                rows.entry(content.plugin_id())
                    .or_insert_with(|| Definition {
                        content,
                        block: None,
                        references: vec![],
                    })
                    .references
                    .push(json!({"instance":instance,"line":line + 1}));
            }
            _ => {}
        }
    }
    for track in &project.tracks {
        for clip in &track.clips {
            let definition = rows
                .get_mut(&format!("pattern:{}", clip.pattern))
                .ok_or_else(|| invalid("Missing pattern definition."))?;
            definition
                .references
                .push(json!({"track":track.id,"clip":clip.id,
                "instance":clip.uid,"line":clip.line,"start":clip.start}));
        }
    }
    Ok(rows)
}

pub(crate) struct Pool<'a> {
    archive: Manifest,
    current: Definitions<'a>,
}

impl<'a> Pool<'a> {
    pub(crate) fn open(
        path: &Path,
        p: &Project,
        text: &'a str,
        states: &Index,
    ) -> io::Result<Self> {
        Ok(Self {
            archive: Manifest::open(path, p)?,
            current: definitions(p, text, states)?,
        })
    }

    fn retain(archive: &mut Manifest, id: &str, live: &Definition<'_>) -> io::Result<()> {
        if let (Content::Pattern { block, .. }, Some(text)) = (&live.content, live.block) {
            archive.store.prepare(block, text.as_bytes())?.publish()?;
        }
        archive
            .entries
            .entry(id.into())
            .or_default()
            .select(&live.content);
        Ok(())
    }

    /// Archive both sides of a content change. Even restoring an older text
    /// file while the engine is closed must leave newer resources available.
    /// Unchanged placements are derived from the document on every read.
    pub(crate) fn preserve(
        mut self,
        path: &Path,
        previous: &Project,
        next: Option<(&Project, &str, &Index)>,
        verify: impl Fn() -> io::Result<()>,
    ) -> io::Result<()> {
        let mut migration = None;
        let after = if let Some((p, text, states)) = next.filter(|(p, _, _)| previous.id == p.id) {
            if previous.id_persisted != p.id_persisted {
                migration = Some(Manifest::open(path, p)?);
            }
            definitions(p, text, states)?
        } else {
            Definitions::new()
        };
        for (id, old) in &self.current {
            if after.get(id).is_none_or(|new| {
                new.content != old.content
                    || (new.references.is_empty() && !old.references.is_empty())
            }) {
                Self::retain(&mut self.archive, id, old)?;
            }
        }
        for (id, new) in &after {
            if self
                .current
                .get(id)
                .is_none_or(|old| old.content != new.content)
                || (new.references.is_empty() && !self.archive.entries.contains_key(id))
            {
                Self::retain(&mut self.archive, id, new)?;
            }
        }
        self.archive.save(&verify)?;
        if let Some(mut target) = migration {
            target.merge(&self.archive);
            target.save(|| {
                self.archive.verify()?;
                verify()
            })?;
        }
        Ok(())
    }

    pub(crate) fn protect(
        mut self,
        id: &str,
        value: bool,
        verify: impl Fn() -> io::Result<()>,
    ) -> io::Result<bool> {
        if self
            .archive
            .entries
            .get(id)
            .is_some_and(|item| item.protected)
            == value
        {
            verify()?;
            self.archive.verify()?;
            return Ok(false);
        }
        if let Some(live) = self.current.get(id) {
            Self::retain(&mut self.archive, id, live)?;
        }
        let item = self
            .archive
            .entries
            .get_mut(id)
            .ok_or_else(|| invalid("Unknown resource ID."))?;
        item.protected = value;
        self.archive.save(verify)?;
        Ok(true)
    }

    /// Each plugin snapshot has a content-derived ID. Select the current or
    /// retained version once and keep the pool as the authority for protection.
    pub(crate) fn plugin_presets(&self) -> impl Iterator<Item = Value> + '_ {
        self.current
            .keys()
            .chain(self.archive.entries.keys())
            .filter(|id| id.starts_with("plugin_state:"))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|id| {
                let content = self.resolve(id, None)?;
                let Content::PluginState { state } = content else {
                    return None;
                };
                Some(
                    json!({"id":id, "version":content.version(),"plugin_id":state.plugin,
                    "state_version":state.version,
                    "size_bytes":content.dependencies().map(Resource::len).sum::<usize>(),
                    "protected":self.archive.entries.get(id).is_some_and(|e|e.protected)}),
                )
            })
    }

    pub(crate) fn rows(mut self) -> impl Iterator<Item = Value> {
        for (id, live) in &self.current {
            self.archive
                .entries
                .entry(id.clone())
                .or_default()
                .select(&live.content);
        }
        self.archive.entries.into_iter().map(move |(id, entry)| {
            let live = self.current.remove(&id);
            let references = live.as_ref().map_or(&[][..], |d| d.references.as_slice());
            let content = entry.head();
            let (kind, name) = match content {
                Content::Pattern { .. } => ("pattern", id.strip_prefix("pattern:").unwrap()),
                Content::PluginState { state } => ("plugin_state", state.plugin.as_str()),
            };
            json!({"id":id,"kind":kind,"name":name,"version":content.version(),
                "versions":entry.versions.iter().map(Content::version).collect::<Vec<_>>(),
                "size_bytes":content.dependencies().map(Resource::len).sum::<usize>(),
                "protected":entry.protected,"unused":references.is_empty(),"users":references.len(),
                "references":references,"in_source":live.is_some()})
        })
    }

    pub(crate) fn resolve(&self, id: &str, version: Option<&str>) -> Option<&Content> {
        self.current
            .get(id)
            .map(|d| &d.content)
            .into_iter()
            .chain(
                self.archive
                    .entries
                    .get(id)
                    .into_iter()
                    .flat_map(|e| e.versions.iter().rev()),
            )
            .find(|v| version.is_none_or(|key| v.version() == key))
    }

    pub(crate) fn block(&self, id: &str, content: &Content) -> io::Result<Option<String>> {
        if let Some(def) = self.current.get(id) {
            if def.content != *content {
                return Err(invalid(
                    "A different version is already defined in this project.",
                ));
            }
            return Ok(None);
        }
        let Content::Pattern { block, beats } = content else {
            return Err(invalid("Expected a pattern."));
        };
        let text = String::from_utf8(self.archive.store.read(block)?)
            .map_err(|_| invalid("Invalid pattern encoding."))?;
        let name = id
            .strip_prefix("pattern:")
            .ok_or_else(|| invalid("Expected a pattern ID."))?;
        format::validate_pattern_block(&text, name, *beats).map_err(invalid)?;
        Ok(Some(text))
    }

    pub(crate) fn pattern_ids(&self) -> impl Iterator<Item = &str> {
        self.archive
            .entries
            .keys()
            .chain(self.current.keys())
            .filter_map(|id| id.strip_prefix("pattern:"))
    }
}

/// Identify the pool content independently of the destination file name.
/// A backup with the same text can still have different unused or protected data.
pub(crate) fn manifest_digest(
    path: &Path,
    project: &Project,
    verify_blobs: bool,
) -> io::Result<String> {
    let archive = Manifest::open(path, project)?;
    if verify_blobs {
        let keys: BTreeSet<_> = archive
            .entries
            .values()
            .flat_map(|entry| &entry.versions)
            .flat_map(Content::dependencies)
            .collect();
        for key in keys {
            archive.store.read(key)?;
        }
    }
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, &archive.entries)?;
    Ok(format!("{:x}", hash.finalize()))
}

/// A new document gets its own manifest. Never enumerate the store or infer
/// ownership from a blob name. Snapshots may share a project ID and a directory.
pub(crate) fn copy_resources(
    source: &str,
    origin: &Path,
    destination: &Path,
    destination_source: &str,
) -> io::Result<()> {
    let (project, states) = format::parse_with_states(source).map_err(invalid)?;
    let (target, target_states) = format::parse_with_states(destination_source).map_err(invalid)?;
    let archive = Manifest::open(origin, &project)?;
    let mut output = Manifest::open(destination, &target)?;
    let mut keys = BTreeSet::new();
    for entry in archive.entries.values() {
        for version in &entry.versions {
            keys.extend(version.dependencies());
        }
    }
    for state in states.values().chain(target_states.values()) {
        keys.insert(&state.component);
        keys.extend(state.controller.iter());
    }
    plugin_state::copy_blobs(keys, origin, destination)?;
    archive.verify()?;
    output.merge(&archive);
    output.save(|| archive.verify())
}

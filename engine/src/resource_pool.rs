//! Persistent resources are independent of the undo stacks. The current text
//! selects live versions. Save the preimage before replacing that text, so
//! either side of a failed rename can be opened without a two-file commit.
mod collect;
mod draft;
mod manifest;
pub(crate) mod purge;

use crate::{
    ara_archive::{self, Archive},
    edit, format, media,
    model::Project,
    plugin_state::{
        self, Index, StateRef,
        resources::{Resource, Store},
    },
};
pub(crate) use draft::rebase_entries;
use manifest::Manifest;
pub(crate) use manifest::{FreezeIndex, PackagePool, rebind_draft_pool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Content {
    Pattern { block: Resource, beats: u32 },
    PluginState { state: StateRef },
    AraArchive { archive: Archive },
    Media { path: String, attributes: String },
    CurveSource { block: Resource },
}

impl Content {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::Pattern { .. } => "pattern",
            Self::PluginState { .. } => "plugin_state",
            Self::AraArchive { .. } => "ara_archive",
            Self::Media { .. } => "media",
            Self::CurveSource { .. } => "curve_source",
        }
    }

    fn version(&self) -> String {
        let canonical = match self {
            Self::Pattern { block, beats } => format!("pattern {beats} {block}"),
            Self::PluginState { state } => state.declaration("_"),
            Self::AraArchive { archive } => {
                format!("ara_archive {} {}", archive.data, archive.owner)
            }
            Self::Media { path, attributes } => {
                format!("media {} {attributes}", edit::quoted(path))
            }
            Self::CurveSource { block } => format!("curve_source {block}"),
        };
        format!("{:x}", Sha256::digest(canonical.as_bytes()))
    }

    pub(crate) fn preset(&self) -> (String, String) {
        let version = self.version();
        (format!("plugin_state:{version}"), version)
    }

    fn frame_based(&self) -> bool {
        matches!(self, Self::Media { attributes, .. } if attributes.starts_with("frames "))
    }

    fn valid_for(&self, id: &str, portable: bool) -> bool {
        match self {
            Self::Pattern { block, beats } => {
                id.strip_prefix("pattern:").is_some_and(format::identifier)
                    && (1..=32).contains(beats)
                    && block.len() <= 4 * 1024 * 1024
            }
            Self::PluginState { state } => {
                format::identifier(&state.plugin) && state.version != 0 && id == self.preset().0
            }
            Self::AraArchive { archive } => archive.valid_for(id),
            Self::Media { path, attributes } => {
                id.strip_prefix("media:").is_some_and(format::identifier)
                    && media::validate_path(path).is_ok()
                    && (media::is_anchored(path) || (portable && collect::relative(path)))
                    && !attributes.chars().any(char::is_control)
                    && format::MediaBounds::retained(attributes).is_ok()
            }
            Self::CurveSource { block } => {
                id.strip_prefix("curve_source:")
                    .is_some_and(format::identifier)
                    && block.len() <= 4 * 1024 * 1024
            }
        }
    }

    pub(crate) fn dependencies(&self) -> impl Iterator<Item = &Resource> {
        let (first, second) = match self {
            Self::Pattern { block, .. } | Self::CurveSource { block } => (Some(block), None),
            Self::PluginState { state } => (Some(&state.component), state.controller.as_ref()),
            Self::AraArchive { archive } => (Some(&archive.data), None),
            Self::Media { .. } => (None, None),
        };
        first.into_iter().chain(second)
    }

    /// IDs of other pool entries retained by this version. Store keys are
    /// separate leaves, even when multiple declarations share their bytes.
    fn resource_dependencies(&self) -> &[String] {
        match self {
            Self::Pattern { .. }
            | Self::PluginState { .. }
            | Self::AraArchive { .. }
            | Self::Media { .. }
            | Self::CurveSource { .. } => &[],
        }
    }
}

#[derive(Default, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    protected: bool,
    // Only a committed take supplies this marker. It does not confer file
    // ownership, and a relink must never transfer it to another version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recording_version: Option<String>,
    // Most recently selected version last. Never prune on history eviction.
    versions: Vec<Content>,
}

impl Entry {
    fn valid_for(&self, id: &str, portable: bool) -> bool {
        !self.versions.is_empty()
            && (!id.starts_with("ara_archive:") || self.versions.len() == 1)
            && self.versions.iter().all(|v| v.valid_for(id, portable))
            && self.recording_version.as_ref().is_none_or(|version| {
                self.versions
                    .iter()
                    .any(|v| v.frame_based() && v.version() == *version)
            })
    }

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
    block: Option<(usize, &'a str)>,
    curve_rows: Vec<(usize, &'a str)>,
    curve_text: Option<String>,
    references: Vec<Value>,
}

impl<'a> Definition<'a> {
    fn new(content: Content) -> Self {
        Self {
            content,
            block: None,
            curve_rows: vec![],
            curve_text: None,
            references: vec![],
        }
    }

    // A source's points can be interleaved with unrelated declarations.
    fn source_rows(&self) -> impl Iterator<Item = (usize, &'a str)> + '_ {
        self.block
            .into_iter()
            .chain(self.curve_rows.iter().copied())
    }
}

type Definitions<'a> = BTreeMap<String, Definition<'a>>;

fn archive_keys<'a>(rows: &'a Definitions<'_>) -> impl Iterator<Item = &'a Resource> {
    rows.values().filter_map(|def| match &def.content {
        Content::AraArchive { archive } => Some(&archive.data),
        _ => None,
    })
}

// A digest may be shared by forks, but can never acquire a different source
// or processor during undo, snapshot restore or a three-way draft merge.
fn check_archives(entries: &BTreeMap<String, Entry>, live: &Definitions<'_>) -> io::Result<()> {
    for (id, entry) in entries {
        if id.starts_with("ara_archive:")
            && (entry.versions.len() != 1
                || live.get(id).is_some_and(|d| d.content != *entry.head()))
        {
            return Err(invalid("Conflicting owners of one ARA document archive."));
        }
    }
    Ok(())
}

fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split("//").next().unwrap().split_whitespace()
}

/// Only called with a successfully parsed document. Retain the exact pattern
/// text, including comments, note IDs, whitespace and local line endings.
fn definitions<'a>(
    path: &Path,
    project: &Project,
    text: &'a str,
    states: &Index,
    portable: bool,
    pending: Option<&BTreeMap<PathBuf, Vec<u8>>>,
) -> io::Result<Definitions<'a>> {
    let mut rows = Definitions::new();
    for source in &project.curves.sources {
        let text = edit::curve_block(source);
        if text.len() > 4 * 1024 * 1024 {
            return Err(invalid("Stored curve source exceeds 4 MiB."));
        }
        let mut def = Definition::new(Content::CurveSource {
            block: Resource::of(text.as_bytes()).map_err(invalid)?,
        });
        def.curve_text = Some(text);
        rows.insert(format!("curve_source:{}", source.id), def);
    }
    let mut media_sources = project.media.iter();
    let media_by_id: BTreeMap<_, _> = project.media.iter().map(|m| (m.id.as_str(), m)).collect();
    let devices: BTreeMap<_, _> = project
        .plugin_devices()
        .map(|(track, position, slot, device)| {
            (
                device.instance_id.as_str(),
                (&track.id, position, &slot.id, device.bypassed),
            )
        })
        .collect();
    let mut instances = project.curves.instances.iter();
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
                let mut def = Definition::new(Content::Pattern {
                    block: Resource::of(block.as_bytes()).map_err(invalid)?,
                    beats: project.meter.0,
                });
                def.block = Some((start, block));
                rows.insert(format!("pattern:{name}"), def);
            }
            Some("media") => {
                let source = media_sources
                    .next()
                    .filter(|s| s.line == line + 1)
                    .ok_or_else(|| invalid("Missing media definition."))?;
                // Keep all declared bounds, including any native frame metadata.
                // A quoted path can itself contain a comment delimiter.
                let end = row.find('"').unwrap() + edit::quoted(&source.path).len();
                let mut attributes = words(&row[end..]).collect::<Vec<_>>().join(" ");
                if let Some(seconds) = source.duration_seconds
                    && attributes.parse::<f64>() == Ok(seconds)
                {
                    attributes = seconds.to_string();
                }
                let mut def = Definition::new(Content::Media {
                    path: if portable && collect::relative(&source.path) {
                        source.path.clone()
                    } else {
                        media::anchored(path, &source.path).map_err(invalid)?
                    },
                    attributes,
                });
                def.block = Some((start, row));
                rows.insert(format!("media:{}", source.id), def);
            }
            Some("curve_source" | "curve_point") => {
                let name = tokens
                    .next()
                    .ok_or_else(|| invalid("Missing curve source ID."))?;
                rows.get_mut(&format!("curve_source:{name}"))
                    .ok_or_else(|| invalid("Missing curve source."))?
                    .curve_rows
                    .push((start, row));
            }
            Some("curve_instance") => {
                let instance = instances
                    .next()
                    .filter(|i| Some(i.id.as_str()) == tokens.next())
                    .ok_or_else(|| invalid("Missing curve instance."))?;
                rows.get_mut(&format!("curve_source:{}", instance.source))
                    .ok_or_else(|| invalid("Missing curve source."))?
                    .references
                    .push(json!({"instance":instance.id, "line":line+1,
                        "target":instance.target, "start":instance.start, "length":instance.length,
                        "transform":instance.transform.id}));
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
                // A slot locates a state user. It is not a second user, and
                // neither moves nor bypass changes create new snapshots.
                let reference = match devices.get(instance) {
                    Some((track, position, slot, bypassed)) => json!({
                        "instance":instance,"line":line + 1,"placed":true,
                        "track":track,"slot":slot,"position":position,"bypassed":bypassed
                    }),
                    None => json!({"instance":instance,"line":line + 1,"placed":false}),
                };
                rows.entry(content.preset().0)
                    .or_insert_with(|| Definition::new(content))
                    .references
                    .push(reference);
            }
            _ => {}
        }
    }
    for track in &project.tracks {
        let frozen = track.clips.len()..track.clips.len() + track.frozen_clips.len();
        for (index, clip) in track.all_clips().enumerate() {
            if let Some(binding) = clip.media.as_ref().and_then(|r| r.edits.ara.as_ref())
                && let Some(digest) = &binding.archive_digest
            {
                let entry = rows.entry(Archive::id(digest));
                let def = match entry {
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        let archive = Archive::reference(path, binding, pending)?;
                        slot.insert(Definition::new(Content::AraArchive { archive }))
                    }
                    std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
                };
                if !matches!(&def.content, Content::AraArchive { archive } if archive.matches(binding))
                {
                    return Err(invalid("Conflicting owners of one ARA document archive."));
                }
                def.references.push(json!({"track":track.id,"clip":clip.id,
                    "instance":clip.uid,"line":clip.line,"modification_id":binding.modification_id}));
            }
            let id = match &clip.media {
                Some(region) => format!("media:{}", region.source),
                None => format!("pattern:{}", clip.pattern),
            };
            let definition = rows
                .get_mut(&id)
                .ok_or_else(|| invalid("Missing clip source."))?;
            let mut reference = json!({"track":track.id,"clip":clip.id,
                "instance":clip.uid,"line":clip.line,"start":clip.start});
            if frozen.contains(&index) {
                reference["frozen"] = json!(true);
            }
            if let Some(region) = &clip.media {
                let source = media_by_id[region.source.as_str()];
                reference["source_frames"] = json!(region.frame_range(source));
                reference["offset_seconds"] = json!(region.offset_seconds);
                reference["duration_seconds"] = json!(region.duration_seconds);
            }
            definition.references.push(reference);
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
        let archive = Manifest::open(path, p)?;
        let current = definitions(path, p, text, states, archive.portable, None)?;
        check_archives(&archive.entries, &current)?;
        Ok(Self { archive, current })
    }

    pub(crate) fn live_archives(&self) -> impl Iterator<Item = &Resource> {
        archive_keys(&self.current)
    }

    pub(crate) fn stored_blobs(&self) -> BTreeSet<&Resource> {
        let retained = self
            .archive
            .entries
            .values()
            .flat_map(|entry| &entry.versions);
        let live = self.current.values().filter_map(|def| match &def.content {
            content @ (Content::PluginState { .. } | Content::AraArchive { .. }) => Some(content),
            _ => None,
        });
        retained
            .chain(live)
            .flat_map(Content::dependencies)
            .collect()
    }

    /// Never adopt an undo destination just because its digest happens to
    /// name some other blob in the checkout.
    pub(crate) fn check_archive_history(&self, project: &Project) -> io::Result<()> {
        for binding in ara_archive::bindings(project) {
            let digest = binding.archive_digest.as_deref().unwrap();
            let retained = self.resolve(&Archive::id(digest), None);
            if !matches!(retained, Some(Content::AraArchive { archive }) if archive.matches(binding))
            {
                return Err(invalid(
                    "Missing or mismatched ARA document in workspace history.",
                ));
            }
        }
        Ok(())
    }

    fn store_block(store: &Store, key: &Resource, bytes: &[u8]) -> io::Result<()> {
        store.prepare(key, bytes)?.publish()
    }

    fn retain(
        archive: &mut Manifest,
        id: &str,
        live: &Definition<'_>,
        write: impl FnOnce(&Store, &Resource, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let data = match &live.content {
            Content::Pattern { block, .. } => Some((block, live.source_rows().next().unwrap().1)),
            Content::CurveSource { block } => Some((block, live.curve_text.as_deref().unwrap())),
            Content::Media { .. } | Content::PluginState { .. } | Content::AraArchive { .. } => {
                None
            }
        };
        if let Some((block, text)) = data {
            write(&archive.store, block, text.as_bytes())?;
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
        recording: Option<&str>,
        verify: impl Fn() -> io::Result<()>,
    ) -> io::Result<Option<String>> {
        self.preserve_index(path, previous, next, recording, verify)
    }

    fn preserve_index(
        &mut self,
        path: &Path,
        previous: &Project,
        next: Option<(&Project, &str, &Index)>,
        recording: Option<&str>,
        verify: impl Fn() -> io::Result<()>,
    ) -> io::Result<Option<String>> {
        let mut migration = None;
        let after = if let Some((p, text, states)) = next.filter(|(p, _, _)| previous.id == p.id) {
            if previous.id_persisted != p.id_persisted {
                if crate::package_workspace::internal(path) {
                    self.archive.prepare_owner(path, p)?;
                } else {
                    migration = Some(Manifest::open(path, p)?);
                }
            }
            definitions(path, p, text, states, self.archive.portable, None)?
        } else {
            Definitions::new()
        };
        let take = if let Some(name) = recording {
            let id = format!("media:{name}");
            let Some(definition) = after.get(&id) else {
                return Err(invalid("Missing recorded media definition."));
            };
            if self.resolve(&id, None).is_some()
                || !definition.content.frame_based()
                || definition.references.len() != 1
            {
                return Err(invalid("Expected one new frame-based take and placement."));
            }
            Some((id, definition.content.version()))
        } else {
            None
        };
        // Both destinations of an undoable archive change must be usable
        // before replacing the text. Ordinary edits need no archive reads.
        for (old, new) in [(&self.current, &after), (&after, &self.current)] {
            for (id, def) in old {
                if let Content::AraArchive { archive } = &def.content
                    && !new.contains_key(id)
                {
                    ara_archive::verify(path, &archive.data)?;
                }
            }
        }
        self.retain_changes(&after, Self::store_block)?;
        check_archives(&self.archive.entries, &after)?;
        if let Some((id, version)) = &take {
            self.archive.entries.get_mut(id).unwrap().recording_version = Some(version.clone());
        }
        self.archive.save(&verify)?;
        if let Some(mut target) = migration {
            target.merge(&self.archive)?;
            target.save(|| {
                self.archive.verify()?;
                verify()
            })?;
        }
        Ok(take.map(|(_, version)| version))
    }

    fn retain_changes(
        &mut self,
        after: &Definitions<'_>,
        mut write: impl FnMut(&Store, &Resource, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        for (id, old) in &self.current {
            if after.get(id).is_none_or(|new| {
                new.content != old.content
                    || (new.references.is_empty() && !old.references.is_empty())
            }) {
                Self::retain(&mut self.archive, id, old, &mut write)?;
            }
        }
        for (id, new) in after {
            if self
                .current
                .get(id)
                .is_none_or(|old| old.content != new.content)
                || (new.references.is_empty() && !self.archive.entries.contains_key(id))
            {
                Self::retain(&mut self.archive, id, new, &mut write)?;
            }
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
            Self::retain(&mut self.archive, id, live, Self::store_block)?;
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
    pub(crate) fn plugin_presets(mut self) -> impl Iterator<Item = Value> {
        self.current.retain(|id, _| id.starts_with("plugin_state:"));
        self.archive
            .entries
            .retain(|id, _| id.starts_with("plugin_state:"));
        self.rows()
    }

    fn select_current(entries: &mut BTreeMap<String, Entry>, current: &Definitions<'_>) {
        for (id, live) in current {
            entries.entry(id.clone()).or_default().select(&live.content);
        }
    }

    pub(crate) fn rows(mut self) -> impl Iterator<Item = Value> {
        Self::select_current(&mut self.archive.entries, &self.current);
        self.archive.entries.into_iter().map(move |(id, entry)| {
            let live = self.current.remove(&id);
            Self::row(&id, &entry, live.as_ref())
        })
    }

    fn row(id: &str, entry: &Entry, live: Option<&Definition<'_>>) -> Value {
        let references = live.map_or(&[][..], |d| d.references.as_slice());
        let content = entry.head();
        let name = match content {
            Content::PluginState { state } => state.plugin.as_str(),
            _ => id.split_once(':').unwrap().1,
        };
        let versions: Vec<_> = entry.versions.iter().map(Content::version).collect();
        let version = versions.last().unwrap();
        let mut row = json!({"id":id,"kind":content.kind(),"name":name,"version":version,
                "versions":versions,
                "size_bytes":content.dependencies().map(Resource::len).sum::<usize>(),
                "protected":entry.protected,"unused":references.is_empty(),"users":references.len(),
                "references":references,"in_source":live.is_some()});
        match content {
            Content::PluginState { state } => {
                row["plugin_id"] = json!(state.plugin);
                row["state_version"] = json!(state.version);
                row["component_bytes"] = json!(state.component.len());
                row["controller_bytes"] = json!(state.controller.as_ref().map(Resource::len));
            }
            Content::Media { .. } => {
                row["recording"] = json!(entry.recording_version.as_ref() == Some(version));
                row["recording_version"] = json!(entry.recording_version);
                row["media_versions"] = Value::Array(
                    entry
                        .versions
                        .iter()
                        .zip(&versions)
                        .map(|(content, key)| {
                            let Content::Media { attributes, .. } = content else {
                                unreachable!()
                            };
                            let mut bounds = json!(
                                format::MediaBounds::retained(attributes)
                                    .expect("validated bounds")
                            );
                            bounds["version"] = json!(key);
                            bounds
                        })
                        .collect(),
                );
            }
            _ => {}
        }
        row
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
        let (_, name) = id
            .split_once(':')
            .ok_or_else(|| invalid("Invalid resource ID."))?;
        let read = |block| {
            String::from_utf8(self.archive.store.read(block)?)
                .map_err(|_| invalid("Invalid resource encoding."))
        };
        let text = match content {
            Content::Pattern { block, beats } => {
                let text = read(block)?;
                format::validate_pattern_block(&text, name, *beats).map_err(invalid)?;
                text
            }
            Content::Media { path, attributes } => {
                let mut row = format!("media {name} {}", edit::quoted(path));
                if !attributes.is_empty() {
                    row.push(' ');
                    row.push_str(attributes);
                }
                row.push('\n');
                row
            }
            Content::CurveSource { block } => {
                let text = read(block)?;
                // Even a correctly hashed blob must not inject another source,
                // a placement, or any other command. The parser checks values.
                if !text.ends_with('\n')
                    || text.lines().enumerate().any(|(i, row)| {
                        let mut tokens = words(row);
                        tokens.next()
                            != Some(if i == 0 {
                                "curve_source"
                            } else {
                                "curve_point"
                            })
                            || tokens.next() != Some(name)
                    })
                {
                    return Err(invalid("Expected one stored curve source and its points."));
                }
                text
            }
            Content::PluginState { .. } | Content::AraArchive { .. } => {
                return Err(invalid("Expected a source declaration."));
            }
        };
        Ok(Some(text))
    }

    /// An offline file may still be the original of a retained media version.
    pub(crate) fn media_paths(&self) -> impl Iterator<Item = &str> {
        self.current
            .values()
            .map(|d| &d.content)
            .chain(
                self.archive
                    .entries
                    .values()
                    .flat_map(|entry| &entry.versions),
            )
            .filter_map(|content| match content {
                Content::Media { path, .. } => Some(path.as_str()),
                _ => None,
            })
    }

    pub(crate) fn curve_source_ids(&self) -> impl Iterator<Item = &str> {
        self.archive
            .entries
            .keys()
            .chain(self.current.keys())
            .filter_map(|id| id.strip_prefix("curve_source:"))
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
    let mut archive = Manifest::open(path, project)?;
    // Backups store anchored references even for a movable source folder.
    archive.anchor_media(path)?;
    if verify_blobs {
        let live = ara_archive::references(path, project)?;
        let keys: BTreeSet<_> = archive
            .entries
            .values()
            .flat_map(|entry| &entry.versions)
            .flat_map(Content::dependencies)
            .chain(&live)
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
    let mut archive = Manifest::open(origin, &project)?;
    archive.anchor_media(origin)?;
    let mut output = Manifest::open(destination, &target)?;
    if output.original.is_some() {
        return Err(invalid("The destination already has a resource manifest."));
    }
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
    let mut archives = ara_archive::references(origin, &project)?;
    archives.extend(ara_archive::references(origin, &target)?);
    keys.extend(&archives);
    plugin_state::copy_blobs(keys, origin, destination)?;
    archive.verify()?;
    output.entries = std::mem::take(&mut archive.entries);
    output.save(|| archive.verify())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaved_source_rows_have_exact_offsets_and_only_owned_dependencies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pool.velto");
        let text = concat!(
            "velto 1\r\ntitle \"Sources\"\r\ntempo 120\r\nmeter 4/4\r\nbars 8\r\n",
            "curve_point rise b 2 1 linear // last\r\n",
            "media rise \"offline//take.mock\" 3.0 // keep\r\n",
            "curve_source rise 2.0 // source\r\n",
            "track t \"T\"\r\nend\r\n",
            "curve_point rise a 0 0 linear\r\nfinish"
        );
        let (project, states) = format::parse_with_states(text).unwrap();
        let rows = definitions(&path, &project, text, &states, false, None).unwrap();
        let curve = &rows["curve_source:rise"];
        let media = &rows["media:rise"];
        assert_eq!(curve.content.dependencies().count(), 1);
        assert_eq!(media.content.dependencies().count(), 0);
        let lines = |def: &Definition<'_>| {
            def.source_rows()
                .map(|(offset, row)| {
                    assert_eq!(&text[offset..offset + row.len()], row);
                    assert!(row.ends_with("\r\n"));
                    text[..offset].lines().count() + 1
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(lines(curve), [6, 8, 11]);
        assert_eq!(lines(media), [7]);
        let reformatted = text
            .replace("3.0", "3")
            .replace("2.0 // source", "2")
            .replace("\r\n", "\n");
        let (project, states) = format::parse_with_states(&reformatted).unwrap();
        let changed = definitions(&path, &project, &reformatted, &states, false, None).unwrap();
        for (id, row) in &rows {
            assert_eq!(row.content.version(), changed[id].content.version());
        }
    }
}

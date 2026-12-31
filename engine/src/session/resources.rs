//! Resource commands run on the control thread. The document and the
//! immutable streams stay authoritative for playback and adapter binding.
use super::{Change, Command, Outcome, Session, conflict, edit, format, invalid, io_error};
use crate::{
    api::{MediaAction, ResourceInstance},
    model::{Project, curves::CurveChange},
    plugin_state::Index,
    resource_pool::{Content, Pool},
};
use serde_json::{Value, json};
use std::{collections::HashSet, io};

#[path = "resources/purge.rs"]
mod purge;
pub(super) use purge::Preview;

fn pool_error(e: io::Error) -> (&'static str, String) {
    if e.kind() == io::ErrorKind::WouldBlock {
        conflict()
    } else {
        io_error(e)
    }
}

impl Session {
    /// A deletion in the same transaction must not free an ID for an
    /// unrelated import. Undo, redo and explicit reuse restore existing IDs.
    pub(super) fn check_source_ids<'a>(
        &self,
        commands: impl IntoIterator<Item = &'a Command>,
    ) -> Outcome<()> {
        let mut ids = HashSet::new();
        let mut reserve = |id: String| {
            if ids.insert(id) {
                Ok(())
            } else {
                Err(invalid("Use a fresh ID for each new resource."))
            }
        };
        for command in commands {
            match command {
                Command::EditMedia(e) if e.action == MediaAction::Add => {
                    reserve(format!("media:{}", e.id))?
                }
                Command::EditCurves { changes, .. } => {
                    for change in changes {
                        match change {
                            CurveChange::AddSource { source } => {
                                reserve(format!("curve_source:{}", source.id))?
                            }
                            CurveChange::Detach { source, .. }
                            | CurveChange::Bake { source, .. } => {
                                reserve(format!("curve_source:{source}"))?
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if !ids.is_empty() {
            self.verify_source()?;
            let pool = self.resource_pool()?;
            if ids.iter().any(|id| pool.resolve(id, None).is_some()) {
                return Err(invalid(
                    "Resource ID already exists. Use a fresh ID or reuse_resource.",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn list_resources(
        &self,
        filter: Option<Value>,
        offset: Option<usize>,
        limit: Option<usize>,
    ) -> Outcome<Value> {
        self.resource_page(filter, offset, limit, true)
    }

    pub(super) fn resource_page(
        &self,
        filter: Option<Value>,
        offset: Option<usize>,
        limit: Option<usize>,
        plugin_details: bool,
    ) -> Outcome<Value> {
        let mut page = self.query_rows(
            "resources",
            filter,
            None,
            offset.unwrap_or(0),
            limit.unwrap_or(100),
            plugin_details,
            Vec::new(),
        )?;
        let items = page.as_object_mut().unwrap().remove("items").unwrap();
        page["resources"] = items;
        page["project_id"] = json!(self.project()?.id);
        Ok(page)
    }

    pub(super) fn resource_pool(&self) -> Outcome<Pool<'_>> {
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        Pool::open(
            &self.path,
            self.project()?,
            &self.doc.source,
            &self.plugins.index,
        )
        .map_err(pool_error)
    }

    pub(super) fn retained_curve_ids(&self) -> Outcome<HashSet<String>> {
        Ok(self
            .resource_pool()?
            .curve_source_ids()
            .map(str::to_owned)
            .collect())
    }

    pub(super) fn pattern_ids(&self) -> Outcome<HashSet<String>> {
        Ok(self
            .resource_pool()?
            .pattern_ids()
            .map(str::to_owned)
            .collect())
    }

    pub(super) fn verify_resource_source(&self) -> io::Result<()> {
        self.verify_source()
            .map_err(|(_, message)| io::Error::new(io::ErrorKind::WouldBlock, message))
    }

    pub(super) fn preserve_resources(
        &self,
        next: Option<(&Project, &str, &Index)>,
        recording: Option<&str>,
        verify: impl Fn() -> io::Result<()>,
    ) -> Outcome<Option<String>> {
        let Some(previous) = &self.doc.project else {
            return Ok(None);
        };
        // A failed read retains valid text. A failed parse has already
        // archived the last valid text and must never become a resource.
        if self.doc.error.is_some() && format::parse(&self.doc.source).is_err() {
            return Ok(None);
        }
        Pool::open(&self.path, previous, &self.doc.source, &self.plugins.index)
            .and_then(|pool| pool.preserve(&self.path, previous, next, recording, verify))
            .map_err(pool_error)
    }

    pub(super) fn protect_resource(
        &mut self,
        revision: u64,
        id: &str,
        protected: bool,
    ) -> Outcome<()> {
        self.check(revision)?;
        self.verify_source()?;
        let pool = self.resource_pool()?;
        if pool.resolve(id, None).is_none() {
            return Err(invalid("Unknown resource ID."));
        }
        if !protected {
            self.check_pool_owner(self.project()?)?;
        }
        let changed = pool
            .protect(id, protected, || self.verify_resource_source())
            .map_err(pool_error)?;
        if changed {
            self.doc.revision += 1;
            self.package_dirty |= self.workspace.is_some();
            self.note_private_edit();
        }
        Ok(())
    }

    pub(super) fn reuse_resource(
        &mut self,
        revision: u64,
        id: &str,
        version: Option<&str>,
        track: Option<&str>,
        start: Option<f64>,
        instance: Option<ResourceInstance>,
    ) -> Outcome<()> {
        self.check(revision)?;
        self.verify_source()?;
        let pool = self.resource_pool()?;
        let resource = pool
            .resolve(id, version)
            .ok_or_else(|| invalid("Unknown resource ID or version."))?;
        match resource {
            Content::AraArchive { .. } => Err(invalid(
                "An ARA archive can only be restored with its media clip.",
            )),
            Content::Pattern { beats, .. } => {
                if instance.is_some() {
                    return Err(invalid("Use track and start for a pattern."));
                }
                let track = track.ok_or_else(|| invalid("Specify a track ID."))?;
                let beats = *beats;
                let block = pool.block(id, resource).map_err(pool_error)?;
                let name = id
                    .strip_prefix("pattern:")
                    .ok_or_else(|| invalid("Expected a pattern ID."))?;
                self.arrange(revision, |p, text| {
                    edit::place_pattern(
                        p,
                        text,
                        track,
                        start.unwrap_or(0.),
                        name,
                        block.as_deref().map(|block| (block, beats)),
                    )
                })
            }
            Content::Media { .. } => {
                if instance.is_some() || (start.is_some() && track.is_none()) {
                    return Err(invalid("Use only track and optional start to place media."));
                }
                let name = id.strip_prefix("media:").unwrap();
                let block = pool.block(id, resource).map_err(pool_error)?;
                self.arrange(revision, |p, source| {
                    let text = edit::restore_source(p, source, block.as_deref())?;
                    let Some(track) = track else { return Ok(text) };
                    let project = format::parse(&text.source)?;
                    let clip = serde_json::from_value(json!({"revision":revision,"action":"add",
                        "track":track,"media_id":name,"start":start}))
                    .map_err(|e| e.to_string())?;
                    edit::clip(&project, &text.source, clip, &HashSet::new())
                })
            }
            Content::CurveSource { .. } => {
                if track.is_some() || start.is_some() {
                    return Err(invalid("Set the curve position inside instance."));
                }
                let name = id.strip_prefix("curve_source:").unwrap();
                let placement = match instance {
                    None => None,
                    Some(ResourceInstance::Curve(i)) if i.source == name => Some(i),
                    _ => return Err(invalid("Specify a curve instance for the selected source.")),
                };
                let block = pool.block(id, resource).map_err(pool_error)?;
                self.arrange(revision, |p, source| {
                    let text = edit::restore_source(p, source, block.as_deref())?;
                    let Some(instance) = placement else {
                        return Ok(text);
                    };
                    let project = format::parse(&text.source)?;
                    edit::curves(
                        &project,
                        &text.source,
                        vec![CurveChange::AddInstance { instance }],
                    )
                })
            }
            Content::PluginState { state } => {
                let Some(ResourceInstance::Plugin(instance)) = instance else {
                    return Err(invalid("Specify a plugin instance ID."));
                };
                if track.is_some()
                    || start.is_some()
                    || !format::identifier(&instance)
                    || self.plugins.index.contains_key(&instance)
                    || self
                        .project()?
                        .plugin_devices()
                        .any(|(_, _, _, d)| d.instance_id == instance)
                {
                    return Err(invalid("Specify only a new plugin instance ID."));
                }
                let mut text = self.doc.source.clone();
                let offset = text
                    .split_inclusive('\n')
                    .take_while(|line| line.split("//").next().unwrap().trim() != "finish")
                    .map(str::len)
                    .sum();
                let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
                text.insert_str(
                    offset,
                    &format!("{}{newline}", state.declaration(&instance)),
                );
                self.save(
                    text,
                    Change::ReusePlugin {
                        instance,
                        reference: state.clone(),
                    },
                )
            }
        }
    }
}

#[cfg(test)]
#[path = "resources/tests.rs"]
mod tests;

//! Resource commands run on the control thread. The document and the
//! immutable streams stay authoritative for playback and adapter binding.
use super::{Change, Outcome, Session, conflict, edit, format, invalid, io_error};
use crate::{
    model::Project,
    plugin_state::Index,
    resource_pool::{Content, Pool},
};
use serde_json::{Value, json};
use std::{collections::HashSet, io};

fn pool_error(e: io::Error) -> (&'static str, String) {
    if e.kind() == io::ErrorKind::WouldBlock {
        conflict()
    } else {
        io_error(e)
    }
}

impl Session {
    pub(super) fn list_resources(
        &self,
        filter: Option<Value>,
        offset: Option<usize>,
        limit: Option<usize>,
    ) -> Outcome<Value> {
        let mut page = self.query(
            "resources",
            filter,
            None,
            offset.unwrap_or(0),
            limit.unwrap_or(100),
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
        verify: impl Fn() -> io::Result<()>,
    ) -> Outcome<()> {
        let Some(previous) = &self.doc.project else {
            return Ok(());
        };
        // A failed read retains valid text. A failed parse has already
        // archived the last valid text and must never become a resource.
        if self.doc.error.is_some() && format::parse(&self.doc.source).is_err() {
            return Ok(());
        }
        Pool::open(&self.path, previous, &self.doc.source, &self.plugins.index)
            .and_then(|pool| pool.preserve(&self.path, previous, next, verify))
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
        let changed = pool
            .protect(id, protected, || self.verify_resource_source())
            .map_err(pool_error)?;
        if changed {
            self.doc.revision += 1;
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
        instance: Option<String>,
    ) -> Outcome<()> {
        self.check(revision)?;
        self.verify_source()?;
        let pool = self.resource_pool()?;
        let resource = pool
            .resolve(id, version)
            .ok_or_else(|| invalid("Unknown resource ID or version."))?;
        match resource {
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
            Content::PluginState { state } => {
                let instance = instance.ok_or_else(|| invalid("Specify a plugin instance ID."))?;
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

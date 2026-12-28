//! A portable manifest keeps the same relative identity across folder moves.
//! Ordinary copies, templates and backups still freeze paths at the origin.
use super::*;

pub(super) fn relative(path: &str) -> bool {
    path.strip_prefix("Media/").is_some_and(|file| {
        !file.is_empty() && !file.contains(['/', '\\']) && file != "." && file != ".."
    })
}

impl Manifest {
    fn map_media(&mut self, map: impl Fn(&str) -> io::Result<String>) -> io::Result<()> {
        for entry in self.entries.values_mut() {
            // A take marker identifies a version by its path AND bounds. Relinking
            // must never move that marker to the currently selected version.
            let recording = entry.recording_version.take();
            for version in &mut entry.versions {
                if !matches!(version, Content::Media { .. }) {
                    continue;
                }
                let recorded = recording
                    .as_ref()
                    .is_some_and(|id| *id == version.version());
                if let Content::Media { path, .. } = version {
                    *path = map(path)?;
                }
                if recorded {
                    entry.recording_version = Some(version.version());
                }
            }
        }
        Ok(())
    }

    pub(super) fn anchor_media(&mut self, origin: &Path) -> io::Result<()> {
        if self.portable {
            self.map_media(|path| media::anchored(origin, path).map_err(invalid))?;
            self.portable = false;
        }
        Ok(())
    }
}

impl Pool<'_> {
    pub(crate) fn collect_resources(
        &self,
        origin: &Path,
        destination: &Path,
        target: &Project,
        map: impl Fn(&str) -> io::Result<String>,
    ) -> io::Result<()> {
        let mut output = Manifest::open(destination, target)?;
        if output.original.is_some() {
            return Err(invalid("The destination already has a resource manifest."));
        }
        output.portable = true;
        output.entries.clone_from(&self.archive.entries);
        // Live pattern and curve text is already in the project. Live media
        // must also be in the index so future edits retain relative versions.
        for (id, live) in &self.current {
            if matches!(live.content, Content::Media { .. }) {
                output
                    .entries
                    .entry(id.clone())
                    .or_default()
                    .select(&live.content);
            }
        }
        output.map_media(map)?;
        let retained = output.entries.values().flat_map(|entry| &entry.versions);
        let live_states = self
            .current
            .values()
            .map(|d| &d.content)
            .filter(|c| matches!(c, Content::PluginState { .. }));
        let keys = retained
            .chain(live_states)
            .flat_map(Content::dependencies)
            .collect();
        plugin_state::copy_blobs(keys, origin, destination)?;
        output.save(|| self.archive.verify())
    }
}

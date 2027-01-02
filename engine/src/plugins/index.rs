//! Windows file discovery snapshots. Only the independent, fingerprint-bound
//! scan cache supplies native results. Neither store conveys execution consent.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io::{self, Write},
    sync::mpsc::{self, Receiver, SyncSender},
};

pub(super) mod files;
mod record;
#[cfg(test)]
pub(super) mod tests;
use record::Record;

const VERSION: u32 = 1;
const MAX_BYTES: u64 = 32 * 1024 * 1024;
type Reference = (PluginFormat, String, String);

pub(super) struct Preview {
    receiver: Receiver<PluginCatalog>,
    pub(super) catalog: Option<PluginCatalog>,
}

impl Preview {
    pub(super) fn poll(&mut self) {
        if let Ok(view) = self.receiver.try_recv() {
            self.catalog = Some(view);
        }
    }
}

impl Manager {
    pub(super) fn restore_index(
        &mut self,
        settings: &SettingsStore,
        referenced: Vec<Reference>,
        desktop: bool,
    ) -> Result<Value, (&'static str, String)> {
        if self.busy()
            || self.catalog.discovered
            || self.catalog.error.is_some()
            || !self.catalog.modules.is_empty()
        {
            return Ok(self.list());
        }
        let roots = self.roots.clone();
        let selection = settings.plugin_folders().for_roots(&roots).cloned();
        let check = settings.plugin_folders().check_on_startup();
        let profile = settings.path().to_owned();
        let cache = Cache::for_settings(settings);
        let background = self.background.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        self.job = Some(
            thread::Builder::new()
                .name("plugin-restore".into())
                .spawn(move || {
                    let Some(_permit) = background.wait_for_discovery(|| false) else {
                        return (PluginCatalog::default(), false);
                    };
                    let scope =
                        Scope::new(&profile, roots, selection, desktop, default_search_paths);
                    (scope.restore(&cache, referenced, check, sender), false)
                })
                .map_err(|e| ("io", e.to_string()))?,
        );
        self.preview = Some(Preview {
            receiver,
            catalog: None,
        });
        Ok(self.list())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    scope: String,
    records: Vec<Record>,
}

pub(super) struct Scope {
    key: String,
    roots: Vec<Root>,
    defaults: HashSet<Root>,
}

impl Scope {
    pub(super) fn new(
        profile: &Path,
        launch: Vec<Root>,
        selection: Option<folders::Selection>,
        desktop: bool,
        defaults: impl FnOnce() -> Vec<Root>,
    ) -> Self {
        let mut roots = if launch.is_empty() {
            defaults()
        } else {
            launch.clone()
        };
        let inherited = roots.iter().cloned().collect::<HashSet<_>>();
        if let Some(selection) = selection {
            selection.apply(&mut roots, desktop);
        }
        // CLAP_PATH can contain a relative entry. Resolve it after matching
        // preference rows, before deriving the scope for this working directory.
        let mut defaults = HashSet::new();
        for root in &mut roots {
            if launch.is_empty() && inherited.contains(root) {
                if !root.0.is_absolute()
                    && let Ok(path) = std::path::absolute(&root.0)
                {
                    root.0 = path;
                }
                defaults.insert(root.clone());
            }
        }

        // Include the original launch scope, even if two selections leave the
        // same subset enabled. Missing default directories can appear later.
        let mut hash = Sha256::new_with_prefix(b"Velto.WindowsPluginIndex.v1\0");
        hash.update(profile.as_os_str().as_encoded_bytes());
        for list in [&launch, &roots] {
            hash.update([0]);
            for (path, format) in list {
                hash.update(format.key());
                hash.update([0]);
                hash.update(path.as_os_str().as_encoded_bytes());
                hash.update([0]);
            }
        }
        let key = format!("{:x}", hash.finalize());
        Self {
            key,
            roots,
            defaults,
        }
    }

    fn path(&self, cache: &Cache) -> PathBuf {
        cache.0.join(format!("catalog-{}.json", self.key))
    }

    fn load(&self, cache: &Cache) -> Option<Vec<Record>> {
        let file = files::read(&self.path(cache)).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > MAX_BYTES {
            return None;
        }
        let snapshot: Snapshot = serde_json::from_slice(&bytes).ok()?;
        if snapshot.version != VERSION
            || snapshot.scope != self.key
            || !record::valid_snapshot(&snapshot.records)
        {
            return None;
        }
        Some(snapshot.records)
    }

    fn save(&self, cache: &Cache, records: Vec<Record>) -> io::Result<()> {
        let data = serde_json::to_vec(&Snapshot {
            version: VERSION,
            scope: self.key.clone(),
            records,
        })?;
        if data.len() as u64 > MAX_BYTES {
            return Err(io::Error::other(
                "Plug-in catalog exceeds the cache size limit",
            ));
        }
        let _pins = files::cache_directory(&cache.0)?;
        let mut output = tempfile::NamedTempFile::new_in(&cache.0)?;
        output.write_all(&data)?;
        output.as_file().sync_all()?;
        output.persist(self.path(cache))?;
        Ok(())
    }

    fn restore(
        &self,
        cache: &Cache,
        referenced: Vec<Reference>,
        check: bool,
        preview: SyncSender<PluginCatalog>,
    ) -> PluginCatalog {
        let mut catalog = PluginCatalog {
            discovered: true,
            ..Default::default()
        };
        let Some(mut records) = self.load(cache) else {
            return if check {
                self.refresh(cache, Vec::new())
            } else {
                catalog
            };
        };
        let roots: Vec<_> = self
            .roots
            .iter()
            .filter_map(|(root, format)| {
                let canonical = files::root(root, &mut files::Pins::default()).ok()?;
                Some((canonical, *format))
            })
            .collect();
        let wanted: HashSet<_> = referenced
            .into_iter()
            .map(|(format, cid, hash)| (format.plugin_id(&cid), hash.to_ascii_lowercase()))
            .collect();
        let mut verify = Vec::new();
        let mut budget = 16_384;
        let mut parents = files::Pins::default();
        let saved_count = records.len();
        records.retain(|record| record.in_scope(&roots, &mut parents));
        // An inaccessible sibling must disappear from the live view. Only
        // a complete walk can confirm its removal from the saved index.
        let mut can_update = saved_count == records.len();
        drop(parents);
        let mut scans = files::Pins::default();
        for (index, record) in records.iter().enumerate() {
            let Some(module) = record.module(cache, &mut scans) else {
                continue;
            };
            if module.classes.len() > budget || catalog.modules.len() >= discovery::MAX_MODULES {
                catalog.error = Some("Plug-in catalog limit reached".into());
                return catalog;
            }
            budget -= module.classes.len();
            if !wanted.is_empty()
                && module.fingerprint.as_ref().is_some_and(|hash| {
                    module
                        .classes
                        .iter()
                        .any(|c| wanted.contains(&(module.format.plugin_id(&c.cid), hash.clone())))
                })
            {
                verify.push((index, catalog.modules.len()));
            }
            catalog.modules.push(module);
        }

        if check || !verify.is_empty() {
            let mut view = catalog.clone();
            view.busy = true;
            let _ = preview.send(view);
        }

        // Project pins take priority over the optional tree walk, including on
        // volumes where no reliable change stamp is available.
        let mut changed = false;
        for (index, slot) in verify.into_iter().rev() {
            let record = &mut records[index];
            let current = Record::inspect(Path::new(&record.path), record.format, None);
            can_update &= !current.unreadable();
            changed |= !record.same_image(&current);
            *record = current;
            budget += catalog.modules[slot].classes.len();
            if let Some(module) = record.module(cache, &mut scans) {
                if module.classes.len() > budget {
                    catalog.error = Some("Plug-in catalog class limit reached".into());
                    return catalog;
                }
                budget -= module.classes.len();
                catalog.modules[slot] = module;
            } else {
                catalog.modules.remove(slot);
            }
        }
        drop(scans);
        if check {
            return self.refresh(cache, records);
        }
        if changed && can_update {
            // A cache write failure must not invalidate the live results.
            let _ = self.save(cache, records);
        }
        catalog
    }

    pub(super) fn refresh(&self, cache: &Cache, previous: Vec<Record>) -> PluginCatalog {
        let roots: Vec<_> = self
            .roots
            .iter()
            .filter(|root| {
                if !self.defaults.contains(*root) {
                    return true;
                }
                // A default folder may legitimately not exist. Let the
                // walker report other failures and protect the last index.
                let metadata = files::parents(&root.0).and_then(|_pins| root.0.symlink_metadata());
                !matches!(metadata, Err(e) if e.kind() == io::ErrorKind::NotFound)
            })
            .cloned()
            .collect();
        let mut by_path: HashMap<_, _> = previous
            .into_iter()
            .map(|record| ((PathBuf::from(&record.path), record.format), record))
            .collect();
        let mut records = Vec::new();
        let mut scans = files::Pins::default();
        let (catalog, complete) = discovery::walk(&roots, |path, format| {
            let previous = by_path.remove(&(path.to_owned(), format));
            let record = Record::inspect(path, format, previous);
            let module = record.module(cache, &mut scans);
            records.push(record);
            module
        });
        if catalog.error.is_some() {
            return catalog;
        }
        if !complete || records.iter().any(Record::unreadable) {
            // A failed walk can hide a whole subtree. When the walk itself
            // succeeded, preserve only affected records so a broken package
            // cannot prevent healthy additions and removals from persisting.
            if let Some(saved) = self.load(cache) {
                if !complete {
                    return catalog;
                }
                let mut saved: HashMap<_, _> = saved
                    .into_iter()
                    .map(|record| ((record.path.clone(), record.format), record))
                    .collect();
                for record in records.iter_mut().filter(|record| record.unreadable()) {
                    if let Some(last) = saved.remove(&(record.path.clone(), record.format)) {
                        *record = last;
                    }
                }
                if !record::valid_snapshot(&records) {
                    return catalog;
                }
            } else if !matches!(files::read(&self.path(cache)), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                return catalog;
            }
        }
        let _ = self.save(cache, records);
        catalog
    }
}

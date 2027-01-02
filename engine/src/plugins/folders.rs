//! The engine owns the search list. Desktop choices narrow inherited roots,
//! but only the authenticated desktop can add a folder to a search.
use super::{Manager, PluginFormat, Requester, Root, SettingsStore, default_search_paths};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::path::{Component, Path, PathBuf};

const MAX_PATHS: usize = 256;
type Result<T> = std::result::Result<T, (&'static str, String)>;

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Folder {
    #[schemars(schema_with = "file_format_schema")]
    format: PluginFormat,
    path: String,
    enabled: bool,
}

fn file_format_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({"type":"string", "enum":["vst3","clap","vst2"]})
}

type Key = (String, PluginFormat);

fn key(path: &Path, format: PluginFormat) -> Key {
    let value = path.components().collect::<PathBuf>();
    #[cfg(target_os = "macos")]
    let value = value.to_string_lossy().into_owned();
    #[cfg(not(target_os = "macos"))]
    let value = value.to_string_lossy().to_lowercase();
    (value, format)
}

fn digest(value: impl Serialize) -> String {
    format!("{:x}", Sha256::digest(json!(value).to_string().as_bytes()))
}

fn launch_key(roots: &[Root]) -> String {
    let mut seen = HashSet::new();
    digest(
        roots
            .iter()
            .map(|(p, f)| key(p, *f))
            .filter(|k| seen.insert(k.clone()))
            .collect::<Vec<_>>(),
    )
}

fn valid_path(path: &Path) -> bool {
    let Some(s) = path.to_str() else { return false };
    if !path.is_absolute()
        || s.len() > 4096
        || s.chars().any(char::is_control)
        || path.components().any(|p| matches!(p, Component::ParentDir))
    {
        return false;
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
        || s[2..].contains(':')
    {
        return false;
    }
    true
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Preferences {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    check_on_startup: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    standard: Option<Selection>,
    // A special launch list must never silently become the ordinary search list.
    #[serde(skip_serializing_if = "Option::is_none")]
    launch: Option<(String, Selection)>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    scopes: BTreeMap<String, Selection>,
}

impl Preferences {
    pub(crate) fn is_empty(&self) -> bool {
        !self.check_on_startup
            && self.standard.is_none()
            && self.launch.is_none()
            && self.scopes.is_empty()
    }

    pub(crate) fn check_on_startup(&self) -> bool {
        self.check_on_startup
    }

    fn set_selection(&mut self, roots: &[Root], selection: Option<Selection>) {
        if roots.is_empty() {
            self.standard = selection;
            return;
        }
        if self
            .launch
            .as_ref()
            .is_some_and(|(id, _)| *id == digest(roots))
        {
            self.launch = None;
        }
        let id = launch_key(roots);
        if let Some(selection) = selection {
            self.scopes.insert(id, selection);
        } else {
            self.scopes.remove(&id);
        }
    }

    pub(super) fn for_roots(&self, roots: &[Root]) -> Option<&Selection> {
        if roots.is_empty() {
            self.standard.as_ref()
        } else {
            self.scopes.get(&launch_key(roots)).or_else(|| {
                self.launch
                    .as_ref()
                    .filter(|(id, _)| *id == digest(roots))
                    .map(|(_, rows)| rows)
            })
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Selection {
    // A materialized allow-list distinguishes explicit clearing from first run.
    enabled: Vec<Key>,
    custom: Vec<Folder>,
}

impl Selection {
    fn checked(rows: Vec<Folder>, base: &[Root]) -> Result<Self> {
        if rows.len() > MAX_PATHS {
            return Err(("invalid", "Use at most 256 plug-in folders.".into()));
        }
        let mut seen = HashSet::new();
        let mut enabled = Vec::new();
        let mut custom = Vec::new();
        for row in rows {
            if row.format.is_audio_unit() {
                return Err((
                    "invalid",
                    "Audio Units use the macOS registry, not search folders.".into(),
                ));
            }
            let path = Path::new(&row.path);
            let id = key(path, row.format);
            if !seen.insert(id.clone()) {
                return Err((
                    "invalid",
                    format!("Duplicate {} folder: {}", row.format.key(), row.path),
                ));
            }
            if base.iter().any(|(p, f)| key(p, *f) == id) {
                if row.enabled {
                    enabled.push(id);
                }
            } else if valid_path(path) && path.parent().is_some() {
                custom.push(row);
            } else {
                return Err((
                    "invalid",
                    format!("Choose an absolute local plug-in folder: {}", row.path),
                ));
            }
        }
        Ok(Self { enabled, custom })
    }

    pub(super) fn apply(&self, roots: &mut Vec<Root>, desktop: bool) {
        let mut seen = HashSet::new();
        roots.retain(|(path, format)| {
            let id = key(path, *format);
            seen.insert(id.clone()) && self.enabled.contains(&id)
        });
        if desktop {
            for row in self.custom.iter().take(MAX_PATHS) {
                let path = Path::new(&row.path);
                if row.enabled
                    && valid_path(path)
                    && path.parent().is_some()
                    && seen.insert(key(path, row.format))
                {
                    roots.push((path.into(), row.format));
                }
            }
        }
    }
}

impl Manager {
    fn path_rows(&self, settings: &SettingsStore) -> (Vec<Root>, Vec<Value>, String) {
        let (base, source) = if self.roots.is_empty() {
            (default_search_paths(), "default")
        } else {
            (self.roots.clone(), "launch")
        };
        let saved = settings.plugin_folders().for_roots(&self.roots);
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        for (path, format) in &base {
            let id = key(path, *format);
            let enabled = saved.is_none_or(|s| s.enabled.contains(&id));
            if seen.insert(id) {
                rows.push(json!({"path":path,"format":format,"source":source,"enabled":enabled}));
            }
        }
        if let Some(saved) = saved {
            for row in &saved.custom {
                if seen.insert(key(Path::new(&row.path), row.format)) {
                    rows.push(json!({"path":row.path,"format":row.format,"source":"custom","enabled":row.enabled}));
                }
            }
        }
        let version = if cfg!(all(windows, target_arch = "x86_64")) {
            digest((&rows, settings.plugin_folders().check_on_startup()))
        } else {
            digest(&rows)
        };
        (base, rows, version)
    }

    pub(crate) fn check_folder_version(
        &self,
        settings: &SettingsStore,
        version: &str,
    ) -> Result<()> {
        if self.path_rows(settings).2 != version {
            return Err((
                "conflict",
                "Plug-in folders changed. Refresh the list and try again.".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn desktop_list(&self, settings: &SettingsStore, include_preview: bool) -> Value {
        let (_, rows, version) = self.path_rows(settings);
        self.catalog_with_paths(settings, rows, version, include_preview)
    }

    fn catalog_with_paths(
        &self,
        settings: &SettingsStore,
        rows: Vec<Value>,
        version: String,
        include_preview: bool,
    ) -> Value {
        let mut catalog = self.list_for_poll(include_preview);
        if cfg!(all(windows, target_arch = "x86_64")) {
            catalog["check_on_startup"] = json!(settings.plugin_folders().check_on_startup());
        }
        catalog["search_paths"] = Value::Array(rows);
        catalog["audio_unit_registry"] =
            json!(cfg!(all(target_os = "macos", target_arch = "aarch64")) && self.roots.is_empty());
        catalog["paths_version"] = Value::String(version);
        catalog
    }

    pub(crate) fn set_paths(
        &mut self,
        settings: &mut SettingsStore,
        version: &str,
        paths: Vec<Folder>,
        reset: bool,
        discover: bool,
        check_on_startup: Option<bool>,
    ) -> Result<Value> {
        if check_on_startup.is_some() && !cfg!(all(windows, target_arch = "x86_64")) {
            return Err((
                "unsupported",
                "Startup plug-in checks require Windows x64.".into(),
            ));
        }
        if !super::SUPPORTED {
            return Err((
                "unsupported",
                "Plug-in discovery requires Windows x64 or macOS arm64.".into(),
            ));
        }
        if self.job.is_some() {
            return Err(("busy", "Wait for plug-in discovery to finish.".into()));
        }
        let (base, previous_rows, current) = self.path_rows(settings);
        if version != current {
            return Err((
                "conflict",
                "Plug-in folders changed. Refresh the list and try again.".into(),
            ));
        }
        if reset && !paths.is_empty() {
            return Err((
                "invalid",
                "Use an empty list to restore default plug-in folders.".into(),
            ));
        }
        // Toggling the preference must not freeze inherited defaults into an allow-list.
        let preference_only = check_on_startup.is_some()
            && !reset
            && paths.len() == previous_rows.len()
            && paths.iter().zip(&previous_rows).all(|(path, row)| {
                row["path"] == path.path.as_str()
                    && row["format"] == path.format.key()
                    && row["enabled"] == path.enabled
            });
        let selection = (!reset)
            .then(|| Selection::checked(paths, &base))
            .transpose()?;
        let mut prefs = settings.plugin_folders().clone();
        if let Some(check) = check_on_startup {
            prefs.check_on_startup = check;
        }
        if !preference_only {
            prefs.set_selection(&self.roots, selection);
        }
        settings
            .set_plugin_folders(prefs)
            .map_err(|e| ("settings", e))?;
        let (_, rows, version) = self.path_rows(settings);
        if rows != previous_rows {
            // Old scan targets may now be disabled. Keep their files for later searches.
            self.catalog = Default::default();
        }
        if discover {
            self.start(None, Requester::Desktop, settings)?;
        }
        Ok(self.catalog_with_paths(settings, rows, version, false))
    }
}

#[cfg(test)]
mod tests;

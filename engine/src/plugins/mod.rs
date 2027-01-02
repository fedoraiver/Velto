//! Native plug-in discovery is opt-in and independent of project, script and layout state.
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod clap;
#[cfg(any(
    all(test, target_pointer_width = "64"),
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod clap_ffi;
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod library;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod macos;
#[cfg(all(windows, target_arch = "x86_64"))]
mod native_ipc;
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod probe;
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod reaper;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use macos as platform;
mod device_diagnostics;
mod diagnostics;
mod discovery;
pub(crate) mod folders;
pub(crate) mod host;
#[cfg(all(windows, target_arch = "x86_64"))]
mod index;
pub(crate) mod trust;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
mod vst2_exports;
#[cfg(all(windows, target_arch = "x86_64"))]
mod windows;
pub(crate) use platform::default_search_paths;
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(crate) use probe::probe_child;
#[cfg(all(windows, target_arch = "x86_64"))]
use windows as platform;
pub(crate) const SUPPORTED: bool = cfg!(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
));

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
mod platform {
    use super::*;
    pub(super) fn confirm(_: Lang, _: Option<&PluginModule>) -> bool {
        false
    }
    pub(crate) fn default_search_paths() -> Vec<Root> {
        Vec::new()
    }
}
#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
mod probe {
    use super::*;
    pub(super) fn probe(_: &Path, _: &str, _: std::time::Duration, _: &Cancellation) -> Report {
        Err("Plug-in discovery requires Windows x64 or macOS arm64".into()).into()
    }
}

use crate::{i18n::Lang, settings::SettingsStore};
use diagnostics::{Cancellation, Report};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
};
use velto_protocol::plugins::{
    PluginCatalog, PluginClass, PluginDevice, PluginFormat, PluginModule, PluginSource,
};

const PROCESSOR: &str = "Audio Module Class";
const MAX_CLASSES: usize = 4096;

type Root = (PathBuf, PluginFormat);

fn valid(format: PluginFormat, class: &PluginClass) -> bool {
    format.valid_id(&class.cid)
        && !class.name.trim().is_empty()
        && class.name.len() <= 256
        && class.vendor.len() <= 256
}

#[derive(Debug, Serialize, Deserialize)]
struct Scan {
    classes: Vec<PluginClass>,
    discardable: bool,
}

// This is the on-disk record version, independent of the engine build and wire protocol.
const CACHE_VERSION: u32 = 1;
const MAX_CACHE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Cached {
    version: u32,
    format: PluginFormat,
    // SHA-256 of the canonical path, also used as the file name.
    module_id: String,
    fingerprint: String,
    #[serde(flatten)]
    report: Report,
}

impl Cached {
    fn read(file: File, module: &PluginModule) -> Option<Self> {
        let mut bytes = Vec::new();
        file.take(MAX_CACHE_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_CACHE_BYTES {
            return None;
        }
        if let Ok(entry) = serde_json::from_slice(&bytes) {
            return Some(entry);
        }

        // Unversioned records used the canonical path hash as their only key.
        // Discovery already checked the format-specific extension at that path.
        // Never retry a malformed or newer versioned record as a legacy scan.
        let mut legacy: Value = serde_json::from_slice(&bytes).ok()?;
        let fields = legacy.as_object_mut()?;
        if ["version", "format", "module_id"]
            .iter()
            .any(|key| fields.contains_key(*key))
        {
            return None;
        }
        fields.insert("version".into(), json!(CACHE_VERSION));
        fields.insert("format".into(), json!(module.format));
        fields.insert("module_id".into(), json!(module.id));
        if let Some(classes) = legacy.pointer_mut("/result/Ok/classes") {
            for class in classes.as_array_mut()? {
                class
                    .as_object_mut()?
                    .entry("role")
                    .or_insert(json!("unknown"));
            }
        }
        serde_json::from_value(legacy).ok()
    }
}

struct Cache(PathBuf);

impl Cache {
    fn for_settings(settings: &SettingsStore) -> Self {
        Self(settings.path().with_extension("vst3-cache-v1"))
    }

    fn apply(&self, module: &mut PluginModule) {
        #[cfg(all(windows, target_arch = "x86_64"))]
        self.apply_with(module, index::files::read);
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        self.apply_with(module, |path| File::open(path));
    }

    fn apply_with(
        &self,
        module: &mut PluginModule,
        open: impl FnOnce(&Path) -> std::io::Result<File>,
    ) {
        let Some(hash) = &module.fingerprint else {
            return;
        };
        let Ok(file) = open(&self.0.join(&module.id)) else {
            return;
        };
        let Some(entry) = Cached::read(file, module) else {
            return;
        };
        if entry.version != CACHE_VERSION
            || entry.format != module.format
            || entry.module_id != module.id
            || &entry.fingerprint != hash
        {
            return;
        }
        if entry.report.result.as_ref().is_ok_and(|s| s.discardable)
            || !entry.report.valid(module.format)
            || !matches_registration(module, &entry.report)
        {
            return;
        }
        install(module, entry.report, PluginSource::Cache);
    }

    fn save(&self, entry: &Cached) -> std::io::Result<()> {
        #[cfg(all(windows, target_arch = "x86_64"))]
        let _pins = index::files::cache_directory(&self.0)?;
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        std::fs::create_dir_all(&self.0)?;
        let path = self.0.join(&entry.module_id);
        if entry.report.result.as_ref().is_ok_and(|s| s.discardable) {
            return match std::fs::remove_file(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        serde_json::to_writer(&mut file, entry)?;
        file.persist(path)?;
        Ok(())
    }
}

fn matches_registration(module: &PluginModule, report: &Report) -> bool {
    if !module.format.is_audio_unit() {
        return true;
    }
    report.result.as_ref().map_or(true, |scan| {
        let [found] = scan.classes.as_slice() else {
            return false;
        };
        !scan.discardable
            && module.path == format!("/AudioComponents/{}/{}", module.format.key(), found.cid)
            && module.classes.first().is_some_and(|c| {
                c.cid == found.cid
                    && c.role == found.role
                    && c.name == found.name
                    && c.vendor == found.vendor
            })
    })
}

fn install(module: &mut PluginModule, report: Report, source: PluginSource) {
    let keep_metadata = module.format.is_audio_unit()
        || module.format == PluginFormat::Vst3
            && source == PluginSource::Factory
            && (module.source == PluginSource::ModuleInfo || module.error.is_some());
    module.source = source;
    module.scan = (source != PluginSource::File).then(|| report.diagnostic(module.format));
    match report.result {
        Ok(scan) => {
            module.classes = scan.classes;
            module.error = None;
        }
        Err(e) => {
            if !keep_metadata {
                module.classes = report.identity.into_iter().collect();
            }
            module.error = Some(e);
        }
    }
    if matches!(module.format, PluginFormat::Vst3 | PluginFormat::Vst2) {
        for c in &mut module.classes {
            c.cid.make_ascii_uppercase();
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Requester<'a> {
    Desktop,
    Client(&'a str),
}

#[derive(Default)]
pub(crate) struct Manager {
    background: crate::background::Scheduler,
    roots: Vec<Root>,
    catalog: PluginCatalog,
    default_folders_approved: bool,
    job: Option<JoinHandle<(PluginCatalog, bool)>>,
    #[cfg(all(windows, target_arch = "x86_64"))]
    preview: Option<index::Preview>,
    #[cfg(test)]
    mock_probe: Option<fn(&Path, &str) -> Result<Scan, String>>,
    active_scan: Option<ActiveScan>,
}

struct ActiveScan {
    owner: Option<u64>,
    id: String,
    cancel: Cancellation,
}

impl Manager {
    pub(crate) fn catalog(&self) -> &PluginCatalog {
        &self.catalog
    }

    pub(crate) fn with_background(background: crate::background::Scheduler) -> Self {
        Self {
            background,
            ..Self::default()
        }
    }

    pub(crate) fn busy(&self) -> bool {
        self.job.is_some()
    }

    #[cfg(test)]
    pub(crate) fn set_test_catalog(&mut self, catalog: PluginCatalog) {
        self.catalog = catalog;
    }

    pub(crate) fn network_role(&self, device: &PluginDevice, instrument: bool) -> bool {
        use velto_protocol::plugins::{PluginRole, ScanOutcome};
        if !device.format.can_add()
            || self.busy()
            || !self.catalog.discovered
            || self.catalog.error.is_some()
            || device.fingerprint.is_none()
        {
            return false;
        }
        let role = if instrument {
            PluginRole::Instrument
        } else {
            PluginRole::Effect
        };
        let matches_id = |id: &str| match device.format {
            PluginFormat::Clap => id == device.class_id,
            _ => id.eq_ignore_ascii_case(&device.class_id),
        };
        let mut found = false;
        for module in self
            .catalog
            .modules
            .iter()
            .filter(|m| m.format == device.format)
        {
            if module.duplicates.iter().any(|id| matches_id(id)) {
                return false;
            }
            for class in module.classes.iter().filter(|c| matches_id(&c.cid)) {
                if found
                    || module.needs_audio_unit_scan()
                    || module.error.is_some()
                    || module.fingerprint != device.fingerprint
                    || class.role != role
                    || !module
                        .scan
                        .is_some_and(|s| s.outcome == ScanOutcome::Success)
                {
                    return false;
                }
                found = true;
            }
        }
        found
    }

    pub(crate) fn device_comment(&self, device: &PluginDevice) -> Option<String> {
        if self.job.is_some() {
            return None;
        }
        self.catalog.device_comment(device)
    }

    /// Exclude a known incompatible pin from new placements. Missing files
    /// and unpinned offline placeholders remain editable as before.
    pub(crate) fn unsupported_vst2_layout(&self, cid: &str, hash: &str) -> bool {
        let mut unsupported = false;
        for module in &self.catalog.modules {
            if module.format != PluginFormat::Vst2
                || !module
                    .fingerprint
                    .as_ref()
                    .is_some_and(|f| f.eq_ignore_ascii_case(hash))
            {
                continue;
            }
            let matches = module
                .classes
                .iter()
                .any(|c| c.cid.eq_ignore_ascii_case(cid));
            if matches && module.error.is_none() {
                return false;
            }
            // Legacy failures have only a binary pin. VST2 shells cannot
            // pass this scanner, so the layout applies to the whole module.
            unsupported |= (matches || module.classes.is_empty())
                && module.scan.is_some_and(|s| {
                    s.outcome == velto_protocol::plugins::ScanOutcome::UnsupportedLayout
                });
        }
        unsupported
    }

    /// A catalog match verifies identity only. It never grants permission to bind.
    pub(crate) fn matches_processor(&self, id: &str, fingerprint: &str, cid: &str) -> bool {
        self.job.is_none()
            && self.catalog.error.is_none()
            && self.catalog.modules.iter().any(|m| {
                m.id == id
                    && m.format == PluginFormat::Vst3
                    && m.error.is_none()
                    && m.fingerprint.as_deref() == Some(fingerprint)
                    && m.classes
                        .iter()
                        .any(|class| class.cid.eq_ignore_ascii_case(cid))
            })
    }

    pub fn set_roots(&mut self, roots: Vec<Root>) {
        self.roots = roots;
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(crate) fn has_launch_roots(&self) -> bool {
        !self.roots.is_empty()
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(crate) fn startup(
        &mut self,
        settings: &SettingsStore,
        referenced: Vec<(PluginFormat, String, String)>,
    ) -> Result<Value, (&'static str, String)> {
        self.restore_index(settings, referenced, true)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(crate) fn restore_launch_folders(
        &mut self,
        settings: &SettingsStore,
        referenced: Vec<(PluginFormat, String, String)>,
    ) {
        if !self.roots.is_empty()
            && let Err((_, error)) = self.restore_index(settings, referenced, false)
        {
            self.catalog.error = Some(error);
        }
    }

    /// A headless launch authorizes only its explicit roots. Never prompt or
    /// include the desktop's custom folders when restoring this catalog.
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    pub(crate) fn restore_launch_folders(&mut self, settings: &SettingsStore) {
        if SUPPORTED
            && !self.roots.is_empty()
            && Cache::for_settings(settings).0.is_dir()
            && let Err((_, error)) = self.start(None, Requester::Client("startup"), settings)
        {
            self.catalog.error = Some(error);
        }
    }

    pub fn poll(&mut self) {
        #[cfg(all(windows, target_arch = "x86_64"))]
        if let Some(preview) = &mut self.preview {
            preview.poll();
        }
        if self.job.as_ref().is_some_and(|job| job.is_finished()) {
            #[cfg(all(windows, target_arch = "x86_64"))]
            {
                self.preview = None;
            }
            let cancelled = self
                .active_scan
                .take()
                .is_some_and(|scan| scan.cancel.requested());
            match self.job.take().unwrap().join() {
                Ok(_) if cancelled => (),
                Ok((catalog, approved_defaults)) => {
                    self.default_folders_approved |= approved_defaults;
                    self.catalog = catalog;
                }
                Err(_) => self.catalog.error = Some("Plug-in discovery worker failed".into()),
            }
        }
    }

    pub fn list(&self) -> Value {
        self.list_for_poll(false)
    }

    pub(crate) fn list_for_poll(&self, _include_preview: bool) -> Value {
        if self.job.is_some() {
            #[cfg(all(windows, target_arch = "x86_64"))]
            if _include_preview
                && let Some(view) = self.preview.as_ref().and_then(|p| p.catalog.as_ref())
            {
                return Self::list_catalog(view);
            }
            return json!(PluginCatalog {
                busy: true,
                discovered: self.catalog.discovered,
                ..Default::default()
            });
        }
        Self::list_catalog(&self.catalog)
    }

    fn list_catalog(catalog: &PluginCatalog) -> Value {
        // Keep originals intact so removing a winner restores the next copy.
        let mut view = catalog.clone();
        let mut seen = HashSet::new();
        for source in [
            PluginSource::Factory,
            PluginSource::Cache,
            PluginSource::ModuleInfo,
        ] {
            for module in view.modules.iter_mut().filter(|m| m.source == source) {
                module.classes.retain_mut(|class| {
                    if module.error.is_some() || seen.insert((module.format, class.cid.clone())) {
                        class.plugin_id = module.format.plugin_id(&class.cid);
                        true
                    } else {
                        module.duplicates.push(class.cid.clone());
                        false
                    }
                });
            }
        }
        json!(view)
    }

    pub fn start(
        &mut self,
        request: Option<(String, String)>,
        requester: Requester<'_>,
        settings: &SettingsStore,
    ) -> Result<Value, (&'static str, String)> {
        self.start_with(
            request,
            requester,
            settings,
            default_search_paths,
            platform::confirm,
        )
    }

    pub(crate) fn scan(
        &mut self,
        connection: u64,
        request: (String, String),
        requester: Requester<'_>,
        settings: &SettingsStore,
    ) -> Result<Value, (&'static str, String)> {
        let mut reply = self.start(Some(request), requester, settings)?;
        let active = self.active_scan.as_mut().expect("accepted native scan");
        active.owner = Some(connection);
        // Only the initiating reply includes this ID. A stale request must
        // never cancel a later scan, even of exactly the same binary.
        reply["scan_id"] = json!(active.id);
        Ok(reply)
    }

    pub(crate) fn cancel_scan(
        &self,
        connection: u64,
        id: &str,
    ) -> Result<Value, (&'static str, String)> {
        let Some(active) = self.active_scan.as_ref() else {
            return Ok(json!({"cancelled":false}));
        };
        if active.owner != Some(connection) {
            return Err((
                "denied",
                "Only the initiating connection can cancel a plug-in scan.".into(),
            ));
        }
        let cancelled = active.id == id && active.cancel.request();
        if cancelled {
            self.background.discovery_cancelled();
        }
        Ok(json!({"cancelled":cancelled}))
    }

    fn needs_confirmation(
        &self,
        requester: Requester<'_>,
        scan: bool,
    ) -> Result<bool, (&'static str, String)> {
        // The desktop authorizes only its own operation. A populated catalog
        // cannot stand in for the separate session-wide default folder prompt.
        if !scan && (!self.roots.is_empty() || self.default_folders_approved) {
            return Ok(false);
        }
        match requester {
            Requester::Desktop => Ok(false),
            Requester::Client("gui" | "cli") => Ok(true),
            Requester::Client(_) => Err((
                "denied",
                "Use the local plug-in manager to request permission".into(),
            )),
        }
    }

    fn start_with(
        &mut self,
        request: Option<(String, String)>,
        requester: Requester<'_>,
        settings: &SettingsStore,
        default_roots: impl FnOnce() -> Vec<Root> + Send + 'static,
        confirm: fn(Lang, Option<&PluginModule>) -> bool,
    ) -> Result<Value, (&'static str, String)> {
        if !SUPPORTED {
            return Err((
                "unsupported",
                "Plug-in discovery requires Windows x64 or macOS arm64".into(),
            ));
        }
        if self.job.is_some() {
            return Err(("busy", "A plug-in discovery job is already running".into()));
        }
        let consent = self.needs_confirmation(requester, request.is_some())?;
        let target = if let Some((id, hash)) = request {
            let index = self
                .catalog
                .modules
                .iter()
                .position(|m| m.id == id && m.fingerprint.as_ref() == Some(&hash))
                .ok_or_else(|| {
                    (
                        "invalid",
                        "Unknown or stale plug-in module. Discover again.".to_owned(),
                    )
                })?;
            if !self.catalog.modules[index].format.can_add() {
                return Err((
                    "unsupported",
                    "Audio Units require the macOS arm64 host.".into(),
                ));
            }
            Some((index, hash))
        } else {
            None
        };
        let roots = self.roots.clone();
        let selection = settings.plugin_folders().for_roots(&roots).cloned();
        let desktop = matches!(requester, Requester::Desktop);
        let mut catalog = if target.is_some() {
            self.catalog.clone()
        } else {
            PluginCatalog::default()
        };
        let cache = Cache::for_settings(settings);
        #[cfg(all(windows, target_arch = "x86_64"))]
        let profile = settings.path().to_owned();
        let lang = settings.language();
        #[cfg(test)]
        let mock_probe = self.mock_probe;
        let cancel = Cancellation::default();
        let active = target.as_ref().map(|_| ActiveScan {
            owner: None,
            id: format!("{:032x}", rand::random::<u128>()),
            cancel: cancel.clone(),
        });
        let background = self.background.clone();
        self.job = Some(
            thread::Builder::new()
                .name("plugin-discovery".into())
                .spawn(move || {
                    catalog.error = None;
                    let mut approved_defaults = false;
                    let selected = target.as_ref().map(|(index, _)| &catalog.modules[*index]);
                    if cancel.requested() {
                        return (catalog, false);
                    }
                    if consent && !confirm(lang, selected) {
                        catalog.error = Some("Local permission was not granted".into());
                        return (catalog, false);
                    }
                    let Some(_permit) = background.wait_for_discovery(|| cancel.requested()) else {
                        return (catalog, false);
                    };
                    if let Some((index, fingerprint)) = target {
                        let remaining = 16_384usize.saturating_sub(
                            catalog
                                .modules
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i != index)
                                .map(|(_, m)| m.classes.len())
                                .sum(),
                        );
                        let limit = diagnostics::deadline(&catalog.modules[index]);
                        catalog.error = scan_controlled(
                            &mut catalog.modules[index],
                            &cache,
                            fingerprint,
                            &cancel,
                            |path, hash| {
                                let native = || probe::probe(path, hash, limit, &cancel);
                                #[cfg(test)]
                                let mut report = mock_probe
                                    .map_or_else(native, |probe| probe(path, hash).into());
                                #[cfg(not(test))]
                                let mut report = native();
                                if report
                                    .result
                                    .as_ref()
                                    .map_or(usize::from(report.identity.is_some()), |s| {
                                        s.classes.len()
                                    })
                                    > remaining
                                {
                                    report.fail("Plug-in catalog class limit reached");
                                }
                                report
                            },
                        )
                        .err();
                    } else {
                        #[cfg(all(windows, target_arch = "x86_64"))]
                        {
                            let scope = index::Scope::new(
                                &profile,
                                roots,
                                selection,
                                desktop,
                                default_roots,
                            );
                            catalog = scope.refresh(&cache, Vec::new());
                        }
                        #[cfg(not(all(windows, target_arch = "x86_64")))]
                        {
                            let defaults = roots.is_empty();
                            let mut roots = if defaults { default_roots() } else { roots };
                            if defaults {
                                roots.retain(|(path, _)| path.symlink_metadata().is_ok());
                            }
                            if let Some(selection) = selection {
                                selection.apply(&mut roots, desktop);
                            }
                            catalog = discovery::discover(&roots, &cache);
                            #[cfg(all(target_os = "macos", target_arch = "aarch64", not(test)))]
                            if defaults && catalog.error.is_none() {
                                macos::registry::discover(&mut catalog, &cache);
                            }
                        }
                        approved_defaults = consent && catalog.discovered;
                    }
                    (catalog, approved_defaults)
                })
                .map_err(|e| ("io", e.to_string()))?,
        );
        self.active_scan = active;
        Ok(self.list())
    }
}

fn scan_controlled(
    module: &mut PluginModule,
    cache: &Cache,
    fingerprint: String,
    cancel: &Cancellation,
    probe: impl FnOnce(&Path, &str) -> Report,
) -> Result<(), String> {
    if cancel.requested() {
        return Ok(());
    }
    let path = Path::new(&module.path);
    let identity_matches = discovery::module_id(&module.path) == module.id
        && discovery::module_format(path) == Ok(module.format)
        && module.fingerprint.as_ref() == Some(&fingerprint);
    #[cfg(all(windows, target_arch = "x86_64"))]
    let pins = identity_matches
        .then(|| index::files::pin_module(path).ok())
        .flatten();
    #[cfg(all(windows, target_arch = "x86_64"))]
    let identity_matches = pins.is_some();
    let Some((_, _lock, current)) = identity_matches
        .then(|| discovery::open_binary(path).ok())
        .flatten()
        .filter(|(_, _, hash)| *hash == fingerprint)
    else {
        let error = "Module changed or is unavailable. Discover again.".to_owned();
        module.fingerprint = None;
        install(module, Err(error.clone()).into(), PluginSource::File);
        return Err(error);
    };
    if cancel.requested() {
        return Ok(());
    }
    let mut report = probe(path, &current);
    if !matches_registration(module, &report) {
        report.fail("Audio Unit scan returned the wrong registration");
    }
    if !cancel.commit() {
        return Ok(());
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    if _lock.check(path).is_err() {
        let error = "Module changed during scan. Discover again.".to_owned();
        module.fingerprint = None;
        install(module, Err(error.clone()).into(), PluginSource::File);
        return Err(error);
    }
    let entry = Cached {
        version: CACHE_VERSION,
        format: module.format,
        module_id: module.id.clone(),
        report,
        fingerprint,
    };
    let saved = cache.save(&entry);
    install(module, entry.report, PluginSource::Factory);
    saved.map_err(|e| format!("Cannot save plug-in cache: {e}"))
}

#[cfg(test)]
mod tests;

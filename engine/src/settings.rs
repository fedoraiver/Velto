//! Preferences are local to the installation and never enter project history.
mod cleanup;

use crate::model::devices::AudioSettings;
use crate::model::midi_ports::RememberedInput;
use crate::model::retrospective::Settings as RetrospectiveSettings;
use crate::{
    i18n::Lang,
    model::{BackupSettings, keyboard::presets::Presets},
    reload::{self, Watcher},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub use velto_local::default_settings_path as default_path;

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    language: Lang,
    // Keep hardware preferences out of the client-writable desktop object.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    midi_inputs: Vec<RememberedInput>,
    #[serde(default)]
    retrospective_midi: RetrospectiveSettings,
    #[serde(
        default,
        skip_serializing_if = "crate::plugins::folders::Preferences::is_empty"
    )]
    plugin_folders: crate::plugins::folders::Preferences,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uvr6_path: Option<String>,
    // Distinguish the last materialized list from a manual edit to desktop.keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    keymap_snapshot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mouse_snapshot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    audio: Option<AudioSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backups: Option<BackupSettings>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

fn keymap_snapshot(keys: &Value) -> String {
    format!("{:x}", Sha256::digest(keys.to_string().as_bytes()))
}

// Explicit lists, including removals, take precedence over preset defaults.
pub(crate) fn capture_desktop_mouse(
    maps: &mut Presets,
    desktop: &Value,
    snapshot: Option<&String>,
) -> Result<(), String> {
    if let Some(rows) = desktop.get("mouse_bindings") {
        if rows.as_array().is_some_and(Vec::is_empty)
            || snapshot.is_none_or(|s| *s != keymap_snapshot(rows))
        {
            let bindings = serde_json::from_value(rows.clone())
                .map_err(|e| format!("Invalid mouse bindings: {e}"))?;
            maps.capture_mouse(&bindings)?;
        }
    }
    Ok(())
}

struct Decoded {
    settings: Settings,
    raw: Value,
    cleaned: bool,
    needs_desktop: bool,
}

fn decode(text: &str) -> Result<Decoded, String> {
    let reader = velto_protocol::settings::Reader::default();
    let mut raw = cleanup::parse(text)?;
    let needs_desktop = match raw.get_mut("desktop") {
        Some(desktop) => cleanup::desktop(&reader, desktop)?,
        None => false,
    };
    let mut settings: Settings = reader.read(&mut raw).map_err(|e| {
        let reason = "Settings must be a JSON object with language set to 'en' or 'zh'";
        format!("{reason} ({e})")
    })?;
    if let Some(audio) = &settings.audio {
        audio.validate()?;
    }
    settings.retrospective_midi.validate()?;
    settings.backups.unwrap_or_default().validate()?;
    if let Some(recent) = settings.other.get("recent") {
        Vec::<String>::deserialize(recent).map_err(|e| format!("Invalid recent paths: {e}"))?;
    }
    if let Some(desktop) = settings.other.get_mut("desktop") {
        check_desktop(desktop)?;
        let maps: Option<Presets> = desktop
            .get("keymaps")
            .map(|maps| serde_json::from_value(maps.clone()))
            .transpose()
            .map_err(|e| format!("Invalid keymaps: {e}"))?;
        // Older desktop lists may predate both the preset library and the
        // snapshot. Change only the condition of an untouched factory row.
        if settings.mouse_snapshot.is_none()
            && let Some(rows) = desktop.get("mouse_bindings")
        {
            let mut bindings: crate::model::keyboard::actions::Keymap =
                serde_json::from_value(rows.clone())
                    .map_err(|e| format!("Invalid mouse bindings: {e}"))?;
            if let Some(i) = maps
                .as_ref()
                .unwrap_or(&Presets::default())
                .upgrade_ruler_binding(&mut bindings)
            {
                desktop["mouse_bindings"][i]["when"] = json!(bindings[i].when);
            }
        }
        if let Some(mut maps) = maps {
            maps.validate()?;
            // Re-evaluate unmodified defaults on upgrade. Explicitly empty
            // lists and external edits always take precedence over defaults.
            if let Some(keys) = desktop.get("keys")
                && (keys.as_array().is_some_and(Vec::is_empty)
                    || settings.keymap_snapshot.as_ref() != Some(&keymap_snapshot(keys)))
            {
                let rows = serde_json::from_value(keys.clone())
                    .map_err(|e| format!("Invalid desktop.keys: {e}"))?;
                maps.capture(&rows)?;
            }
            capture_desktop_mouse(&mut maps, desktop, settings.mouse_snapshot.as_ref())?;
            desktop["keymaps"] = json!(maps);
            desktop["keys"] = json!(maps.current()?);
            desktop["mouse_bindings"] = json!(maps.current_mouse()?);
            settings.keymap_snapshot = Some(keymap_snapshot(&desktop["keys"]));
            settings.mouse_snapshot = Some(keymap_snapshot(&desktop["mouse_bindings"]));
        }
        if reader.changed() && !needs_desktop {
            cleanup::validate_bindings(desktop)?;
        }
    }
    Ok(Decoded {
        settings,
        raw,
        cleaned: reader.changed(),
        needs_desktop,
    })
}

fn check_desktop(desktop: &Value) -> Result<(), String> {
    if let Some(policy) = desktop.get("history") {
        let Some(fields) = policy.as_object() else {
            return Err("Expected workspace history settings.".into());
        };
        for (key, value) in fields {
            match key.as_str() {
                "runtime_steps" | "runtime_bytes" | "persisted_steps" | "persisted_bytes"
                | "git_commits" | "git_bytes"
                    if value.is_null() || value.is_u64() => {}
                "storage"
                    if matches!(
                        value.as_str(),
                        Some("local" | "custom" | "adjacent" | "package")
                    ) => {}
                "directory"
                    if value
                        .as_str()
                        .is_some_and(|s| !s.contains('\0') && Path::new(s).is_absolute()) => {}
                _ => return Err(format!("Invalid workspace history setting {key}.")),
            }
        }
        if (policy["storage"] == "custom") != fields.contains_key("directory") {
            return Err("Custom workspace storage requires an absolute local directory.".into());
        }
    }
    if let Some(value) = desktop.get("piano_key_presets") {
        use crate::model::key_map::{Presets, validate_presets};
        let presets: Presets = serde_json::from_value(value.clone())
            .map_err(|e| format!("Invalid piano key presets: {e}"))?;
        validate_presets(&presets)?;
    }
    if let Some(value) = desktop.get("zoom_bindings") {
        use crate::model::keyboard::{actions::Keymap, zoom};
        let mut rows: Keymap = serde_json::from_value(value.clone())
            .map_err(|e| format!("Invalid zoom bindings: {e}"))?;
        zoom::validate(&mut rows)?;
    }
    if let Some(value) = desktop.get("mouse_bindings") {
        use crate::model::keyboard::{actions::Keymap, identify};
        let mut bindings: Keymap = serde_json::from_value(value.clone())
            .map_err(|e| format!("Invalid mouse bindings: {e}"))?;
        identify(&mut bindings)?;
    }
    if let Some(value) = desktop.get("midi_bindings") {
        use crate::model::midi_learn::{Mapping, validate};
        let bindings: Vec<Mapping> = serde_json::from_value(value.clone())
            .map_err(|e| format!("Invalid MIDI bindings: {e}"))?;
        validate(&bindings)?;
    }
    Ok(())
}

fn encode(settings: &impl Serialize) -> Result<String, String> {
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())? + "\n";
    if text.len() > 4 * 1024 * 1024 {
        return Err("Settings file exceeds 4 MiB".into());
    }
    Ok(text)
}

fn stage(path: &Path, text: &str) -> io::Result<NamedTempFile> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

fn check_extension(path: &Path) -> Result<(), String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        return Err("Settings require a .json file".into());
    }
    Ok(())
}

fn initialize(path: &Path) -> Result<(), String> {
    check_extension(path)?;
    if path.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let temp = stage(path, &encode(&Settings::default())?).map_err(|e| e.to_string())?;
    match temp.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.error.to_string()),
    }
}

fn read(path: &Path) -> Result<String, String> {
    check_extension(path)?;
    reload::read_text(path, String::new()).map_err(|_| {
        "Cannot read settings. Check the path, permissions and UTF-8 encoding (4 MiB limit)."
            .to_owned()
    })
}

pub struct SettingsStore {
    path: PathBuf,
    watcher: Watcher,
    current: Settings,
    source: Option<String>,
    version: Option<String>,
    error: Option<String>,
    cleanup_pending: bool,
    desktop_id: std::sync::OnceLock<u64>,
}

impl SettingsStore {
    /// A remote draft needs the project inbox namespace, never desktop preferences.
    pub(crate) fn passive(path: PathBuf) -> Self {
        Self {
            path,
            watcher: Watcher::passive(),
            current: Settings::default(),
            desktop_id: Default::default(),
            source: None,
            version: None,
            error: None,
            cleanup_pending: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn load_passive(path: PathBuf) -> Self {
        let mut settings = Self::passive(path);
        settings.load(read(&settings.path));
        settings
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn open(path: PathBuf) -> Self {
        let path = std::path::absolute(&path).unwrap_or(path);
        let initial = initialize(&path).and_then(|_| read(&path));
        let mut store = Self {
            watcher: Watcher::start(path.clone()),
            path,
            current: Settings::default(),
            desktop_id: Default::default(),
            source: None,
            version: None,
            error: None,
            cleanup_pending: false,
        };
        store.load(initial);
        store
    }

    fn load(&mut self, update: Result<String, String>) {
        self.desktop_id.take();
        self.cleanup_pending = false;
        match update.and_then(|mut text| {
            let decoded = decode(&text)?;
            if decoded.cleaned && !decoded.needs_desktop {
                let cleaned = encode(&decoded.raw)?;
                self.replace(&text, &cleaned)?;
                text = cleaned;
            }
            self.cleanup_pending = decoded.cleaned && decoded.needs_desktop;
            Ok((text, decoded.settings))
        }) {
            Ok((text, settings)) => self.accept(text, settings),
            Err(error) => {
                self.source = None;
                self.version = None;
                self.error = Some(error);
            }
        }
    }

    pub fn poll(&mut self) {
        let Some(update) = self.watcher.poll() else {
            return;
        };
        if check_extension(&self.path).is_err() {
            return;
        }
        let disk = read(&self.path);
        if update.as_ref().ok() != disk.as_ref().ok() {
            self.watcher.reset();
        } else {
            self.load(disk);
        }
    }

    pub fn language(&self) -> Lang {
        self.current.language
    }

    pub fn desktop(&self) -> Option<&Value> {
        self.current.other.get("desktop")
    }

    #[cfg(test)]
    pub(crate) fn separation_fixture(path: PathBuf) -> Self {
        let mut store = Self::passive(path);
        let text = json!({"language":"en","uvr6_path":"UVR6","retained":[7]}).to_string();
        fs::write(&store.path, &text).unwrap();
        store.load(Ok(text));
        store
    }

    pub(crate) fn uvr6_path(&self) -> Option<&str> {
        self.source.as_ref()?;
        self.current.uvr6_path.as_deref()
    }

    pub(crate) fn set_uvr6_path(&mut self, path: String) -> Result<(), String> {
        let disk = read(&self.path)?;
        if self.source.as_ref() != Some(&disk) {
            return Err(CONFLICT.into());
        }
        // Keep pending desktop cleanup and every unrelated sparse field untouched.
        let mut raw = cleanup::parse(&disk)?;
        raw["uvr6_path"] = Value::String(path);
        let text = encode(&raw)?;
        let decoded = decode(&text)?;
        if disk != text {
            self.replace(&disk, &text)?;
            self.accept(text, decoded.settings);
        }
        Ok(())
    }

    pub(crate) fn plugin_folders(&self) -> &crate::plugins::folders::Preferences {
        &self.current.plugin_folders
    }

    // A watcher notification can arrive after the desktop requests startup.
    // Never use retained preferences after a failed load or a concurrent edit.
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(crate) fn check_plugin_startup(&self) -> Result<(), String> {
        if self.source.as_ref() != Some(&read(&self.path)?) {
            return Err(CONFLICT.into());
        }
        Ok(())
    }

    pub(crate) fn set_plugin_folders(
        &mut self,
        folders: crate::plugins::folders::Preferences,
    ) -> Result<(), String> {
        self.save(None, None, None, None, None, Some(folders), None, None)
    }

    pub(crate) fn retrospective_midi(&self) -> RetrospectiveSettings {
        let mut settings = self.current.retrospective_midi;
        if self.error.is_some() {
            settings.enabled = false;
        }
        settings
    }

    pub(crate) fn set_retrospective_midi(
        &mut self,
        settings: RetrospectiveSettings,
    ) -> Result<(), String> {
        settings.validate()?;
        self.save(None, None, None, None, None, None, None, Some(settings))
    }

    pub(crate) fn midi_inputs(&self) -> &[RememberedInput] {
        &self.current.midi_inputs
    }

    pub(crate) fn remember_input(&mut self, input: RememberedInput) -> Result<(), String> {
        let mut rows = self.current.midi_inputs.clone();
        rows.retain(|row| row.name != input.name);
        if rows.len() >= 128 {
            return Err("At most 128 MIDI input preferences can be saved.".into());
        }
        rows.push(input);
        self.save(None, None, None, None, None, None, Some(rows), None)
    }

    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    pub fn check_version(&self, expected: &str) -> Result<(), String> {
        if self.version() != Some(expected) {
            return Err("Settings changed. Read the latest settings_version and retry.".into());
        }
        Ok(())
    }

    pub fn desktop_id(&self) -> Option<u64> {
        self.source.as_ref()?;
        Some(*self.desktop_id.get_or_init(|| {
            crate::model::keyboard::editor::settings_id(self.desktop().unwrap_or(&Value::Null))
        }))
    }

    pub fn audio(&self) -> Option<&AudioSettings> {
        self.current.audio.as_ref()
    }
    pub fn backups(&self) -> Option<BackupSettings> {
        self.source
            .as_ref()
            .map(|_| self.current.backups.unwrap_or_default())
    }

    pub fn describe(&self) -> Value {
        let mut public = json!({"language":self.current.language});
        if let Some(audio) = self.audio() {
            public["audio"] = json!(audio);
        }
        if let Some(backups) = self.current.backups {
            public["backups"] = json!(backups);
        }
        for key in ["desktop", "recent"] {
            if let Some(v) = self.current.other.get(key) {
                public[key] = v.clone();
            }
        }
        let mut result = json!({
            "settings": public,
            "settings_version": self.version,
            "settings_file": self.path.to_string_lossy(),
            "settings_error": self.error,
        });
        if self.cleanup_pending {
            result["settings_cleanup_pending"] = json!(true);
        }
        result
    }

    #[cfg(test)]
    fn set_language(&mut self, language: Lang) -> Result<(), String> {
        self.update(Some(language), None, None, None)
    }
    pub fn update(
        &mut self,
        language: Option<Lang>,
        desktop: Option<Value>,
        backups: Option<BackupSettings>,
        paths: Option<[String; 2]>,
    ) -> Result<(), String> {
        self.save(language, desktop, backups, paths, None, None, None, None)
    }

    pub fn configure_audio(&mut self, settings: AudioSettings) -> Result<(), String> {
        settings.validate()?;
        self.save(None, None, None, None, Some(settings), None, None, None)
    }

    fn save(
        &mut self,
        language: Option<Lang>,
        desktop: Option<Value>,
        backups: Option<BackupSettings>,
        paths: Option<[String; 2]>,
        audio: Option<AudioSettings>,
        plugin_folders: Option<crate::plugins::folders::Preferences>,
        midi_inputs: Option<Vec<RememberedInput>>,
        retrospective_midi: Option<RetrospectiveSettings>,
    ) -> Result<(), String> {
        let disk = read(&self.path)?;
        let Decoded {
            mut settings,
            mut raw,
            ..
        } = decode(&disk)?;
        if self.source.as_ref() != Some(&disk) {
            return Err(CONFLICT.into());
        }
        // An unrelated save must not commit cleanup that still needs the
        // desktop's validation, even if it updates the same file version.
        let pending = self.cleanup_pending && desktop.is_none();
        if pending {
            raw = cleanup::parse(&disk)?;
        }
        let writes = [
            ("language", language.is_some()),
            ("plugin_folders", plugin_folders.is_some()),
            ("midi_inputs", midi_inputs.is_some()),
            ("retrospective_midi", retrospective_midi.is_some()),
            ("audio", audio.is_some()),
            ("backups", backups.is_some()),
            ("recent", paths.is_some()),
            ("desktop", desktop.is_some()),
            ("keymap_snapshot", desktop.is_some()),
            ("mouse_snapshot", desktop.is_some()),
        ];
        if let Some(language) = language {
            settings.language = language;
        }
        if let Some(folders) = plugin_folders {
            settings.plugin_folders = folders;
        }
        if let Some(recall) = retrospective_midi {
            settings.retrospective_midi = recall;
        }
        if let Some(inputs) = midi_inputs {
            settings.midi_inputs = inputs;
        }
        if let Some(audio) = audio {
            settings.audio = Some(audio);
        }
        if let Some(backups) = backups {
            backups.validate()?;
            settings.backups = Some(backups);
        }
        if let Some(desktop) = desktop {
            if !desktop.is_object() {
                return Err("Expected a desktop settings object".into());
            }
            check_desktop(&desktop)?;
            settings.keymap_snapshot = desktop
                .get("keymaps")
                .map(|_| keymap_snapshot(&desktop["keys"]));
            settings.mouse_snapshot = desktop
                .get("keymaps")
                .map(|_| keymap_snapshot(&desktop["mouse_bindings"]));
            settings.other.insert("desktop".into(), desktop);
        }
        if let Some(paths) = paths {
            let mut recent: Vec<String> =
                serde_json::from_value(settings.other.remove("recent").unwrap_or_default())
                    .unwrap_or_default();
            for path in paths {
                recent.retain(|p| p != &path);
                recent.insert(0, path);
            }
            recent.truncate(10);
            settings.other.insert("recent".into(), json!(recent));
        }
        // Preserve sparse values in all untouched sections. Omitted optional
        // fields in a section being replaced represent explicit removals.
        let mut updated = serde_json::to_value(&settings).map_err(|e| e.to_string())?;
        let fields = raw.as_object_mut().ok_or("Expected a settings object")?;
        for (key, write) in writes {
            if !write {
                continue;
            }
            if let Some(value) = updated.get_mut(key) {
                fields.insert(key.to_owned(), value.take());
            } else {
                fields.remove(key);
            }
        }
        let text = encode(&raw)?;
        if disk == text {
            return Ok(());
        }
        let still_pending = pending && decode(&text)?.cleaned;
        self.replace(&disk, &text)?;
        self.cleanup_pending = still_pending;
        self.accept(text, settings);
        Ok(())
    }

    fn replace(&self, disk: &str, text: &str) -> Result<(), String> {
        let temp = stage(&self.path, text).map_err(|e| e.to_string())?;
        crate::reload::replace(
            temp,
            &self.path,
            || {
                if read(&self.path)? != disk {
                    return Err(CONFLICT.to_owned());
                }
                Ok(())
            },
            |e| e.to_string(),
        )?;
        self.watcher.saved(text);
        Ok(())
    }

    fn accept(&mut self, text: String, settings: Settings) {
        self.desktop_id.take();
        self.current = settings;
        self.version = Some(format!("{:x}", Sha256::digest(text.as_bytes())));
        self.source = Some(text);
        self.error = None;
    }
}

const CONFLICT: &str = "Settings changed on disk. Reload them and try again.";

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for(store: &mut SettingsStore, ready: impl Fn(&SettingsStore) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            store.poll();
            if ready(store) {
                return;
            }
            assert!(Instant::now() < deadline, "{}", store.describe());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn creates_defaults_and_reopens_saved_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app/settings.json");
        let mut store = SettingsStore::open(path.clone());
        assert_eq!(store.describe()["settings"], json!({"language":"en"}));
        assert!(store.describe()["settings_error"].is_null());
        assert!(Path::new(store.describe()["settings_file"].as_str().unwrap()).is_absolute());
        assert_eq!(
            serde_json::from_str::<Value>(&read(&path).unwrap()).unwrap(),
            json!({"language":"en"})
        );
        store.set_language(Lang::Zh).unwrap();
        drop(store);
        assert!(SettingsStore::open(path).language() == Lang::Zh);
    }

    #[test]
    fn ruler_binding_upgrade_respects_snapshots_manual_edits_and_removals() {
        let old = json!({"id":"arrangement-ruler","key":"double_left",
            "command":"velto.reset_loop_range","when":"mouseTarget == arrangement_ruler"});
        let mut rebound = old.clone();
        rebound["key"] = json!("shift+right");
        let load = |rows: Value, maps: bool, snapshot: Option<String>| {
            let mut data = json!({"language":"en","desktop":{"mouse_bindings":rows}});
            if maps {
                data["desktop"]["keymaps"] = json!(Presets::default());
            }
            if let Some(snapshot) = snapshot {
                data["mouse_snapshot"] = json!(snapshot);
            }
            decode(&data.to_string()).unwrap().settings.other["desktop"]["mouse_bindings"].clone()
        };
        let rows = json!([old]);
        for maps in [false, true] {
            let upgraded = load(rows.clone(), maps, None);
            assert_eq!(upgraded.as_array().unwrap().len(), 1);
            assert_eq!(upgraded[0]["when"], "mouseTarget == arrangement_loop_band");
            assert_eq!(load(json!([]), maps, None), json!([]));
            let custom = load(json!([rebound]), maps, None);
            assert_eq!(custom[0]["key"], "shift+right");
            assert_eq!(custom[0]["when"], "mouseTarget == arrangement_ruler");
        }
        let snapshot = keymap_snapshot(&rows);
        let fresh = load(rows, true, Some(snapshot.clone()));
        assert_eq!(fresh, json!(crate::model::mouse::defaults()));
        let edited = load(json!([rebound]), true, Some(snapshot.clone()));
        assert_eq!(edited[0]["key"], "shift+right");
        assert_eq!(edited[0]["when"], "mouseTarget == arrangement_ruler");
        assert_eq!(load(json!([]), true, Some(snapshot)), json!([]));
    }

    #[test]
    fn restarting_preserves_custom_and_empty_keyboard_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for desktop in [
            json!({"keys":[{"id":"hold","key":"ctrl+k ctrl+m","command":"layer.activate",
                "when":"!textInputFocus","trigger":"hold","args":{"layer":"stage"}}],
                "layers":[{"id":"stage","bindings":[]}]}),
            json!({"keys":[],"layers":[]}),
            json!({"mouse_bindings":[{"id":"open","key":"alt+double_left",
                "command":"clip.open_piano","when":"mouseTarget == midi_clip"}]}),
            json!({"mouse_bindings":[]}),
        ] {
            let mut store = SettingsStore::open(path.clone());
            store
                .update(None, Some(desktop.clone()), None, None)
                .unwrap();
            drop(store);
            let mut restored = SettingsStore::open(path.clone());
            assert_eq!(restored.desktop(), Some(&desktop));
            restored.set_language(Lang::Zh).unwrap();
            drop(restored);
            assert_eq!(SettingsStore::open(path.clone()).desktop(), Some(&desktop));
        }
    }

    #[test]
    fn invalid_startup_does_not_overwrite_the_original_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let original = r#"{"language":"unsupported"}"#;
        fs::write(&path, original).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert!(store.language() == Lang::En);
        assert!(store.describe()["settings_error"].is_string());
        assert!(store.set_language(Lang::Zh).is_err());
        assert_eq!(read(&path).unwrap(), original);
    }

    #[test]
    fn settings_cleanup_preserves_sparse_values_and_reopens_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut raw = json!({
            "language":"zh", "editor":{"custom":{"old":1}},
            "backups":{"enabled":false,"old":true},
            "midi_inputs":[{"name":"test","targets":[],"reconnect":false,"old":9}],
            "plugin_folders":{"scopes":{"user.scope":{"enabled":[],"custom":[],"old":{}}}},
            "desktop":{
                "history":{"runtime_steps":null,"old":false},
                "keys":[],"mouse_bindings":[],
                "piano_key_presets":{"My names":{"keys":[{"midi":60,"name":"C","old":false}],"old":0}}
            }
        });
        fs::write(&path, raw.to_string()).unwrap();
        let store = SettingsStore::open(path.clone());
        assert!(
            store.describe()["settings_error"].is_null(),
            "{}",
            store.describe()
        );
        for pointer in [
            "/backups",
            "/midi_inputs/0",
            "/plugin_folders/scopes/user.scope",
            "/desktop/history",
            "/desktop/piano_key_presets/My names",
            "/desktop/piano_key_presets/My names/keys/0",
        ] {
            raw.pointer_mut(pointer)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove("old");
        }
        let saved = read(&path).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&saved).unwrap(), raw);
        assert_eq!(store.desktop(), Some(&raw["desktop"]));
        assert_eq!(store.source.as_deref(), Some(saved.as_str()));
        assert_eq!(
            store.describe()["settings_version"],
            format!("{:x}", Sha256::digest(&saved))
        );
        assert!(store.describe().get("settings_cleanup_pending").is_none());
        drop(store);
        // A clean, differently formatted document must not be rewritten.
        fs::write(&path, raw.to_string()).unwrap();
        let again = SettingsStore::open(path.clone());
        assert_eq!(again.desktop(), Some(&raw["desktop"]));
        assert_eq!(read(&path).unwrap(), raw.to_string());
    }

    #[test]
    fn settings_cleanup_watcher_keeps_binding_arguments_and_private_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut store = SettingsStore::open(path.clone());
        let mut original = json!({
            "language":"zh","extensions":{"user.action":{"permissions":["custom"]}},
            "desktop":{
                "keys":[],"mouse_bindings":[],
                "layers":[{"id":"stage","bindings":[{"key":"f8","command":"user.action",
                    "when":"windowFocus","args":{"old":{"keep":true}}}]}],
                "midi_bindings":[{"id":"test","source":{"port":format!("midi:in:{}", "a".repeat(64)),
                    "channel":1,"kind":"cc","number":7},"target":{"kind":"action",
                    "command":"user.action","args":{"old":1}}}]
            }
        });
        let expected = original.clone();
        for pointer in [
            "/desktop/layers/0",
            "/desktop/layers/0/bindings/0",
            "/desktop/midi_bindings/0",
            "/desktop/midi_bindings/0/source",
            "/desktop/midi_bindings/0/target",
        ] {
            original.pointer_mut(pointer).unwrap()["old"] = json!(false);
        }
        fs::write(&path, original.to_string()).unwrap();
        wait_for(&mut store, |s| {
            s.language() == Lang::Zh || s.error.is_some()
        });
        assert!(store.error.is_none(), "{}", store.describe());
        assert_eq!(
            serde_json::from_str::<Value>(&read(&path).unwrap()).unwrap(),
            expected
        );
        assert_eq!(store.desktop(), Some(&expected["desktop"]));
        assert!(store.describe()["settings"].get("extensions").is_none());
    }

    #[test]
    fn settings_cleanup_unrelated_save_does_not_commit_unvalidated_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut original = json!({
            "language":"en","backups":{"keep":3,"old":false},
            "desktop":{"theme":{"interface_animations":"wrong","old":1},
                "history":{"old":23},"keys":[]}
        });
        fs::write(&path, original.to_string()).unwrap();
        let mut store = SettingsStore::open(path.clone());
        store.set_language(Lang::Zh).unwrap();
        original["language"] = json!("zh");
        assert_eq!(
            serde_json::from_str::<Value>(&read(&path).unwrap()).unwrap(),
            original
        );
        assert_eq!(store.describe()["settings_cleanup_pending"], true);
        assert_eq!(store.desktop().unwrap()["history"], json!({}));
    }

    #[test]
    fn settings_cleanup_waits_for_the_desktop_and_rechecks_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let original = json!({"language":"en","backups":{"keep":4,"old":true},
            "desktop":{"theme":{"reduced_motion":true,"interface_animations":"off"},"keys":[]}});
        fs::write(&path, original.to_string()).unwrap();
        let mut store = SettingsStore::open(path.clone());
        assert_eq!(store.describe()["settings_cleanup_pending"], true);
        assert_eq!(read(&path).unwrap(), original.to_string());
        let mut valid = original.clone();
        valid["desktop"]["theme"]["interface_animations"] = json!(false);
        fs::write(&path, valid.to_string()).unwrap();
        let clean = json!({"theme":{"interface_animations":false},"keys":[]});
        assert!(store.update(None, Some(clean.clone()), None, None).is_err());
        assert_eq!(read(&path).unwrap(), valid.to_string());
        store.load(Ok(valid.to_string()));
        store.update(None, Some(clean.clone()), None, None).unwrap();
        assert!(store.describe().get("settings_cleanup_pending").is_none());
        assert_eq!(
            serde_json::from_str::<Value>(&read(&path).unwrap()).unwrap(),
            json!({"language":"en","backups":{"keep":4},"desktop":clean})
        );
        drop(store);
        assert_eq!(SettingsStore::open(path).desktop(), Some(&clean));
    }

    #[test]
    fn settings_cleanup_rejects_invalid_values_and_intervening_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut store = SettingsStore::open(path.clone());
        for invalid in [
            r#"{"language":"en","backups":{"keep":0,"old":1}}"#,
            r#"{"language":"en","desktop":{"history":{"old":42,"storage":"custom"}}}"#,
            r#"{"language":"en","desktop":{"keys":false,"history":{"old":1}}}"#,
            r#"{"language":"en","backups":{"old":1},"desktop":null}"#,
            r#"{"language":"en","backups":{"old":1},"language":"zh"}"#,
            r#"{"language":"en","backups":{"old":1}"#,
        ] {
            fs::write(&path, invalid).unwrap();
            store.load(read(&path));
            assert!(store.error.is_some(), "{invalid}");
            assert!(store.version().is_none());
            assert_eq!(read(&path).unwrap(), invalid);
        }
        let stale = r#"{"language":"en","backups":{"old":1}}"#;
        let latest = r#"{"language":"zh"}"#;
        fs::write(&path, latest).unwrap();
        store.load(Ok(stale.to_owned()));
        assert!(store.error.as_deref().unwrap().contains("changed on disk"));
        assert_eq!(read(&path).unwrap(), latest);
        store.load(read(&path));
        assert_eq!(store.language(), Lang::Zh);
    }

    #[test]
    fn rejects_stale_writes_and_survives_invalid_external_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut store = SettingsStore::open(path.clone());
        let extra = r#"{"language":"zh","editor":{"theme":"night"}}"#;
        fs::write(&path, extra).unwrap();
        assert!(store.set_language(Lang::En).is_err());
        assert_eq!(read(&path).unwrap(), extra);
        wait_for(&mut store, |s| s.language() == Lang::Zh);
        fs::write(&path, "{").unwrap();
        wait_for(&mut store, |s| s.error.is_some());
        assert!(store.language() == Lang::Zh);
        assert!(store.set_language(Lang::En).is_err());
        assert_eq!(read(&path).unwrap(), "{");
        fs::write(&path, extra).unwrap();
        wait_for(&mut store, |s| s.error.is_none());
        store.set_language(Lang::En).unwrap();
        let saved: Value = serde_json::from_str(&read(&path).unwrap()).unwrap();
        assert_eq!(saved, json!({"language":"en","editor":{"theme":"night"}}));
    }
}

#[test]
fn separation_location_is_private_sparse_and_rejects_stale_writes() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = SettingsStore::separation_fixture(dir.path().join("fixture.json"));
    store.set_uvr6_path("changed".into()).unwrap();
    assert_eq!(store.uvr6_path(), Some("changed"));
    assert!(store.describe()["settings"].get("uvr6_path").is_none());
    let raw = cleanup::parse(&read(store.path()).unwrap()).unwrap();
    assert_eq!(
        raw,
        json!({"language":"en","uvr6_path":"changed","retained":[7]})
    );
    fs::write(store.path(), r#"{"language":"en","uvr6_path":"other"}"#).unwrap();
    assert_eq!(store.set_uvr6_path("stale".into()).unwrap_err(), CONFLICT);
    assert_eq!(
        cleanup::parse(&read(store.path()).unwrap()).unwrap()["uvr6_path"],
        "other"
    );
}

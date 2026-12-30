//! Preferences are local to the installation and never enter project history.
use crate::model::devices::AudioSettings;
use crate::model::midi_ports::RememberedInput;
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
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub fn default_path() -> PathBuf {
    let dir = |key| {
        env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    #[cfg(windows)]
    let root = dir("APPDATA")
        .unwrap_or_else(|| {
            dir("USERPROFILE")
                .unwrap_or_default()
                .join("AppData/Roaming")
        })
        .join("Velto");
    #[cfg(not(windows))]
    let root = dir("XDG_CONFIG_HOME")
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| dir("HOME").unwrap_or_default().join(".config"))
        .join("velto");
    root.join("settings.json")
}

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    language: Lang,
    // Keep hardware preferences out of the client-writable desktop object.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    midi_inputs: Vec<RememberedInput>,
    #[serde(
        default,
        skip_serializing_if = "crate::plugins::folders::Preferences::is_empty"
    )]
    plugin_folders: crate::plugins::folders::Preferences,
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

fn decode(text: &str) -> Result<Settings, String> {
    let mut settings: Settings = serde_json::from_str(text).map_err(|e| {
        let reason = "Settings must be a JSON object with language set to 'en' or 'zh'";
        format!("{reason} ({e})")
    })?;
    if let Some(audio) = &settings.audio {
        audio.validate()?;
    }
    settings.backups.unwrap_or_default().validate()?;
    if let Some(desktop) = settings.other.get_mut("desktop") {
        check_desktop(desktop)?;
        if let Some(value) = desktop.get("keymaps") {
            let mut maps: Presets = serde_json::from_value(value.clone())
                .map_err(|e| format!("Invalid keymaps: {e}"))?;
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
    }
    Ok(settings)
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
                        .is_some_and(|s| std::path::Path::new(s).is_absolute()) => {}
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

fn encode(settings: &Settings) -> Result<String, String> {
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
        }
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
        };
        store.load(initial);
        store
    }

    fn load(&mut self, update: Result<String, String>) {
        self.desktop_id.take();
        match update.and_then(|text| decode(&text).map(|settings| (text, settings))) {
            Ok((text, settings)) => {
                self.current = settings;
                self.version = Some(format!("{:x}", Sha256::digest(text.as_bytes())));
                self.source = Some(text);
                self.error = None;
            }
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

    pub(crate) fn plugin_folders(&self) -> &crate::plugins::folders::Preferences {
        &self.current.plugin_folders
    }

    pub(crate) fn set_plugin_folders(
        &mut self,
        folders: crate::plugins::folders::Preferences,
    ) -> Result<(), String> {
        self.save(None, None, None, None, None, Some(folders), None)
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
        self.save(None, None, None, None, None, None, Some(rows))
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
        json!({
            "settings": public,
            "settings_version": self.version,
            "settings_file": self.path.to_string_lossy(),
            "settings_error": self.error,
        })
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
        self.save(language, desktop, backups, paths, None, None, None)
    }

    pub fn configure_audio(&mut self, settings: AudioSettings) -> Result<(), String> {
        settings.validate()?;
        self.save(None, None, None, None, Some(settings), None, None)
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
    ) -> Result<(), String> {
        let conflict = || "Settings changed on disk. Reload them and try again.".to_owned();
        let disk = read(&self.path)?;
        let mut settings = decode(&disk)?;
        if self.source.as_ref() != Some(&disk) {
            return Err(conflict());
        }
        if let Some(language) = language {
            settings.language = language;
        }
        if let Some(folders) = plugin_folders {
            settings.plugin_folders = folders;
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
        let text = encode(&settings)?;
        if disk == text {
            return Ok(());
        }
        let temp = stage(&self.path, &text).map_err(|e| e.to_string())?;
        crate::reload::replace(
            temp,
            &self.path,
            || {
                if read(&self.path)? != disk {
                    return Err(conflict());
                }
                Ok(())
            },
            |e| e.to_string(),
        )?;
        self.watcher.saved(&text);
        self.desktop_id.take();
        self.current = settings;
        self.version = Some(format!("{:x}", Sha256::digest(text.as_bytes())));
        self.source = Some(text);
        self.error = None;
        Ok(())
    }
}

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

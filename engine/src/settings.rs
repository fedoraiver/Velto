//! Preferences are local to the installation and never enter project history.
use crate::{
    i18n::{Lang, tr},
    reload::{self, Watcher},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}

fn decode(text: &str) -> Result<Settings, String> {
    serde_json::from_str(text).map_err(|e| {
        let reason = tr(
            "设置必须是 JSON 对象，language 的值应为 en 或 zh",
            "Settings must be a JSON object with language set to 'en' or 'zh'",
        );
        format!("{reason} ({e})")
    })
}

fn encode(settings: &Settings) -> Result<String, String> {
    let text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())? + "\n";
    if text.len() > 4 * 1024 * 1024 {
        return Err(tr("设置文件超过 4 MiB", "Settings file exceeds 4 MiB").into());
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
        return Err(tr(
            "设置文件必须使用 .json 扩展名",
            "Settings require a .json file",
        )
        .into());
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
        tr(
            "无法读取设置文件，请检查路径、权限和 UTF-8 编码（最大 4 MiB）",
            "Cannot read settings. Check the path, permissions and UTF-8 encoding (4 MiB limit).",
        )
        .to_owned()
    })
}

pub struct SettingsStore {
    path: PathBuf,
    watcher: Watcher,
    language: Lang,
    source: Option<String>,
    error: Option<String>,
}

impl SettingsStore {
    pub fn open(path: PathBuf) -> Self {
        let path = std::path::absolute(&path).unwrap_or(path);
        let initial = initialize(&path).and_then(|_| read(&path));
        let mut store = Self {
            watcher: Watcher::start(path.clone()),
            path,
            language: Lang::default(),
            source: None,
            error: None,
        };
        store.load(initial);
        store
    }

    fn load(&mut self, update: Result<String, String>) {
        match update.and_then(|text| decode(&text).map(|settings| (text, settings))) {
            Ok((text, settings)) => {
                self.language = settings.language;
                self.source = Some(text);
                self.error = None;
            }
            Err(error) => {
                self.source = None;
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
        self.language
    }

    pub fn describe(&self) -> Value {
        json!({
            "settings": {"language": self.language},
            "settings_file": self.path.to_string_lossy(),
            "settings_error": self.error,
        })
    }

    pub fn set_language(&mut self, language: Lang) -> Result<(), String> {
        let conflict = || {
            tr(
                "设置文件已变更，请重新读取后再试",
                "Settings changed on disk. Reload them and try again.",
            )
            .to_owned()
        };
        let disk = read(&self.path)?;
        let mut settings = decode(&disk)?;
        if self.source.as_ref() != Some(&disk) {
            return Err(conflict());
        }
        if settings.language == language {
            return Ok(());
        }
        settings.language = language;
        let text = encode(&settings)?;
        let temp = stage(&self.path, &text).map_err(|e| e.to_string())?;
        if read(&self.path)? != disk {
            return Err(conflict());
        }
        temp.persist(&self.path).map_err(|e| e.error.to_string())?;
        self.watcher.saved(&text);
        self.language = language;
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

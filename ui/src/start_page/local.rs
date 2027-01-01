//! Only read display preferences and package names from this user's local files.
use crate::theme::Theme;
use serde_json::Value;
use std::path::{Component, Path};
#[cfg(any(windows, target_os = "macos"))]
use std::{
    fs::{self, File},
    io::{self, BufReader, Read},
    path::PathBuf,
};

#[derive(Default)]
pub(super) struct Local {
    pub zh: bool,
    pub theme: Theme,
    pub recent: Vec<String>,
}

fn paths(value: &Value) -> impl Iterator<Item = &str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

// Do not stat a recent item on startup. It could be on a disconnected drive.
fn recent<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut entries = Vec::<String>::new();
    for path in paths {
        if path.trim() == path
            && !path.chars().any(char::is_control)
            && velto_protocol::manager::is_package_path(path)
            && !Path::new(path)
                .components()
                .any(|c| c == Component::ParentDir)
            && !entries
                .iter()
                .any(|p| p == path || (cfg!(windows) && p.eq_ignore_ascii_case(path)))
        {
            entries.push(path.to_owned());
            if entries.len() == 10 {
                break;
            }
        }
    }
    entries
}

impl Local {
    fn from_values(mut settings: Value, cache: &Value) -> Self {
        let mut theme: Theme = settings
            .get_mut("desktop")
            .and_then(|d| d.get_mut("theme"))
            .and_then(|v| velto_protocol::settings::Reader::default().read(v).ok())
            .unwrap_or_default();
        theme.normalize();
        Self {
            zh: settings["language"] == "zh",
            theme,
            recent: recent(paths(cache).chain(paths(&settings["recent"]))),
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub fn load() -> Self {
        #[cfg(windows)]
        let path = directory("APPDATA", "Roaming").map(|dir| dir.join("settings.json"));
        #[cfg(target_os = "macos")]
        let path = Some(velto_local::default_settings_path()).filter(|p| p.is_absolute());
        let settings = path.map(|p| read(File::open(p))).unwrap_or_default();
        Self::from_values(
            settings,
            &cache_path().map(|p| read_cache(&p)).unwrap_or_default(),
        )
    }
}

#[cfg(windows)]
fn directory(key: &str, fallback: &str) -> Option<PathBuf> {
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute(key)
        .or_else(|| Some(absolute("USERPROFILE")?.join("AppData").join(fallback)))
        .map(|root| root.join("Velto"))
}

#[cfg(windows)]
fn cache_path() -> Option<PathBuf> {
    Some(directory("LOCALAPPDATA", "Local")?.join("recent-projects.json"))
}

#[cfg(target_os = "macos")]
fn cache_path() -> Option<PathBuf> {
    Some(
        velto_local::user_data::directory()
            .ok()?
            .join("recent-projects.json"),
    )
}

#[cfg(any(windows, target_os = "macos"))]
fn read_cache(path: &Path) -> Value {
    #[cfg(windows)]
    let file = File::open(path);
    #[cfg(target_os = "macos")]
    let file = velto_local::manager::open_private(path);
    read(file)
}

#[cfg(any(windows, target_os = "macos"))]
fn read(file: io::Result<File>) -> Value {
    file.ok()
        .and_then(|f| serde_json::from_reader(BufReader::new(f.take(8 * 1024 * 1024))).ok())
        .unwrap_or_default()
}

/// Publishing the path list is best effort and never modifies engine settings.
#[cfg(any(windows, target_os = "macos"))]
pub(super) fn remember(project: &str) -> io::Result<()> {
    let Some(cache) = cache_path() else {
        return Ok(());
    };
    fs::create_dir_all(cache.parent().unwrap())?;
    let temp = cache.with_extension(format!("{}.tmp", std::process::id()));
    let mut options = File::options();
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.write(true).create_new(true).open(&temp)?;
    let entries = recent(std::iter::once(project).chain(paths(&read_cache(&cache))));
    let result = serde_json::to_writer(&mut file, &entries).map_err(io::Error::other);
    drop(file);
    let result = result.and_then(|_| fs::rename(&temp, &cache));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn settings_cleanup_reads_the_start_page_theme_without_applying_obsolete_flags() {
        let settings = json!({"desktop":{"theme":{
            "reduced_motion":true, "zoom_percent":135,
            "canvas":{"old":false,"piano_keys":{"width":87,"unused":1}}
        }}});
        let local = Local::from_values(settings.clone(), &Value::Null);
        assert!(local.theme.interface_animations);
        assert_eq!(local.theme.zoom_percent, 135);
        assert_eq!(local.theme.canvas.piano_keys.width, 87.);
        let mut current = settings;
        current["desktop"]["theme"]["interface_animations"] = json!(false);
        assert!(
            !Local::from_values(current, &Value::Null)
                .theme
                .interface_animations
        );
    }

    #[test]
    fn local_history_contains_only_distinct_absolute_packages_without_grants() {
        let root = if cfg!(windows) { "C:/Music" } else { "/Music" };
        let project = format!("{root}/Demo.veltopack");
        let cached = format!("{root}/Another.veltopack");
        let settings = json!({
            "language":"zh", "desktop":{"theme":{"zoom_percent":1000}, "auto_start_plugins":true},
            "recent":[project, cached, format!("{root}/A.velto"), "../B.veltopack",
                format!("{root}/../C.veltopack"), format!("{root}/D.veltopack/"),
                {"project":project, "media_dirs":[root], "create":true}]
        });
        let local = Local::from_values(settings, &json!([cached, null, false]));
        assert!(local.zh);
        assert_eq!(local.theme.zoom_percent, 200);
        assert_eq!(local.recent, [cached, project]);
        let empty = Local::from_values(Value::Null, &json!({"recent":["relative.veltopack"]}));
        assert!(empty.recent.is_empty());
        assert!(!empty.zh);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn recent_paths_do_not_merge_distinct_case_sensitive_package_names() {
        let paths = ["/Music/Demo.veltopack", "/Music/demo.veltopack"];
        assert_eq!(recent(paths.into_iter()), paths);
    }

    #[test]
    fn a_verified_path_moves_to_the_front_and_history_stays_bounded() {
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let old: Vec<_> = (0..12).map(|i| format!("{root}{i}.veltopack")).collect();
        let entries =
            recent(std::iter::once(old[5].as_str()).chain(old.iter().map(String::as_str)));
        assert_eq!(entries.len(), 10);
        assert_eq!(entries[0], old[5]);
        assert_eq!(entries[1], old[0]);
        assert_eq!(entries[6], old[6]);
        assert_eq!(entries[9], old[9]);
    }
}

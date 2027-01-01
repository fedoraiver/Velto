//! UVR6 v6.0.3 reads settings.json in --user-data-dir and accepts positional
//! inputs. The GUI has no --output, progress pipe or remote stop command.
use crate::{
    audio::media::separation::{Input, Original, ResultAudio},
    media::access::{self, Directories},
    package_workspace::{pin_directory, verify_directory},
};
use serde_json::json;
use std::{
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::TempDir;
use velto_protocol::separation::Stem;

fn error(e: io::Error) -> String {
    e.to_string()
}

pub(super) fn executable(raw: &str) -> Result<File, String> {
    let path = Path::new(raw);
    let name = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !path.is_absolute()
        || !(name.starts_with("uvr") || name.starts_with("ultimate vocal remover"))
        || ["setup", "patch", "install", "cli", "unins"]
            .iter()
            .any(|word| name.contains(word))
        || (cfg!(windows)
            && !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe")))
    {
        return Err("Choose the installed UVR6 GUI executable.".into());
    }
    let parent = path.parent().ok_or("Missing UVR6 location.")?;
    Directories::new(vec![parent.to_owned()]).map_err(error)?;
    if !path.symlink_metadata().map_err(error)?.is_file() {
        return Err("Choose a local UVR6 application without links.".into());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x00200000);
    }
    let file = options.open(path).map_err(error)?;
    access::check_published(&file, path).map_err(error)?;
    Ok(file)
}

fn window_command(executable: &Path, root: &Path) -> Result<Command, String> {
    let mut cmd = Command::new(executable);
    cmd.arg("--offline")
        .arg("--user-data-dir")
        .arg(root.join("profile"))
        .arg(root.join("input.wav"))
        .current_dir(executable.parent().ok_or("Missing UVR6 location.")?)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(cmd)
}

pub(super) struct Folder {
    // Drop pinned handles before TempDir attempts cleanup on Windows.
    root_guard: File,
    profile_guard: File,
    results_guard: File,
    root: Option<TempDir>,
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A replaced tree no longer belongs to this handoff.
        if self.root.is_some() && self.verify().is_err() {
            let _ = self.root.take().unwrap().keep();
        }
    }
}

impl Folder {
    fn path(&self) -> &Path {
        self.root.as_ref().unwrap().path()
    }

    pub(super) fn results(&self) -> PathBuf {
        self.path().join("results")
    }

    fn verify(&self) -> Result<(), String> {
        verify_directory(self.path(), &self.root_guard).map_err(error)?;
        verify_directory(&self.path().join("profile"), &self.profile_guard).map_err(error)?;
        verify_directory(&self.results(), &self.results_guard).map_err(error)
    }

    pub(super) fn prepare(
        input: Input,
        cancelled: &AtomicBool,
    ) -> Result<(Self, Original), String> {
        // macOS commonly spells the system temporary root through /var.
        let base = std::env::temp_dir().canonicalize().map_err(error)?;
        Directories::new(vec![base.clone()]).map_err(error)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix("velto-uvr6-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let root = builder.tempdir_in(base).map_err(error)?;
        let root_guard = pin_directory(root.path()).map_err(error)?;
        let profile = root.path().join("profile");
        let results = root.path().join("results");
        fs::create_dir(&profile).map_err(error)?;
        fs::create_dir(&results).map_err(error)?;
        let folder = Self {
            root_guard,
            profile_guard: pin_directory(&profile).map_err(error)?,
            results_guard: pin_directory(&results).map_err(error)?,
            root: Some(root),
        };
        let output = results
            .to_str()
            .ok_or("Expected a UTF-8 result directory.")?;
        let settings = json!({
            "settings_version":1, "export_path":output, "save_format":"WAV",
            "is_save_to_input_path":false, "is_create_model_folder":false,
            "is_add_model_name":false, "is_auto_update_app":false,
            "is_auto_update_model_params":false, "is_offer_crash_report":false,
        });
        File::create_new(profile.join("settings.json"))
            .and_then(|mut file| file.write_all(settings.to_string().as_bytes()))
            .map_err(error)?;
        let wav = File::create_new(folder.path().join("input.wav")).map_err(error)?;
        let original = input.copy(BufWriter::new(wav), cancelled)?;
        folder.verify()?;
        Ok((folder, original))
    }

    pub(super) fn launch(&self, path: &str, approved: &File) -> Result<Child, String> {
        self.verify()?;
        access::check_published(approved, Path::new(path)).map_err(error)?;
        let input = self.path().join("input.wav");
        Directories::new(vec![self.path().to_owned()])
            .and_then(|d| d.checked_path(&input, "input.wav"))
            .map_err(error)?;
        window_command(Path::new(path), self.path())?
            .spawn()
            .map_err(error)
    }

    // The GUI may still hold logs open. Retire audio immediately, then
    // retry cleanup of the private profile when our child actually exits.
    pub(super) fn retire_audio(&self) {
        if self.verify().is_err() {
            return;
        }
        let _ = fs::remove_file(self.path().join("input.wav"));
        if let Ok(entries) = fs::read_dir(self.results()) {
            for entry in entries.take(16).flatten() {
                if entry.file_type().is_ok_and(|t| t.is_file())
                    && entry.file_name().to_str().and_then(identify).is_some()
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }

    pub(super) fn collect(
        &self,
        seconds: f64,
        cancelled: &AtomicBool,
    ) -> Result<Vec<ResultAudio>, String> {
        self.verify()?;
        let results = self.results();
        let access = Directories::new(vec![results.clone()]).map_err(error)?;
        let names = result_set(&results)?;
        let mut items = Vec::new();
        let mut pins = Vec::new();
        let mut total = 0;
        for (stem, name) in &names {
            if cancelled.load(Ordering::Acquire) {
                return Err("UVR6 handoff cancelled.".into());
            }
            self.verify()?;
            let (bytes, pin) = access
                .read(&results.join("output.wav"), name, None)
                .map_err(error)?;
            items.push(ResultAudio::read(*stem, &bytes, seconds, &mut total)?);
            pins.push(pin);
        }
        self.verify()?;
        // A previous stem can be replaced while a later one is decoded.
        for ((_, name), expected) in names.iter().zip(pins) {
            if cancelled.load(Ordering::Acquire) {
                return Err("UVR6 handoff cancelled.".into());
            }
            let (_, current) = access
                .verify_original(&results.join("output.wav"), name)
                .map_err(error)?;
            if current != expected {
                return Err("UVR6 results changed. Wait for completion and try again.".into());
            }
        }
        self.verify()?;
        if names != result_set(&results)? {
            return Err("UVR6 results changed. Wait for completion and try again.".into());
        }
        Ok(items)
    }
}

fn identify(name: &str) -> Option<(Stem, &str)> {
    let (base, ext) = name.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case("wav") || name.contains(['/', '\\', ':']) {
        return None;
    }
    let (prefix, label) = base.strip_suffix(')')?.rsplit_once('(')?;
    let prefix = prefix.trim_end_matches([' ', '_', '-']);
    if prefix != "input"
        && !prefix
            .strip_suffix("_input")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let stem = Stem::FOUR
        .into_iter()
        .chain([Stem::Instrumental])
        .find(|stem| label.eq_ignore_ascii_case(stem.label()))?;
    Some((stem, prefix))
}

fn result_set(results: &Path) -> Result<Vec<(Stem, String)>, String> {
    let mut names = Vec::new();
    let mut batch = None;
    let incomplete = "Finish a single two- or four-stem WAV separation in the indicated folder.";
    for entry in fs::read_dir(results).map_err(error)? {
        let entry = entry.map_err(error)?;
        if names.len() >= 4 || !entry.file_type().map_err(error)?.is_file() {
            return Err(incomplete.into());
        }
        let name = entry.file_name().into_string().map_err(|_| incomplete)?;
        let (stem, prefix) = identify(&name).ok_or(incomplete)?;
        if batch.get_or_insert_with(|| prefix.to_owned()).as_str() != prefix
            || names.iter().any(|(other, _)| *other == stem)
        {
            return Err(incomplete.into());
        }
        names.push((stem, name));
    }
    let expected: &[Stem] = match names.len() {
        2 => &Stem::PAIR,
        4 => &Stem::FOUR,
        _ => return Err(incomplete.into()),
    };
    names.sort_by_key(|(stem, _)| expected.iter().position(|s| s == stem));
    if !names.iter().map(|(s, _)| s).eq(expected) {
        return Err(incomplete.into());
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separation_window_arguments_only_name_the_private_profile_and_copy() {
        let app = Path::new("Local Apps/UVR6.exe");
        let root = Path::new("New job");
        let command = window_command(app, root).unwrap();
        assert_eq!(command.get_program(), app.as_os_str());
        let profile = root.join("profile");
        let input = root.join("input.wav");
        assert!(command.get_args().eq([
            std::ffi::OsStr::new("--offline"),
            std::ffi::OsStr::new("--user-data-dir"),
            profile.as_os_str(),
            input.as_os_str(),
        ]));
    }

    #[test]
    fn separation_rejects_unknown_inputs_and_duplicate_or_mixed_batches() {
        for name in [
            "unrelated_(Vocals).wav",
            "input_(Drums)_2.wav",
            "../input_(Other).wav",
            "input_(Bass).mp3",
            "input_(Guitar).wav",
        ] {
            assert!(identify(name).is_none());
        }
        assert_eq!(
            identify("1_input_(Bass).wav"),
            Some((Stem::Bass, "1_input"))
        );
        let dir = tempfile::tempdir().unwrap();
        let add = |name: &str| fs::write(dir.path().join(name), b"marker").unwrap();
        add("1_input_(Vocals).wav");
        assert!(result_set(dir.path()).is_err());
        add("2_input_(Instrumental).wav");
        assert!(result_set(dir.path()).is_err());
        fs::rename(
            dir.path().join("2_input_(Instrumental).wav"),
            dir.path().join("1_input_(Instrumental).wav"),
        )
        .unwrap();
        let pair = result_set(dir.path()).unwrap();
        assert_eq!(pair[0].0, Stem::Vocals);
        assert_eq!(pair[1].0, Stem::Instrumental);
        add("1_input (Vocals).wav");
        assert!(result_set(dir.path()).is_err());
    }

    #[test]
    fn separation_four_stems_are_ordered_and_subdirectories_are_never_scanned() {
        let dir = tempfile::tempdir().unwrap();
        for label in ["Other", "Vocals", "Bass", "Drums"] {
            fs::write(dir.path().join(format!("input_({label}).wav")), b"marker").unwrap();
        }
        let files = result_set(dir.path()).unwrap();
        assert!(files.iter().map(|(stem, _)| *stem).eq(Stem::FOUR));
        fs::create_dir(dir.path().join("another")).unwrap();
        assert!(result_set(dir.path()).is_err());
    }
}

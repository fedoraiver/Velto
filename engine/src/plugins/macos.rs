//! Filesystem discovery never loads a bundle. Only a separately authorized
//! child uses the dynamic loader and the SDK.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Seek},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
};

pub(super) mod cf;
pub(super) mod image;
pub(super) mod registry;

pub(crate) fn default_search_paths() -> Vec<Root> {
    search_paths(std::env::home_dir(), std::env::var_os("CLAP_PATH"))
}

fn search_paths(home: Option<PathBuf>, clap: Option<std::ffi::OsString>) -> Vec<Root> {
    let mut roots = Vec::new();
    for root in home.into_iter().chain([PathBuf::from("/")]) {
        let base = root.join("Library/Audio/Plug-Ins");
        roots.extend([
            (base.join("VST3"), PluginFormat::Vst3),
            (base.join("CLAP"), PluginFormat::Clap),
            (base.join("VST"), PluginFormat::Vst2),
        ]);
    }
    if let Some(value) = clap {
        roots.extend(
            std::env::split_paths(&value)
                .filter(|p| p.is_absolute())
                .map(|p| (p, PluginFormat::Clap)),
        );
    }
    let mut seen = HashSet::new();
    roots.retain(|root| seen.insert(root.clone()));
    roots
}

pub(super) fn regular(path: &Path) -> io::Result<File> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("Expected an unlinked regular file"));
    }
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
        .open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || meta.dev() != opened.dev() || meta.ino() != opened.ino() {
        return Err(io::Error::other("Plug-in file changed during inspection"));
    }
    Ok(file)
}

fn executable(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute()
        || discovery::module_format(path).is_err()
        || !path.symlink_metadata()?.is_dir()
        || path.canonicalize()? != path
    {
        return Err(io::Error::other(
            "Expected an absolute, unlinked macOS plug-in bundle",
        ));
    }
    let contents = path.join("Contents");
    let directory = contents.join("MacOS");
    if !contents.symlink_metadata()?.is_dir() || !directory.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("Invalid macOS plug-in bundle directories"));
    }
    let mut plist = Vec::new();
    regular(&contents.join("Info.plist"))?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut plist)?;
    if plist.len() > 1024 * 1024 {
        return Err(io::Error::other("Plug-in Info.plist exceeds 1 MiB"));
    }
    Ok(directory.join(cf::executable(&plist)?))
}

pub(super) struct Pin {
    evidence: Evidence,
    pub(super) vst2_entry: Option<&'static std::ffi::CStr>,
}

enum Evidence {
    Registration(String),
    Bundle {
        file: File,
        identity: fs::Metadata,
        binary: PathBuf,
    },
}

impl Pin {
    // An open POSIX descriptor alone cannot pin a pathname. Re-resolve
    // the declaration and compare both identities at the loader boundary.
    pub(super) fn check(&self, path: &Path) -> Result<(), String> {
        let (file, identity, binary) = match &self.evidence {
            Evidence::Registration(expected) => {
                return registry::resolve(path, expected).map(|_| ());
            }
            Evidence::Bundle {
                file,
                identity,
                binary,
            } => (file, identity, binary),
        };
        let valid = || -> io::Result<bool> {
            Ok(executable(path)? == *binary
                && same_file(identity, &file.metadata()?)
                && same_file(identity, &regular(binary)?.metadata()?))
        };
        if valid().unwrap_or(false) {
            Ok(())
        } else {
            Err("Plug-in changed after approval".into())
        }
    }
}

pub(super) fn open_binary(path: &Path) -> io::Result<(PathBuf, Pin, String)> {
    if registry::key(path).is_some() {
        let hash = registry::lookup(path)
            .map_err(io::Error::other)?
            .fingerprint();
        let pin = Pin {
            evidence: Evidence::Registration(hash.clone()),
            vst2_entry: None,
        };
        return Ok((path.to_owned(), pin, hash));
    }
    let binary = executable(path)?;
    let mut file = regular(&binary)?;
    let before = file.metadata()?;
    let image = image::Image::read(&mut file)?;
    // Bind the loader to the exact direct export inspected in this slice.
    // A re-exported preferred name must not shadow a verified main_macho.
    let vst2_entry = if discovery::module_format(path) == Ok(PluginFormat::Vst2) {
        Some(
            [c"VSTPluginMain", c"main_macho"]
                .into_iter()
                .find(|name| image.function(name.to_bytes()))
                .ok_or_else(|| io::Error::other("Missing macOS VST2 entry point"))?,
        )
    } else {
        None
    };
    file.rewind()?;
    let mut hash = Sha256::new();
    let bytes = io::copy(&mut (&mut file).take(before.len()), &mut hash)?;
    let after = file.metadata()?;
    if bytes != before.len() || !same_file(&before, &after) {
        return Err(io::Error::other("Plug-in changed during inspection"));
    }
    Ok((
        binary.clone(),
        Pin {
            evidence: Evidence::Bundle {
                file,
                identity: after,
                binary,
            },
            vst2_entry,
        },
        format!("{:x}", hash.finalize()),
    ))
}

fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.dev() == b.dev()
        && a.ino() == b.ino()
        && a.len() == b.len()
        && a.ctime() == b.ctime()
        && a.ctime_nsec() == b.ctime_nsec()
        && a.mtime() == b.mtime()
        && a.mtime_nsec() == b.mtime_nsec()
}

fn translate(lang: Lang, key: &str) -> String {
    if lang == Lang::Zh {
        let translations: Value =
            serde_json::from_str(include_str!("../../../assets/locales/plugins.zh-CN.json"))
                .unwrap();
        if let Some(value) = translations[key].as_str() {
            return value.to_owned();
        }
    }
    key.to_owned()
}

fn au_notice(lang: Lang, key: &str) -> String {
    if lang == Lang::Zh {
        let translations: Value = serde_json::from_str(include_str!(
            "../../../assets/locales/audio-units.zh-CN.json"
        ))
        .unwrap();
        return translations[key].as_str().unwrap_or(key).to_owned();
    }
    key.to_owned()
}

pub(super) fn registration_notice(lang: Lang) -> String {
    au_notice(
        lang,
        "The Audio Unit identifier refers to a macOS registration, not a file path. SHA-256 covers registration metadata only. Executable code can change without changing the fingerprint.",
    )
}

pub(super) fn alert(lang: Lang, message: &str) -> bool {
    cf::confirm(message, &translate(lang, "No"), &translate(lang, "Yes"))
}

pub(super) fn confirm(lang: Lang, module: Option<&PluginModule>) -> bool {
    prompt(lang, module).is_some_and(|message| alert(lang, &message))
}

fn prompt(lang: Lang, module: Option<&PluginModule>) -> Option<String> {
    let Some(module) = module else {
        let discovery = translate(
            lang,
            "Allow Velto to read the user and system VST2, VST3 and CLAP folders and CLAP_PATH and share discovery results with connected clients for this session? This will not run plug-in code.",
        );
        let registry = au_notice(
            lang,
            "Default discovery also reads and shares AUv2 and AUv3 registration metadata from macOS. Audio Unit identifiers are registry entries, not file paths.",
        );
        return Some(format!("{discovery}\n\n{registry}"));
    };
    let hash = module.fingerprint.as_ref()?;
    let mut message = if module.format.is_audio_unit() {
        let [class] = module.classes.as_slice() else {
            return None;
        };
        if registry::key(Path::new(&module.path)) != Some((module.format, class.cid.as_str())) {
            return None;
        }
        let consent = au_notice(
            lang,
            "Allow one scan of this Audio Unit? Validation runs plug-in code in a separate process with your macOS account privileges. This process is not a sandbox.",
        );
        let notice = registration_notice(lang);
        format!(
            "{consent}\n\n{notice}\n\n{} — {}",
            class.vendor.escape_debug(),
            class.name.escape_debug()
        )
    } else {
        translate(
            lang,
            "Trust this plug-in for one scan? Its code will run with your macOS account privileges in a separate process. This is not a sandbox.",
        )
    };
    message.push_str(&format!(
        "\n\n{}\n\nSHA-256\n{hash}",
        module.path.escape_debug()
    ));
    Some(message)
}

const OWNER: &str = "VELTO_PLUGIN_OWNER_PID";

pub(super) fn prepare_child(command: &mut std::process::Command) {
    command.env(OWNER, std::process::id().to_string());
    // A host process may have inherited developer loader overrides. Never
    // use them to redirect an approved absolute module or bridge path.
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"DYLD_") {
            command.env_remove(name);
        }
    }
}

// Pipe EOF handles normal shutdown. An independent observer also covers a
// native initializer or destructor that never returns to the control loop.
pub(super) fn watch_owner() -> Result<(), String> {
    let owner = std::env::var(OWNER)
        .ok()
        .and_then(|s| s.parse::<libc::pid_t>().ok())
        .filter(|&pid| pid > 1)
        .ok_or("Missing plug-in worker owner")?;
    // SAFETY: getppid has no memory arguments and signals no other process.
    let orphaned = move || unsafe { libc::getppid() != owner };
    if orphaned() {
        return Err("Plug-in worker lost its owner".into());
    }
    thread::Builder::new()
        .name("plugin-owner".into())
        .spawn(move || {
            loop {
                thread::sleep(std::time::Duration::from_millis(250));
                if orphaned() {
                    // SAFETY: exit only this orphaned child, without invoking vendor
                    // destructors or acquiring possibly abandoned application locks.
                    unsafe { libc::_exit(1) }
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
pub(super) mod tests;

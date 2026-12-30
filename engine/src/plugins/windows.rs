use super::diagnostics::{MAX_REPLY, ProbeExit, Progress};
use super::*;
use std::{
    ffi::{OsStr, OsString},
    io::{self, Seek, Write},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        process::CommandExt,
    },
    process::{Command, Stdio},
    ptr::null_mut,
    time::{Duration, Instant},
};
use velto_protocol::plugins::ScanStage;
use windows_sys::Win32::{
    System::{Com::CoTaskMemFree, Diagnostics::Debug::*},
    UI::{Shell::*, WindowsAndMessaging::*},
};
use windows_sys::w;

#[path = "factory.rs"]
mod factory;

fn known_folder(id: &windows_sys::core::GUID) -> Option<PathBuf> {
    let mut raw = null_mut();
    // SAFETY: SHGetKnownFolderPath returns a NUL-terminated COM allocation on success.
    unsafe {
        let hr = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY as u32, null_mut(), &mut raw);
        let path = (hr >= 0 && !raw.is_null()).then(|| {
            let mut n = 0;
            while *raw.add(n) != 0 {
                n += 1;
            }
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, n)))
        });
        CoTaskMemFree(raw.cast());
        path
    }
}

/// Listing paths for preferences must not walk them or require them to exist.
pub(crate) fn default_search_paths() -> Vec<Root> {
    search_paths(
        known_folder(&FOLDERID_UserProgramFilesCommon),
        known_folder(&FOLDERID_ProgramFilesCommon),
        known_folder(&FOLDERID_ProgramFiles),
        known_folder(&FOLDERID_ProgramFilesX86),
        std::env::var_os("CLAP_PATH"),
    )
}

fn search_paths(
    user: Option<PathBuf>,
    common: Option<PathBuf>,
    programs: Option<PathBuf>,
    programs_x86: Option<PathBuf>,
    clap_path: Option<OsString>,
) -> Vec<Root> {
    let mut roots = Vec::new();
    for base in user.iter().chain(&common) {
        roots.push((base.join("VST3"), PluginFormat::Vst3));
        roots.push((base.join("CLAP"), PluginFormat::Clap));
    }
    // Search only dedicated plug-in folders. The PE header determines bitness.
    if let Some(base) = programs_x86 {
        roots.push((base.join("VstPlugins"), PluginFormat::Vst2));
    }
    if let Some(base) = common {
        roots.push((base.join("VST2"), PluginFormat::Vst2));
    }
    if let Some(base) = programs {
        roots.push((base.join("VstPlugins"), PluginFormat::Vst2));
        roots.push((
            base.join("Steinberg").join("VstPlugins"),
            PluginFormat::Vst2,
        ));
    }
    if let Some(value) = clap_path {
        roots.extend(
            std::env::split_paths(&value)
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| (p, PluginFormat::Clap)),
        );
    }
    let mut seen = HashSet::new();
    roots.retain(|(path, format)| {
        seen.insert((
            PathBuf::from(path.to_string_lossy().to_lowercase()),
            *format,
        ))
    });
    roots
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

pub(super) fn confirm(lang: Lang, module: Option<&PluginModule>) -> bool {
    let translate = |s: &str| {
        if lang == Lang::Zh {
            let table: Value =
                serde_json::from_str(include_str!("../../../assets/locales/plugins.zh-CN.json"))
                    .unwrap();
            if let Some(t) = table[s].as_str() {
                return t.to_owned();
            }
        }
        s.to_owned()
    };
    let mut message = translate(if module.is_some() {
        "Trust this plug-in for one scan? Its code will run with your Windows account privileges in a separate process. This is not a sandbox."
    } else {
        "Allow Velto to read the user and system VST2, VST3 and CLAP folders and CLAP_PATH and share discovery results with connected clients for this session? This will not run plug-in code."
    });
    if let Some(m) = module {
        // Escape bidi controls so a filename cannot reorder the prompt.
        let path = m
            .path
            .chars()
            .flat_map(char::escape_debug)
            .collect::<String>()
            .replace("\\\\", "\\");
        message.push_str(&format!(
            "\n\n{path}\n\nSHA-256\n{}",
            m.fingerprint.as_deref().unwrap()
        ));
    }
    let text = wide(OsStr::new(&message));
    // SAFETY: the dialog owns no Rust memory and returns before the strings expire.
    unsafe {
        MessageBoxW(
            null_mut(),
            text.as_ptr(),
            w!("Velto · Plug-ins"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND,
        ) == IDYES
    }
}

pub(super) fn probe(path: &Path, hash: &str, limit: Duration, cancel: &Cancellation) -> Report {
    let start = Instant::now();
    let format = match module_format(path) {
        Ok(format) => format,
        Err(e) => return Err(e).into(),
    };
    let (bytes, exit) = launch(path, hash, start, limit, cancel)
        .unwrap_or_else(|e| (Vec::new(), ProbeExit::Failed(e.to_string())));
    diagnostics::decode(format, &bytes, exit, start.elapsed(), limit)
}

fn launch(
    path: &Path,
    hash: &str,
    start: Instant,
    limit: Duration,
    cancel: &Cancellation,
) -> io::Result<(Vec<u8>, ProbeExit)> {
    // Anonymous files avoid waiting for an inherited pipe or blocking on a full stdout buffer.
    let mut input = tempfile::tempfile()?;
    serde_json::to_writer(&mut input, &(path, hash))?;
    input.rewind()?;
    let mut output = tempfile::tempfile()?;
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    command.arg("--plugin-probe");
    #[cfg(test)]
    command.args([
        "--exact",
        "plugins::windows::fixture_child",
        "--ignored",
        "--nocapture",
    ]);
    if cancel.requested() {
        return Err(io::Error::other("Plug-in scan cancelled"));
    }
    let mut child = command
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .stdin(input)
        .stdout(output.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    let exit = loop {
        match child.try_wait() {
            Ok(Some(exit)) if exit.success() => break ProbeExit::Normal,
            Ok(Some(exit)) => break ProbeExit::Crash(exit.to_string()),
            Ok(None) if !cancel.requested() && start.elapsed() < limit => {
                thread::sleep(Duration::from_millis(15))
            }
            status => {
                // Never wait indefinitely on a failed termination request.
                child.kill()?;
                child.wait()?;
                status?;
                if cancel.requested() {
                    return Err(io::Error::other("Plug-in scan cancelled"));
                }
                break ProbeExit::Timeout;
            }
        }
    };
    output.rewind()?;
    let mut bytes = Vec::new();
    output.take(MAX_REPLY + 1).read_to_end(&mut bytes)?;
    Ok((bytes, exit))
}

pub(super) fn progress(event: Progress) {
    // Flush before entering the next native call. Timeout and crash paths
    // cannot rely on destructors or on a final reply from this process.
    if let Ok(message) = serde_json::to_string(&event) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "\nVELTO_PROGRESS {message}");
        let _ = out.flush();
    }
}

pub(super) fn stage(stage: ScanStage) {
    progress(Progress::Stage(stage));
}

fn module_format(path: &Path) -> Result<PluginFormat, String> {
    [PluginFormat::Vst3, PluginFormat::Clap, PluginFormat::Vst2]
        .into_iter()
        .find(|f| {
            path.is_absolute()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(f.extension()))
        })
        .ok_or_else(|| "Invalid module path".into())
}

pub(crate) fn probe_child() -> Result<(), String> {
    // SAFETY: process-local only. The parent classifies abnormal exits and enforces a deadline.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
    stage(ScanStage::Verifying);
    let result = inspect();
    println!(
        "\nVELTO_PLUGIN {}",
        serde_json::to_string(&result).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn inspect() -> Result<Scan, String> {
    let (path, hash): (PathBuf, String) =
        serde_json::from_reader(io::stdin().take(256 * 1024)).map_err(|e| e.to_string())?;
    let format = module_format(&path)?;
    let (binary, _lock, current) = discovery::open_binary(&path).map_err(|e| e.to_string())?;
    if hash != current {
        return Err("Plug-in module changed".into());
    }
    stage(ScanStage::Loading);
    match format {
        PluginFormat::Vst3 => factory::enumerate(&binary),
        PluginFormat::Clap => {
            let module = super::clap::Module::open_with_progress(&binary, stage)?;
            stage(ScanStage::Enumerating);
            let result = module.scan()?;
            stage(ScanStage::Unloading);
            Ok(result)
        }
        PluginFormat::Vst2 => super::host::vst2::scan(&binary).map(|classes| Scan {
            classes,
            discardable: false,
        }),
    }
}

#[test]
#[ignore = "Invoked only as a child process by the isolated factory tests"]
fn fixture_child() {
    probe_child().unwrap();
}

#[test]
fn defaults_list_only_dedicated_folders_and_preserve_format_scopes() {
    let roots = search_paths(
        Some(r"D:\User\Common".into()),
        Some(r"D:\Programs\Common Files".into()),
        Some(r"D:\Programs".into()),
        Some(r"D:\Programs (x86)".into()),
        Some(r"d:\PROGRAMS\common files\clap\;;E:\Extra;E:\extra;D:\Programs\VstPlugins".into()),
    );
    use PluginFormat::{Clap, Vst2, Vst3};
    assert_eq!(
        roots,
        [
            (r"D:\User\Common\VST3".into(), Vst3),
            (r"D:\User\Common\CLAP".into(), Clap),
            (r"D:\Programs\Common Files\VST3".into(), Vst3),
            (r"D:\Programs\Common Files\CLAP".into(), Clap),
            (r"D:\Programs (x86)\VstPlugins".into(), Vst2),
            (r"D:\Programs\Common Files\VST2".into(), Vst2),
            (r"D:\Programs\VstPlugins".into(), Vst2),
            (r"D:\Programs\Steinberg\VstPlugins".into(), Vst2),
            (r"E:\Extra".into(), Clap),
            (r"D:\Programs\VstPlugins".into(), Clap),
        ]
    );
    assert!(search_paths(None, None, None, None, None).is_empty());
    assert_eq!(module_format(Path::new(r"D:\x.DlL")), Ok(Vst2));
    assert_eq!(module_format(Path::new(r"D:\x.VST3")), Ok(Vst3));
    assert_eq!(module_format(Path::new(r"D:\x.clap")), Ok(Clap));
    assert!(module_format(Path::new(r"D:\x.vst2")).is_err());
    assert!(module_format(Path::new("relative.dll")).is_err());
}

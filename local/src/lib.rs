//! Local file identity and account boundaries shared by Manager and Engine.
use std::{
    env,
    path::{Path, PathBuf},
};

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub mod editor;
#[cfg(target_os = "macos")]
pub mod manager;
pub mod project_lock;
#[cfg(target_os = "macos")]
#[path = "user_data/macos.rs"]
pub mod user_data;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod user_data;

pub fn default_settings_path() -> PathBuf {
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

/// Session files belong to the outer package, even during crash recovery.
pub fn internal(path: &Path) -> bool {
    path.ancestors().any(|p| {
        p.file_name().is_some_and(|n| {
            n.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with(".veltopack.workspace")
        })
    })
}

/// Never publish user files into a disposable tree, including through a directory alias.
pub fn check_destination(path: &Path) -> Result<(), String> {
    if internal(path)
        || path
            .ancestors()
            .find_map(|p| p.canonicalize().ok())
            .is_some_and(|p| internal(&p))
    {
        return Err("Choose a destination outside the private package workspace.".into());
    }
    Ok(())
}

#[cfg(all(windows, target_arch = "x86_64"))]
// CREATE_NO_WINDOW and null standard streams still allow other inheritable
// handles through CreateProcess. Keep the caller's pipes in this process so
// readers see EOF when the short-lived command exits.
pub fn isolate_standard_pipes() -> std::result::Result<(), String> {
    use std::io;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation},
        Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType},
    };

    for handle in [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ] {
        // SAFETY: these borrowed handles are never closed or transferred.
        unsafe {
            if GetFileType(handle) == FILE_TYPE_PIPE
                && SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) == 0
            {
                return Err(format!(
                    "Cannot isolate the manager pipe: {}",
                    io::Error::last_os_error()
                ));
            }
        }
    }
    Ok(())
}

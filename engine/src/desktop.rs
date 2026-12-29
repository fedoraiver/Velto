//! Windows launcher channel and activation of the engine's own desktop child.
//! Both named pipe endpoints must be the same executable in the same logon.
use crate::{Call, identity::path_key, model::keyboard::editor, session::Session};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_CONNECTED, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM},
    Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_STATISTICS, TokenStatistics},
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
    },
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
            GetNamedPipeServerProcessId, PIPE_REJECT_REMOTE_CLIENTS,
        },
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
    },
};

const TIMEOUT: Duration = Duration::from_secs(2);
type Reply = Result<bool, String>;

// The studio uses "Velto · …" in both languages. Detached viewports use
// "Velto  /  …". The caption distinguishes windows only within the child.
fn studio_title(title: &[u16]) -> bool {
    let mut units = title.iter().copied();
    "Velto · "
        .encode_utf16()
        .all(|unit| units.next() == Some(unit))
}

pub(crate) fn focus(child: &std::process::Child) {
    struct Search {
        pid: u32,
        window: HWND,
    }

    unsafe extern "system" fn find(window: HWND, data: LPARAM) -> i32 {
        // EnumWindows invokes this callback synchronously with our search.
        let search = unsafe { &mut *(data as *mut Search) };
        let mut pid = 0;
        let mut title = [0u16; 32];
        unsafe {
            if GetWindowThreadProcessId(window, &mut pid) == 0
                || pid != search.pid
                || IsWindowVisible(window) == 0
                || !GetWindow(window, GW_OWNER).is_null()
            {
                return 1;
            }
            GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
        }
        if studio_title(&title) {
            search.window = window;
            return 0;
        }
        1
    }

    let mut search = Search {
        pid: child.id(),
        window: ptr::null_mut(),
    };
    // Keep the child handle alive and recheck ownership after enumeration.
    // Windows can decline a foreground request from a background process.
    unsafe {
        EnumWindows(Some(find), ptr::from_mut(&mut search) as LPARAM);
        let window = search.window;
        let mut pid = 0;
        if !window.is_null() && GetWindowThreadProcessId(window, &mut pid) != 0 && pid == search.pid
        {
            if IsIconic(window) != 0 {
                ShowWindowAsync(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Launch {
    build: String,
    project: [u8; 32],
    settings: [u8; 32],
    permissions: [u8; 32],
    pub(crate) manifest: Option<String>,
}

impl Launch {
    pub(crate) fn new(
        path: &Path,
        config: &Path,
        permissions: &serde_json::Value,
    ) -> Result<Self, String> {
        let config = std::path::absolute(config).map_err(|e| e.to_string())?;
        Ok(Self {
            build: crate::model::build_info()["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or("No build ID available.")?
                .to_owned(),
            project: path_key(path),
            settings: path_key(&config),
            permissions: Sha256::digest(permissions.to_string()).into(),
            manifest: None,
        })
    }

    fn check(&self, requested: &Self) -> Result<(), String> {
        if self.build != requested.build {
            return Err("The engine build changed. Run the launcher again.".into());
        }
        if self.settings != requested.settings {
            return Err("The engine uses a different settings file.".into());
        }
        if self.permissions != requested.permissions {
            return Err("The engine has different permissions or launch options. Match the action manifest, audio and MIDI approvals, media and plug-in directories.".into());
        }
        Ok(())
    }
}

pub(crate) struct Request {
    port: u16,
    project: [u8; 32],
    manifest: Option<String>,
    expires: Instant,
    response: mpsc::Sender<Reply>,
}

impl Request {
    pub(crate) fn handle(self, session: &mut Session) {
        if Instant::now() < self.expires {
            let _ = self.response.send(session.reopen_desktop(
                self.port,
                &self.project,
                self.manifest.as_deref(),
            ));
        }
    }
}

fn name(port: u16, pid: u32) -> String {
    format!(r"\\.\pipe\Velto.Desktop.v1.{port}.{pid}")
}

fn identity(process: HANDLE) -> io::Result<(Vec<u16>, u32, i32)> {
    let mut image = vec![0u16; 32768];
    let mut size = image.len() as u32;
    let mut token = ptr::null_mut();
    let mut stats = TOKEN_STATISTICS::default();
    // The process stays open for both queries. Successful OpenProcessToken
    // transfers a new handle. All lengths are in the native API's units.
    unsafe {
        if QueryFullProcessImageNameW(process, 0, image.as_mut_ptr(), &mut size) == 0
            || OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0
        {
            return Err(io::Error::last_os_error());
        }
        image.truncate(size as usize);
        let token = OwnedHandle::from_raw_handle(token);
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenStatistics,
            ptr::from_mut(&mut stats).cast(),
            size_of::<TOKEN_STATISTICS>() as u32,
            &mut size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok((
        image,
        stats.AuthenticationId.LowPart,
        stats.AuthenticationId.HighPart,
    ))
}

fn verify_peer(pipe: &File, expected_server: Option<u32>) -> io::Result<()> {
    let mut pid = 0;
    // Ask the kernel for the process on this connected handle. The PID in
    // status is only a consistency check, never the authority to open a GUI.
    unsafe {
        let ok = if expected_server.is_some() {
            GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid)
        } else {
            GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid)
        };
        if ok == 0 || expected_server.is_some_and(|expected| expected != pid) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = OwnedHandle::from_raw_handle(process);
        if identity(process.as_raw_handle())? != identity(GetCurrentProcess())? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

pub(crate) fn reopen(port: u16, pid: u32, launch: Launch) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(exchange(port, pid, &launch));
    });
    let opened = rx
        .recv_timeout(TIMEOUT + Duration::from_secs(1))
        .map_err(|_| "The private desktop channel timed out.")?
        .map_err(|_| "Cannot verify a matching Velto --desktop engine from this build directory and Windows logon.")??;
    if opened {
        println!("Reopened the Velto desktop.");
    } else {
        println!("The Velto desktop is already open.");
    }
    Ok(())
}

fn exchange(port: u16, pid: u32, launch: &Launch) -> io::Result<Reply> {
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(name(port, pid))?;
    verify_peer(&pipe, Some(pid))?;
    editor::write(&mut pipe, launch)?;
    editor::read(&mut pipe)
}

pub(crate) fn listen(port: u16, launch: Launch, tx: mpsc::SyncSender<Call>) -> io::Result<()> {
    let name: Vec<_> = name(port, std::process::id())
        .encode_utf16()
        .chain([0])
        .collect();
    // One local instance, held for the lifetime of the bound TCP listener.
    // The name is NUL-terminated and the File takes ownership on success.
    let mut pipe = unsafe {
        let handle = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS,
            1,
            4096,
            4096,
            0,
            ptr::null(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        File::from_raw_handle(handle)
    };
    thread::Builder::new()
        .name("desktop-reopen".into())
        .spawn(move || {
            loop {
                let handle = pipe.as_raw_handle();
                // A client can connect between creation and ConnectNamedPipe.
                if unsafe { ConnectNamedPipe(handle, ptr::null_mut()) } != 0
                    || io::Error::last_os_error().raw_os_error()
                        == Some(ERROR_PIPE_CONNECTED as i32)
                {
                    let _ = respond(&mut pipe, port, &launch, &tx);
                }
                unsafe { DisconnectNamedPipe(handle) };
            }
        })?;
    Ok(())
}

fn respond(
    pipe: &mut File,
    port: u16,
    launch: &Launch,
    tx: &mpsc::SyncSender<Call>,
) -> io::Result<()> {
    verify_peer(pipe, None)?;
    let requested: Launch = editor::read(pipe)?;
    let result = launch.check(&requested).and_then(|()| {
        let (response, result) = mpsc::channel();
        let request = Request {
            port,
            project: requested.project,
            manifest: requested.manifest,
            expires: Instant::now() + TIMEOUT,
            response,
        };
        tx.try_send(Call::Reopen(request))
            .map_err(|_| "The engine is busy.")?;
        result
            .recv_timeout(TIMEOUT)
            .map_err(|_| "The engine did not respond.")?
    });
    editor::write(pipe, &result)?;
    // DisconnectNamedPipe discards any unread bytes.
    pipe.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn managed_desktop_ignores_detached_panels_and_unrelated_captions() {
        let studio = |text: &str| studio_title(&text.encode_utf16().collect::<Vec<_>>());
        assert!(studio("Velto · GUI + Engine"));
        assert!(studio("Velto · GUI"));
        assert!(!studio("Velto  /  Mixer"));
        assert!(!studio("Velto"));
        assert!(!studio("Other · GUI"));
    }

    #[test]
    fn desktop_launch_checks_build_settings_and_approvals_without_sending_paths() {
        let make = |config: &str, options| {
            Launch::new(Path::new("private.velto"), Path::new(config), &options).unwrap()
        };
        let options = json!(["trusted.json", true, false, ["port"], ["samples"], []]);
        let launch = make("preferences.json", options.clone());
        let encoded = serde_json::to_string(&launch).unwrap();
        for private in [
            "private.velto",
            "preferences.json",
            "trusted.json",
            "samples",
        ] {
            assert!(!encoded.contains(private));
        }
        let mut matching: Launch = serde_json::from_str(&encoded).unwrap();
        launch.check(&matching).unwrap();
        matching.build.push_str("-other");
        assert!(launch.check(&matching).unwrap_err().contains("build"));
        assert!(
            launch
                .check(&make("other.json", options.clone()))
                .unwrap_err()
                .contains("settings")
        );
        for i in 0..6 {
            let mut different = options.clone();
            different[i] = json!(null);
            assert!(
                launch
                    .check(&make("preferences.json", different))
                    .unwrap_err()
                    .contains("permissions")
            );
        }
    }
}

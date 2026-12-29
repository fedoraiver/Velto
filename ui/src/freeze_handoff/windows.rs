//! Reserve one local pipe before opening the package so even a fast desktop
//! can probe exactly once. The project ID is a discovery hint, never authority.
mod peer;

use super::{Intent, Offer, new_desktop};
use peer::Identity;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    ptr,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_NO_DATA, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
    },
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, PIPE_NOWAIT, PIPE_READMODE_MESSAGE,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PeekNamedPipe, SetNamedPipeHandleState,
        },
        SystemInformation::GetTickCount64,
    },
};

const LIMIT: usize = 128 * 1024;
const DELIVERY_MS: u64 = 15_000;
// Include the manager's build check and request timeouts. A suspended sender
// must not grant a fresh delivery window after an old launch resumes.
const MAX_AGE_MS: u64 = 35_000 + DELIVERY_MS;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    build: Value,
    expires_ms: u64,
    intent: Intent,
}

fn name(project_id: &str) -> String {
    format!(r"\\.\pipe\Velto.Freeze.v1.{project_id}")
}

fn listen(me: &Identity, project_id: &str) -> io::Result<File> {
    let name: Vec<_> = name(project_id).encode_utf16().chain([0]).collect();
    let acl: Vec<_> = format!("D:P(A;;GA;;;{})", me.user)
        .encode_utf16()
        .chain([0])
        .collect();
    let mut descriptor = ptr::null_mut();
    // The kernel copies the user-only DACL on creation. Neither end is inherited.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            acl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let handle = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS | PIPE_NOWAIT | PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE,
            1,
            LIMIT as u32,
            128,
            0,
            &security,
        );
        let result = if handle == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(File::from_raw_handle(handle))
        };
        LocalFree(descriptor);
        result
    }
}

fn pause(deadline: Instant) -> io::Result<()> {
    if Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    thread::sleep(Duration::from_millis(10));
    Ok(())
}

fn connect(pipe: &File, deadline: Instant) -> io::Result<()> {
    // PIPE_NOWAIT can first report success when entering listening state.
    loop {
        if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), ptr::null_mut()) } == 0 {
            let error = io::Error::last_os_error();
            match error.raw_os_error().map(|e| e as u32) {
                Some(ERROR_PIPE_CONNECTED) => return Ok(()),
                Some(ERROR_PIPE_LISTENING) => (),
                _ => return Err(error),
            }
        }
        pause(deadline)?;
    }
}

// One bounded message each way. Never retry a partial write as a new message.
fn send(pipe: &mut File, value: &impl Serialize) -> io::Result<()> {
    let data = serde_json::to_vec(value)?;
    if data.len() > LIMIT || pipe.write(&data)? != data.len() {
        return Err(io::Error::other("Incomplete freeze handoff message."));
    }
    Ok(())
}

fn read<T: DeserializeOwned>(pipe: &mut File, deadline: Instant) -> io::Result<T> {
    let mut data = vec![0; LIMIT];
    while Instant::now() < deadline {
        match pipe.read(&mut data) {
            Ok(0) => {
                // An empty nonblocking read can also mean the peer disconnected.
                if unsafe {
                    PeekNamedPipe(
                        pipe.as_raw_handle(),
                        ptr::null_mut(),
                        0,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                    )
                } == 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(n) => return Ok(serde_json::from_slice(&data[..n])?),
            Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA as i32) => (),
            Err(e) => return Err(e),
        }
        pause(deadline)?;
    }
    Err(io::ErrorKind::TimedOut.into())
}

pub(super) fn open(intent: Intent) -> Result<(), String> {
    let me = Identity::current().map_err(|e| e.to_string())?;
    let pipe = listen(&me, &intent.project_id)
        .map_err(|e| format!("Cannot reserve the freeze handoff: {e}"))?;
    let cutoff = unsafe { GetTickCount64() } + MAX_AGE_MS;
    let start = peer::now();
    let status = velto_protocol::manager::request(intent.request())?;
    let end = peer::now();
    let pid = intent
        .engine_pid(&status)
        .ok_or("Unexpected package desktop response.")?;
    deliver(&me, pipe, intent, pid, start..=end, cutoff)
        .map_err(|e| format!("The package opened but the freeze handoff failed: {e}"))
}

fn deliver(
    me: &Identity,
    mut pipe: File,
    intent: Intent,
    pid: u32,
    request: std::ops::RangeInclusive<u64>,
    cutoff: u64,
) -> io::Result<()> {
    let now = unsafe { GetTickCount64() };
    let expires_ms = cutoff.min(now + DELIVERY_MS);
    let deadline = Instant::now() + Duration::from_millis(expires_ms.saturating_sub(now));
    let engine = me.engine(pid)?;
    if engine.created <= *request.start() {
        return Err(io::Error::other("The package was already open."));
    }
    connect(&pipe, deadline)?;
    let desktop = me.desktop(&pipe, false)?;
    if !new_desktop(
        request,
        (pid, engine.created),
        (desktop.parent()?, desktop.created),
    ) {
        return Err(io::Error::other(
            "The desktop does not belong to the new session.",
        ));
    }
    engine.check_alive()?;
    desktop.check_alive()?;
    if unsafe { GetTickCount64() } >= expires_ms {
        return Err(io::ErrorKind::TimedOut.into());
    }
    send(
        &mut pipe,
        &Message {
            build: velto_protocol::build_info(),
            expires_ms,
            intent,
        },
    )?;
    if !read::<bool>(&mut pipe, deadline)? {
        return Err(io::Error::other(
            "The new desktop rejected the freeze request.",
        ));
    }
    Ok(())
}

pub(super) fn receive(ctx: egui::Context, id: String) -> Option<mpsc::Receiver<Offer>> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("freeze-handoff".into())
        .spawn(move || {
            // A missing pipe is the ordinary package-open path. Never retry discovery.
            let _ = probe(&ctx, &id, tx);
            ctx.request_repaint();
        })
        .ok()?;
    Some(rx)
}

fn probe(ctx: &egui::Context, id: &str, tx: mpsc::Sender<Offer>) -> io::Result<()> {
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(name(id))?;
    let sender = Identity::current()?.desktop(&pipe, true)?;
    let mode = PIPE_NOWAIT | PIPE_READMODE_MESSAGE;
    if unsafe { SetNamedPipeHandleState(pipe.as_raw_handle(), &mode, ptr::null(), ptr::null()) }
        == 0
    {
        return Err(io::Error::last_os_error());
    }
    // The receiver can connect before open_session has returned to the sender.
    let message: Message = read(&mut pipe, Instant::now() + Duration::from_secs(35))?;
    sender.check_alive()?;
    let remaining = message
        .expires_ms
        .saturating_sub(unsafe { GetTickCount64() });
    if message.build != velto_protocol::build_info() || !(1..=DELIVERY_MS).contains(&remaining) {
        return send(&mut pipe, &false);
    }
    let expires = Instant::now() + Duration::from_millis(remaining);
    let (accepted, result) = mpsc::channel();
    if tx
        .send(Offer {
            intent: message.intent,
            expires,
            accepted,
        })
        .is_err()
    {
        return send(&mut pipe, &false);
    }
    ctx.request_repaint();
    let ok = result
        .recv_timeout(expires.saturating_duration_since(Instant::now()))
        .unwrap_or(false);
    send(&mut pipe, &ok)
}

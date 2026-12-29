//! One local, user-only, first-instance pipe doubles as the manager election.
//! A single request completes (including startup and registration) before the
//! next client connects. No command is retried once it has been sent.
use super::{Error, Request, Result, peer::Identity};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
        ERROR_PIPE_LISTENING, INVALID_HANDLE_VALUE, LocalFree,
    },
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
    },
    System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_NOWAIT,
        PIPE_REJECT_REMOTE_CLIENTS, PeekNamedPipe, SetNamedPipeHandleState,
    },
};

const IDLE: Duration = Duration::from_secs(30);
const HANDSHAKE: Duration = Duration::from_secs(4);
const TIMEOUT: Duration = Duration::from_secs(60);
const LIMIT: usize = 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    build: Value,
    request: Request,
}

fn name(me: &Identity) -> String {
    format!(r"\\.\pipe\Velto.Manager.v1.{}", me.user)
}

fn listen(me: &Identity) -> io::Result<File> {
    listen_at(me, &name(me))
}

fn listen_at(me: &Identity, endpoint: &str) -> io::Result<File> {
    let name: Vec<_> = endpoint.encode_utf16().chain([0]).collect();
    let acl: Vec<_> = format!("D:P(A;;GA;;;{})", me.user)
        .encode_utf16()
        .chain([0])
        .collect();
    let mut descriptor = ptr::null_mut();
    // Windows copies the protected DACL during creation. No handle is inherited.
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
            PIPE_REJECT_REMOTE_CLIENTS | PIPE_NOWAIT,
            1,
            65536,
            65536,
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

// Nonblocking byte mode on both ends. Each frame has one reply, so a peer
// cannot send a second frame until after the first has been read.
fn send(pipe: &mut File, value: &impl Serialize) -> io::Result<()> {
    let mut frame = serde_json::to_vec(value)?;
    frame.push(b'\n');
    if frame.len() > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let deadline = Instant::now() + HANDSHAKE;
    let mut rest = frame.as_slice();
    while !rest.is_empty() {
        match pipe.write(rest)? {
            0 => pause(deadline)?,
            n => rest = &rest[n..],
        }
    }
    Ok(())
}

fn receive<T: DeserializeOwned>(pipe: &mut File, timeout: Duration) -> io::Result<T> {
    let deadline = Instant::now() + timeout;
    let mut frame = Vec::new();
    let mut buf = [0; 8192];
    while frame.len() < LIMIT && Instant::now() < deadline {
        match pipe.read(&mut buf) {
            Ok(0) => {
                // A nonblocking byte pipe can report a successful empty read while
                // the other end is still preparing its first frame. Probe without
                // consuming bytes to distinguish it from a disconnected peer.
                let mut available = 0;
                let connected = unsafe {
                    PeekNamedPipe(
                        pipe.as_raw_handle(),
                        ptr::null_mut(),
                        0,
                        ptr::null_mut(),
                        &mut available,
                        ptr::null_mut(),
                    )
                };
                if connected == 0 {
                    return Err(io::Error::last_os_error());
                }
                if available == 0 {
                    pause(deadline)?;
                }
            }
            Ok(n) => {
                frame.extend_from_slice(&buf[..n]);
                if frame.last() == Some(&b'\n') && frame.len() <= LIMIT {
                    return Ok(serde_json::from_slice(&frame)?);
                }
            }
            Err(e) if e.raw_os_error() == Some(ERROR_NO_DATA as i32) => pause(deadline)?,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(
        "Manager reply timed out or exceeded the size limit.",
    ))
}

fn respond(
    pipe: &mut File,
    me: &Identity,
    serve: &mut impl FnMut(Request) -> Value,
) -> io::Result<()> {
    let _peer = me.pipe_peer(pipe, false)?;
    let build = crate::model::build_info();
    send(pipe, &build)?;
    let envelope: Envelope = receive(pipe, HANDSHAKE)?;
    let answer = if envelope.build == build {
        serve(envelope.request)
    } else {
        Error::build().reply()
    };
    send(pipe, &answer)?;
    // DisconnectNamedPipe discards unread bytes. A bounded acknowledgement
    // avoids blocking the only instance in FlushFileBuffers on a lost client.
    receive::<()>(pipe, HANDSHAKE)
}

pub fn run(me: &Identity) -> Result<()> {
    let mut pipe = listen(me)?;
    let mut directory = super::Directory::load(me)?;
    let mut idle = Instant::now();
    let handle = pipe.as_raw_handle();
    loop {
        // In nonblocking mode a successful call puts a disconnected instance
        // back into listening state. ERROR_PIPE_CONNECTED means a peer won.
        if unsafe { ConnectNamedPipe(handle, ptr::null_mut()) } != 0 {
            continue;
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error().map(|n| n as u32) {
            Some(ERROR_PIPE_LISTENING) => {
                if idle.elapsed() >= IDLE {
                    return Ok(());
                }
                thread::sleep(Duration::from_millis(30));
                continue;
            }
            Some(ERROR_PIPE_CONNECTED) => {
                let _ = respond(&mut pipe, me, &mut |request| {
                    let reply = super::reply(directory.handle(request));
                    idle = Instant::now();
                    reply
                });
            }
            Some(ERROR_NO_DATA) => (),
            _ => return Err(e.into()),
        }
        if unsafe { DisconnectNamedPipe(handle) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
    }
}

pub fn exchange(request: Request) -> Result<Value> {
    let me = Identity::current()?;
    let deadline = Instant::now() + TIMEOUT;
    let mut started = false;
    let mut pipe = loop {
        match OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(name(&me))
        {
            Ok(pipe) => break pipe,
            Err(e) => match e.raw_os_error().map(|n| n as u32) {
                Some(ERROR_FILE_NOT_FOUND) => {
                    if !started {
                        super::engine_command()?.arg("--manager").spawn()?;
                        started = true;
                    }
                }
                Some(ERROR_PIPE_BUSY) => (),
                _ => return Err(e.into()),
            },
        }
        pause(deadline)?;
    };
    let _peer = me.pipe_peer(&pipe, true)?;
    if unsafe {
        SetNamedPipeHandleState(pipe.as_raw_handle(), &PIPE_NOWAIT, ptr::null(), ptr::null())
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    let build: Value = receive(&mut pipe, HANDSHAKE)?;
    if build != crate::model::build_info() {
        return Err(Error::build());
    }
    send(&mut pipe, &Envelope { build, request })?;
    let answer: Value = receive(&mut pipe, TIMEOUT)?;
    let _ = send(&mut pipe, &());
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connected_empty_pipe_waits_for_delayed_frames_in_both_directions() {
        let me = Identity::current().unwrap();
        let endpoint = format!(
            r"\\.\pipe\Velto.Manager.Test.{}.{}",
            std::process::id(),
            rand::random::<u64>()
        );
        let mut server = listen_at(&me, &endpoint).unwrap();
        let mut client = OpenOptions::new()
            .read(true)
            .write(true)
            .open(endpoint)
            .unwrap();
        let error = unsafe {
            SetNamedPipeHandleState(
                client.as_raw_handle(),
                &PIPE_NOWAIT,
                ptr::null(),
                ptr::null(),
            )
        };
        assert_ne!(error, 0);
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            send(&mut server, &"ready").unwrap();
            let request: String = receive(&mut server, HANDSHAKE).unwrap();
            assert_eq!(request, "list_sessions");
            send(&mut server, &"done").unwrap();
            receive::<()>(&mut server, HANDSHAKE).unwrap();
        });
        assert_eq!(receive::<String>(&mut client, HANDSHAKE).unwrap(), "ready");
        thread::sleep(Duration::from_millis(50));
        send(&mut client, &"list_sessions").unwrap();
        assert_eq!(receive::<String>(&mut client, HANDSHAKE).unwrap(), "done");
        send(&mut client, &()).unwrap();
        worker.join().unwrap();
        assert!(receive::<Value>(&mut client, HANDSHAKE).is_err());
    }
}

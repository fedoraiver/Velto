//! The pipe name and TCP port are discovery hints. The kernel identifies both peers.
use std::{
    ffi::OsString,
    fs::File,
    io,
    mem::size_of_val,
    net::{Ipv4Addr, TcpStream},
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, LocalFree,
        WAIT_TIMEOUT,
    },
    NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP_STATE_ESTAB, MIB_TCPROW_OWNER_PID,
        TCP_TABLE_OWNER_PID_CONNECTIONS,
    },
    Networking::WinSock::AF_INET,
    Security::{
        Authorization::ConvertSidToStringSidW, GetTokenInformation, SECURITY_MAX_SID_SIZE,
        SID_AND_ATTRIBUTES, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TokenIntegrityLevel, TokenUser,
    },
    System::{
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        Threading::{
            GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
            WaitForSingleObject,
        },
    },
};

fn sid(token: &OwnedHandle, class: TOKEN_INFORMATION_CLASS) -> io::Result<String> {
    // TokenUser and TokenIntegrityLevel both start with SID_AND_ATTRIBUTES.
    // The SID points back into this pointer-aligned variable-length buffer.
    let mut storage = [0usize;
        (size_of::<SID_AND_ATTRIBUTES>() + SECURITY_MAX_SID_SIZE as usize)
            .div_ceil(size_of::<usize>())];
    let mut size = 0;
    let mut text = ptr::null_mut();
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            class,
            storage.as_mut_ptr().cast(),
            size_of_val(&storage) as u32,
            &mut size,
        ) == 0
            || ConvertSidToStringSidW(
                (*storage.as_ptr().cast::<SID_AND_ATTRIBUTES>()).Sid,
                &mut text,
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        // ConvertSidToStringSidW returns a NUL-terminated, LocalAlloc-owned string.
        let mut n = 0;
        while *text.add(n) != 0 {
            n += 1;
        }
        let result = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        LocalFree(text.cast());
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Identity {
    pub user: String,
    integrity: String,
    image: OsString,
}

impl Identity {
    pub fn current() -> io::Result<Self> {
        Self::query(unsafe { GetCurrentProcess() })
    }

    fn query(process: HANDLE) -> io::Result<Self> {
        let mut image = vec![0; 32768];
        let mut size = image.len() as u32;
        let mut token = ptr::null_mut();
        // Keep both queries on the same process handle. Own the new token handle.
        let token = unsafe {
            if QueryFullProcessImageNameW(process, 0, image.as_mut_ptr(), &mut size) == 0
                || OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0
            {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(token)
        };
        Ok(Self {
            image: OsString::from_wide(&image[..size as usize]),
            user: sid(&token, TokenUser)?,
            integrity: sid(&token, TokenIntegrityLevel)?,
        })
    }

    pub fn pipe_peer(&self, pipe: &File, server: bool) -> io::Result<OwnedHandle> {
        let mut pid = 0;
        let ok = unsafe {
            if server {
                GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid)
            } else {
                GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid)
            }
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        self.verify(process(pid)?, false)
    }

    pub fn verify_engine(&self, handle: OwnedHandle) -> io::Result<OwnedHandle> {
        self.verify(handle, true)
    }

    fn accepts(&self, peer: &Self, engine: bool) -> bool {
        if engine {
            self.user == peer.user
                && self.integrity == peer.integrity
                && std::path::Path::new(&self.image)
                    .with_file_name(super::ENGINE)
                    .as_os_str()
                    == peer.image
        } else {
            self == peer
        }
    }

    fn verify(&self, handle: OwnedHandle, engine: bool) -> io::Result<OwnedHandle> {
        if !self.accepts(&Self::query(handle.as_raw_handle())?, engine) || !running(&handle)? {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(handle)
    }
}

fn process(pid: u32) -> io::Result<OwnedHandle> {
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedHandle::from_raw_handle(handle))
    }
}

pub fn created(process: &impl AsRawHandle) -> io::Result<u64> {
    let mut start = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe {
        GetProcessTimes(
            process.as_raw_handle(),
            &mut start,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
}

fn running(process: &OwnedHandle) -> io::Result<bool> {
    match unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } {
        WAIT_TIMEOUT => Ok(true),
        0 => Ok(false),
        _ => Err(io::Error::last_os_error()),
    }
}

// Discard a registration only on confirmed exit or PID reuse. A temporary
// failure to query the process must never authorize a replacement.
pub fn original(pid: u32, start: u64) -> io::Result<Option<OwnedHandle>> {
    let handle = match process(pid) {
        Err(e) if e.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) => return Ok(None),
        result => result?,
    };
    Ok((running(&handle)? && created(&handle)? == start).then_some(handle))
}

fn owns(row: &MIB_TCPROW_OWNER_PID, pid: u32, port: u16, client: u16) -> bool {
    let addr = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());
    row.dwState == MIB_TCP_STATE_ESTAB as u32
        && row.dwOwningPid == pid
        && row.dwLocalAddr == addr
        && row.dwRemoteAddr == addr
        && u16::from_be(row.dwLocalPort as u16) == port
        && u16::from_be(row.dwRemotePort as u16) == client
}

// Check the server side of this exact established connection before sending
// a credential. Looking up a listening port before connect would race reuse.
pub fn check_connection(stream: &TcpStream, pid: u32) -> io::Result<()> {
    let client = stream.local_addr()?.port();
    let port = stream.peer_addr()?.port();
    let mut bytes = 16384u32;
    for _ in 0..4 {
        let mut storage = vec![0u32; (bytes as usize).div_ceil(4)];
        let code = unsafe {
            GetExtendedTcpTable(
                storage.as_mut_ptr().cast(),
                &mut bytes,
                0,
                u32::from(AF_INET),
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            )
        };
        if code == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        // MIB_TCPTABLE_OWNER_PID starts with a DWORD count. Its variable
        // array consists solely of DWORD fields, with the same alignment.
        let count = storage[0] as usize;
        if count <= size_of_val(&storage[1..]) / size_of::<MIB_TCPROW_OWNER_PID>() {
            let rows = unsafe { std::slice::from_raw_parts(storage[1..].as_ptr().cast(), count) };
            if rows.iter().any(|row| owns(row, pid, port, client)) {
                return Ok(());
            }
        }
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Err(io::Error::other(
        "The TCP connection table changed during verification.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_and_engine_images_are_distinct_and_require_the_same_account_and_integrity() {
        let identity = |path: &str| Identity {
            user: "one".into(),
            integrity: "medium".into(),
            image: path.into(),
        };
        let manager = identity(r"C:\Velto\velto-manager.exe");
        let mut engine = identity(r"C:\Velto\velto-engine.exe");
        assert!(manager.accepts(&manager, false));
        assert!(!manager.accepts(&manager, true));
        assert!(manager.accepts(&engine, true));
        assert!(!manager.accepts(&engine, false));
        assert!(!manager.accepts(&identity(r"C:\Other\velto-engine.exe"), true));
        engine.user = "two".into();
        assert!(!manager.accepts(&engine, true));
        engine.user = "one".into();
        engine.integrity = "high".into();
        assert!(!manager.accepts(&engine, true));
    }

    #[test]
    fn a_reused_listener_or_another_connection_cannot_receive_the_token() {
        let row = MIB_TCPROW_OWNER_PID {
            dwState: MIB_TCP_STATE_ESTAB as u32,
            dwOwningPid: 42,
            dwLocalAddr: u32::from_ne_bytes([127, 0, 0, 1]),
            dwRemoteAddr: u32::from_ne_bytes([127, 0, 0, 1]),
            dwLocalPort: 49152u16.to_be().into(),
            dwRemotePort: 50000u16.to_be().into(),
        };
        assert!(owns(&row, 42, 49152, 50000));
        assert!(!owns(&row, 43, 49152, 50000));
        assert!(!owns(&row, 42, 49152, 50001));
        assert!(!owns(&row, 42, 50000, 49152));
        assert!(!owns(
            &MIB_TCPROW_OWNER_PID {
                dwRemoteAddr: 0,
                ..row
            },
            42,
            49152,
            50000
        ));
    }
}

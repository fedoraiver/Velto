//! Authenticate both pipe ends using the kernel's process IDs. Keep the
//! verified handles open through the exchange, including the engine handle.
use std::{
    ffi::OsString,
    fs::File,
    io,
    mem::size_of_val,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_TIMEOUT},
    Security::{
        Authorization::ConvertSidToStringSidW, GetTokenInformation, SECURITY_MAX_SID_SIZE,
        SID_AND_ATTRIBUTES, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TokenIntegrityLevel, TokenUser,
    },
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        SystemInformation::GetSystemTimePreciseAsFileTime,
        Threading::{
            GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
            WaitForSingleObject,
        },
    },
};

fn sid(token: &OwnedHandle, class: TOKEN_INFORMATION_CLASS) -> io::Result<String> {
    // TokenUser and TokenIntegrityLevel start with a SID_AND_ATTRIBUTES
    // pointing into the same pointer-aligned buffer.
    let mut data = [0usize;
        (size_of::<SID_AND_ATTRIBUTES>() + SECURITY_MAX_SID_SIZE as usize)
            .div_ceil(size_of::<usize>())];
    let mut size = 0;
    let mut text = ptr::null_mut();
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            class,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut size,
        ) == 0
            || ConvertSidToStringSidW((*data.as_ptr().cast::<SID_AND_ATTRIBUTES>()).Sid, &mut text)
                == 0
        {
            return Err(io::Error::last_os_error());
        }
        // ConvertSidToStringSidW returns a NUL-terminated LocalAlloc string.
        let mut n = 0;
        while *text.add(n) != 0 {
            n += 1;
        }
        let result = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        LocalFree(text.cast());
        Ok(result)
    }
}

#[derive(PartialEq)]
pub(super) struct Identity {
    pub user: String,
    integrity: String,
    image: PathBuf,
}

impl Identity {
    pub fn current() -> io::Result<Self> {
        Self::query(unsafe { GetCurrentProcess() })
    }

    fn query(process: HANDLE) -> io::Result<Self> {
        let mut image = vec![0; 32768];
        let mut len = image.len() as u32;
        let mut token = ptr::null_mut();
        // Both queries borrow the same process handle. Only the new token is owned.
        let token = unsafe {
            if QueryFullProcessImageNameW(process, 0, image.as_mut_ptr(), &mut len) == 0
                || OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0
            {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(token)
        };
        Ok(Self {
            user: sid(&token, TokenUser)?,
            integrity: sid(&token, TokenIntegrityLevel)?,
            image: OsString::from_wide(&image[..len as usize]).into(),
        })
    }

    pub fn engine(&self, pid: u32) -> io::Result<Process> {
        let sibling = Identity {
            user: self.user.clone(),
            integrity: self.integrity.clone(),
            image: self.image.with_file_name("velto-engine.exe"),
        };
        sibling.verify(pid)
    }

    pub fn desktop(&self, pipe: &File, server: bool) -> io::Result<Process> {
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
        self.verify(pid)
    }

    fn verify(&self, pid: u32) -> io::Result<Process> {
        if pid == std::process::id() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        // OpenProcess returns a new, non-inheritable handle or NULL.
        let handle = unsafe {
            let handle = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            );
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            OwnedHandle::from_raw_handle(handle)
        };
        if Self::query(handle.as_raw_handle())? != *self {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut start = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if unsafe {
            GetProcessTimes(
                handle.as_raw_handle(),
                &mut start,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        let process = Process {
            handle,
            pid,
            created: ticks(start),
        };
        process.check_alive()?;
        Ok(process)
    }
}

pub(super) struct Process {
    handle: OwnedHandle,
    pid: u32,
    pub created: u64,
}

impl Process {
    pub fn check_alive(&self) -> io::Result<()> {
        if unsafe { WaitForSingleObject(self.handle.as_raw_handle(), 0) } != WAIT_TIMEOUT {
            return Err(io::ErrorKind::NotConnected.into());
        }
        Ok(())
    }

    pub fn parent(&self) -> io::Result<u32> {
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        // The snapshot handle owns the enumeration. The target remains pinned.
        unsafe {
            let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let snapshot = OwnedHandle::from_raw_handle(raw);
            let mut ok = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
            while ok != 0 {
                if entry.th32ProcessID == self.pid {
                    return Ok(entry.th32ParentProcessID);
                }
                ok = Process32NextW(snapshot.as_raw_handle(), &mut entry);
            }
            Err(io::Error::last_os_error())
        }
    }
}

fn ticks(time: FILETIME) -> u64 {
    u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime)
}

pub(super) fn now() -> u64 {
    let mut time = FILETIME::default();
    unsafe { GetSystemTimePreciseAsFileTime(&mut time) };
    ticks(time)
}

use super::Identity;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::File,
    io,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ALREADY_EXISTS, ERROR_HANDLE_EOF, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER,
        ERROR_NOT_SUPPORTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, SetLastError,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ID_INFO, FileIdInfo, FindClose, FindFirstFileNameW,
        FindNextFileNameW, GetFileInformationByHandle, GetFileInformationByHandleEx,
        GetFinalPathNameByHandleW, VOLUME_NAME_NONE,
    },
    System::Threading::CreateMutexW,
};

pub(super) type Guard = OwnedHandle;

pub(super) fn reserve(key: &str) -> io::Result<Guard> {
    // Use object existence, not thread ownership. This also rejects a second
    // acquisition on the same thread and lets the session move between threads.
    let name: Vec<_> = format!(r"Global\Velto.Project.v1.{key}")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: The name is terminated. Null security attributes make the handle
    // non-inheritable. The kernel removes the object when its last handle closes.
    unsafe {
        SetLastError(0);
        let handle = CreateMutexW(ptr::null(), 0, name.as_ptr());
        let error = GetLastError();
        if handle.is_null() {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        let guard = OwnedHandle::from_raw_handle(handle);
        if error == ERROR_ALREADY_EXISTS {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(guard)
    }
}

// Both the normalized name and the hard-link enumeration use volume-relative
// paths. Drive letters, mount points and redirected directories can differ.
fn path_key(volume: u64, name: &[u16]) -> String {
    // Preserve the filesystem's normalized spelling, including unpaired UTF-16
    // units. Unicode case expansion could merge different on-disk names.
    let name = OsString::from_wide(name.strip_prefix(&[b'\\' as u16]).unwrap_or(name));
    let key = Sha256::digest(name.as_encoded_bytes().to_ascii_lowercase());
    format!("path-{volume:x}-{key:x}")
}

pub(super) fn identify(path: &Path) -> io::Result<Identity> {
    let file = File::open(path)?;
    let handle = file.as_raw_handle();
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let mut id = FILE_ID_INFO::default();
    let mut name = vec![0u16; 32768];
    // SAFETY: The open file outlives these queries. The two information buffers
    // use the requested layouts, and the path capacity is in UTF-16 code units.
    unsafe {
        if GetFileInformationByHandle(handle, &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        let (volume, index) = if GetFileInformationByHandleEx(
            handle,
            FileIdInfo,
            (&raw mut id).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        ) != 0
        {
            (
                id.VolumeSerialNumber,
                u128::from_le_bytes(id.FileId.Identifier),
            )
        } else {
            // Some volumes only expose the older 64-bit file index.
            let error = GetLastError();
            if !matches!(
                error,
                ERROR_INVALID_FUNCTION | ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED
            ) {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
            (
                info.dwVolumeSerialNumber as u64,
                (info.nFileIndexHigh as u128) << 32 | info.nFileIndexLow as u128,
            )
        };
        let len = GetFinalPathNameByHandleW(
            handle,
            name.as_mut_ptr(),
            name.len() as u32,
            VOLUME_NAME_NONE,
        ) as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        if len >= name.len() {
            return Err(io::Error::other("Project path is too long."));
        }
        Ok(Identity {
            path: path_key(volume, &name[..len]),
            file: format!("file-{volume:x}-{index:x}"),
            volume,
            links: info.nNumberOfLinks,
        })
    }
}

struct Search(HANDLE);

impl Drop for Search {
    fn drop(&mut self) {
        // SAFETY: Only a successful FindFirstFileNameW constructs this guard.
        unsafe { FindClose(self.0) };
    }
}

/// A save gives the owner's path a new file ID. A later opener through a new
/// hard link must therefore check the live path reservations as well. This works
/// even for external saves with identical bytes and needs no watcher callback.
pub(super) fn check_links(path: &Path, id: &Identity) -> io::Result<()> {
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut name = vec![0u16; 32768];
    let mut len = name.len() as u32;
    // SAFETY: The canonical path is terminated and the output buffer has len units.
    let handle = unsafe { FindFirstFileNameW(path.as_ptr(), 0, &mut len, name.as_mut_ptr()) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let search = Search(handle);
    let mut found = false;
    loop {
        let end = name
            .iter()
            .position(|&c| c == 0)
            .ok_or_else(|| io::Error::other("Invalid hard link name."))?;
        let key = path_key(id.volume, &name[..end]);
        if key == id.path {
            found = true;
        } else {
            drop(reserve(&key)?);
        }
        len = name.len() as u32;
        // SAFETY: The search guard is live and len is reset before every query.
        if unsafe { FindNextFileNameW(search.0, &mut len, name.as_mut_ptr()) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_HANDLE_EOF as i32) {
                return Err(error);
            }
            break;
        }
    }
    if !found {
        return Err(io::Error::other(
            "Project hard links changed while locking.",
        ));
    }
    Ok(())
}

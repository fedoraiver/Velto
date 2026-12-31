//! One private startup grant per worker. The engine retains the snapshot
//! budget until the child exits. No file name or parent handle crosses IPC.
use super::{HASH, INVALID, Info, Reader, Snapshot, io_error};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::{self, Child},
    ptr,
    sync::atomic::Ordering,
};
use windows_sys::Win32::{
    Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE},
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_GENERIC_READ, FILE_TYPE_DISK, GetFileInformationByHandle,
        GetFileType,
    },
    System::Threading::GetCurrentProcess,
};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Transfer {
    process: u32,
    handle: u64,
    identity: [u32; 3],
    seal: [u8; HASH],
}

fn identity(handle: HANDLE) -> Result<[u32; 3], String> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the caller holds the local handle across both queries. Reject
    // pipes and other non-disk handles before considering any file content.
    unsafe {
        if GetFileType(handle) != FILE_TYPE_DISK
            || GetFileInformationByHandle(handle, &mut info) == 0
        {
            return Err(INVALID.into());
        }
    }
    Ok([
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ])
}

fn duplicate(handle: HANDLE, target: HANDLE, options: u32) -> Result<HANDLE, String> {
    let mut copy = ptr::null_mut();
    // SAFETY: Windows validates the source handle in this process. Grant
    // only read access across processes and preserve that grant locally.
    let ok = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            handle,
            target,
            &mut copy,
            FILE_GENERIC_READ,
            0,
            options,
        )
    };
    if ok == 0 {
        return Err(io_error(io::Error::last_os_error()));
    }
    Ok(copy)
}

impl Snapshot {
    /// Call after spawning the approved private worker and before sending
    /// Start. On any startup failure the owner must terminate and reap it.
    pub(crate) fn handoff(&self, child: &Child) -> Result<Transfer, String> {
        if self.handed_off.swap(true, Ordering::AcqRel) {
            return Err("ARA source handoff can only be attempted once.".into());
        }
        let file = self.file.as_raw_handle();
        let identity = identity(file)?;
        let handle = duplicate(file, child.as_raw_handle(), 0)?;
        Ok(Transfer {
            process: child.id(),
            handle: handle as u64,
            identity,
            seal: self.seal,
        })
    }
}

impl Reader {
    /// Accept only in the private Start handshake, before loading plug-ins.
    pub(crate) fn open(transfer: Transfer, expected: &Info) -> Result<Self, String> {
        if transfer.process != process::id()
            || transfer.handle == 0
            || transfer.handle > isize::MAX as u64
        {
            return Err(INVALID.into());
        }
        // The startup grant belongs to the child process until exit. Never
        // adopt or close a raw number from IPC, even on a malformed request.
        // SAFETY: GetCurrentProcess returns a borrowed pseudo-handle. A
        // successful local duplication creates a fresh owned handle.
        let local = unsafe {
            let raw = duplicate(
                transfer.handle as HANDLE,
                GetCurrentProcess(),
                DUPLICATE_SAME_ACCESS,
            )?;
            OwnedHandle::from_raw_handle(raw)
        };
        if identity(local.as_raw_handle())? != transfer.identity {
            return Err(INVALID.into());
        }
        Self::checked(File::from(local), expected, transfer.seal)
    }
}

//! Move the whole verified home on the same volume. Never replace even an
//! empty directory, and never fall back to recursive copying or removal.
use super::*;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn move_exclusive(recovery: &mut Recovery, to: &Path) -> io::Result<()> {
    use rustix::fs::{RenameFlags, renameat_with};
    let parent = &recovery.parent;
    let home = storage::directory(&recovery.home)?;
    recovery.locked.as_ref().unwrap().lease.verify()?;
    renameat_with(
        parent,
        recovery.home.file_name().unwrap(),
        parent,
        to.file_name().unwrap(),
        RenameFlags::NOREPLACE,
    )?;
    storage::verify_directory(to, &home)
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn move_exclusive(recovery: &mut Recovery, to: &Path) -> io::Result<()> {
    use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileRenameInfo,
        SetFileInformationByHandle,
    };

    // Lease pins deny DELETE access. Bridge the handoff with a handle to the
    // same directory, then match the rename handle to this pinned identity.
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    let pin = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(flags)
        .open(&recovery.home)?;
    storage::verify_directory(&recovery.home, &pin)?;
    recovery.locked.as_ref().unwrap().lease.verify()?;
    // Windows may block a directory rename while descendants are open.
    // Both ProjectLocks remain held. A failed handoff expires this ticket.
    drop(recovery.locked.take());
    // ReOpenFile can reject DELETE on a directory. Keep the first handle
    // open until the replacement denies further renames and has passed
    // both the volume/file ID check and the canonical path check.
    let dir = File::options()
        .access_mode(FILE_READ_ATTRIBUTES | DELETE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(flags)
        .open(&recovery.home)?;
    if storage::identity(&pin)? != storage::identity(&dir)? {
        return Err(io::Error::other(
            "The workspace changed before preservation.",
        ));
    }
    crate::media::access::check_handle(&dir, &recovery.home)?;
    drop(pin);
    recovery
        .owner
        .verify(&recovery.home.join("owner"))
        .map_err(io::Error::other)?;

    let name: Vec<_> = to.as_os_str().encode_wide().collect();
    let bytes = size_of_val(name.as_slice());
    let size = size_of::<FILE_RENAME_INFO>() + bytes;
    // Zero initialization leaves ReplaceIfExists false and RootDirectory
    // null. The full destination path follows the aligned fixed header.
    let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the allocation is pointer-aligned and holds the header plus
    // every UTF-16 unit. Both the directory and buffer outlive the call.
    unsafe {
        (*info).FileNameLength = bytes as u32;
        std::ptr::copy_nonoverlapping(
            name.as_ptr(),
            (&raw mut (*info).FileName).cast::<u16>(),
            name.len(),
        );
        if SetFileInformationByHandle(
            dir.as_raw_handle(),
            FileRenameInfo,
            info.cast(),
            size as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    target_os = "linux",
    target_os = "macos"
)))]
pub(super) fn move_exclusive(_: &mut Recovery, _: &Path) -> io::Result<()> {
    Err(io::Error::other(
        "Exclusive workspace preservation is unavailable on this platform.",
    ))
}

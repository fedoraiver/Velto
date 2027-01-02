//! Private Windows worker and scanner endpoints. Standard input carries only
//! the bootstrap. No process standard handle or CRT descriptor carries data
//! once native code can run.
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{self, Child, Command, Stdio},
    ptr,
};
use windows_sys::Win32::{
    Foundation::{
        DUPLICATE_SAME_ACCESS, DuplicateHandle, GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT,
    },
    Storage::FileSystem::{FILE_TYPE, GetFileType},
    System::Threading::{CREATE_NO_WINDOW, GetCurrentProcess},
};

fn duplicate(source: HANDLE, target: HANDLE) -> io::Result<HANDLE> {
    let mut copy = ptr::null_mut();
    // SAFETY: Windows validates the source in this process. The target is
    // either our live child or this process. Neither copy is inheritable.
    if unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            source,
            target,
            &mut copy,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(copy)
}

pub(super) fn spawn(
    command: &mut Command,
    input: &impl AsRawHandle,
    output: &impl AsRawHandle,
) -> io::Result<Child> {
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let handoff = (|| {
        let mut bootstrap = child.stdin.take().unwrap();
        let target = child.as_raw_handle();
        let header = [
            u64::from(child.id()).to_le_bytes(),
            (duplicate(input.as_raw_handle(), target)? as u64).to_le_bytes(),
            (duplicate(output.as_raw_handle(), target)? as u64).to_le_bytes(),
        ];
        // One fixed 24-byte write into an empty pipe. Closing the writer
        // leaves native stdin at EOF, even for a long-lived worker.
        bootstrap.write_all(header.as_flattened())
    })();
    if let Err(error) = handoff {
        // Only the child owns any successful remote duplicates.
        if child.kill().is_ok() {
            let _ = child.wait();
        }
        return Err(error);
    }
    Ok(child)
}

pub(super) fn receive(kind: FILE_TYPE) -> io::Result<(File, File)> {
    let mut header = [[0; 8]; 3];
    io::stdin().read_exact(header.as_flattened_mut())?;
    open(header.map(u64::from_le_bytes), kind)
}

fn open([pid, input, output]: [u64; 3], kind: FILE_TYPE) -> io::Result<(File, File)> {
    if pid != u64::from(process::id()) || input == output {
        return Err(io::Error::other("Invalid plugin IPC bootstrap"));
    }
    Ok((endpoint(input, kind)?, endpoint(output, kind)?))
}

fn endpoint(value: u64, kind: FILE_TYPE) -> io::Result<File> {
    let raw = value as HANDLE;
    let mut flags = 0;
    // As with the ARA source grant, never adopt or close a number from
    // stdin. The original grants expire with this one-use child process.
    // SAFETY: Windows checks the number before any native code runs.
    // Only a successful local duplication produces an owned handle.
    let copy = unsafe {
        if value == 0
            || value > isize::MAX as u64
            || GetHandleInformation(raw, &mut flags) == 0
            || flags & HANDLE_FLAG_INHERIT != 0
        {
            return Err(io::Error::other("Invalid plugin IPC endpoint"));
        }
        OwnedHandle::from_raw_handle(duplicate(raw, GetCurrentProcess())?)
    };
    // SAFETY: this process owns the duplicate throughout the query.
    if unsafe { GetFileType(copy.as_raw_handle()) } != kind {
        return Err(io::Error::other("Unexpected plugin IPC endpoint type"));
    }
    Ok(File::from(copy))
}

#[test]
fn invalid_bootstrap_never_takes_ownership_of_the_supplied_handles() {
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, FILE_TYPE_PIPE};
    let (mut reader, mut writer) = io::pipe().unwrap();
    let pid = u64::from(process::id());
    let r = reader.as_raw_handle() as u64;
    let w = writer.as_raw_handle() as u64;
    for invalid in [
        [pid + 1, r, w],
        [pid, r, r],
        [pid, 0, w],
        [pid, r, u64::MAX],
    ] {
        assert!(open(invalid, FILE_TYPE_PIPE).is_err());
    }
    assert!(open([pid, r, w], FILE_TYPE_DISK).is_err());
    drop(open([pid, r, w], FILE_TYPE_PIPE).unwrap());
    writer.write_all(b"ok").unwrap();
    let mut bytes = [0; 2];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"ok");
}

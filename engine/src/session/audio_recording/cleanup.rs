//! Cleanup is allowed to fail. Never fall back to unlinking the public
//! staging name, even if it matched the open file a moment ago.
use super::{File, NamedTempFile, Path, access, io};

pub(super) fn remove(mut temp: NamedTempFile) -> io::Result<()> {
    temp.disable_cleanup(true);
    let file = temp.as_file();
    let path = temp.path();
    access::check_published(file, path)?;
    remove_checked(file, path)
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn remove_checked(file: &File, path: &Path) -> io::Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{
            DELETE, FILE_DISPOSITION_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
            FileDispositionInfo, ReOpenFile, SetFileInformationByHandle,
        },
    };
    // SAFETY: The original file stays open. ReOpenFile returns a new owned
    // handle to that object, denying further rename and delete sharing.
    let pin = unsafe {
        let raw = ReOpenFile(
            file.as_raw_handle(),
            FILE_READ_ATTRIBUTES | DELETE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            0,
        );
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        File::from_raw_handle(raw)
    };
    access::check_published(&pin, path)?;
    let disposition = FILE_DISPOSITION_INFO {
        DeleteFile: true.into(),
    };
    // SAFETY: The handle and the initialized disposition structure outlive
    // the call. The kernel applies this request only to the pinned file.
    if unsafe {
        SetFileInformationByHandle(
            pin.as_raw_handle(),
            FileDispositionInfo,
            (&raw const disposition).cast(),
            size_of_val(&disposition) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn remove_checked(file: &File, path: &Path) -> io::Result<()> {
    unix::isolate(path, |_, _| {}, file)
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod unix {
    use super::*;
    use rustix::fs::{
        AtFlags, Mode, OFlags, RenameFlags, fstat, mkdirat, open, openat, renameat_with, statat,
        unlinkat,
    };

    fn same(dir: &File, name: &str, pin: &File) -> io::Result<bool> {
        let entry = statat(dir, name, AtFlags::SYMLINK_NOFOLLOW)?;
        let original = fstat(pin)?;
        Ok(entry.st_dev == original.st_dev && entry.st_ino == original.st_ino)
    }

    // A rename may move a late replacement. Verify what actually moved
    // under a fresh private name before unlinking anything. All operations
    // use pinned directories, including a no-clobber attempt to put it back.
    pub(super) fn isolate(
        path: &Path,
        after_move: impl FnOnce(&str, &str),
        file: &File,
    ) -> io::Result<()> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let root = path.parent().unwrap();
        let parent = File::from(open(root, flags, Mode::empty())?);
        crate::package_workspace::verify_directory(root, &parent)?;
        let name = path.file_name().unwrap();
        let folder = format!(".velto-cleanup-{:032x}", rand::random::<u128>());
        let folder = folder.as_str();
        mkdirat(&parent, folder, Mode::RWXU)?;
        let dir = File::from(openat(&parent, folder, flags, Mode::empty())?);
        let result = (|| {
            #[cfg(target_os = "macos")]
            velto_local::user_data::verify_private(&dir)?;
            #[cfg(target_os = "linux")]
            if fstat(&dir)?.st_mode & 0o777 != 0o700 {
                return Err(io::Error::other("Expected a private cleanup directory."));
            }
            let entry = format!("{:032x}", rand::random::<u128>());
            let entry = entry.as_str();
            renameat_with(&parent, name, &dir, entry, RenameFlags::NOREPLACE)?;
            after_move(folder, entry);
            let removed = (|| {
                if fstat(file)?.st_nlink != 1 || !same(&dir, entry, file)? {
                    return Err(io::Error::other(
                        "The recording was replaced during cleanup.",
                    ));
                }
                Ok(unlinkat(&dir, entry, AtFlags::empty())?)
            })();
            if removed.is_err()
                && renameat_with(&dir, entry, &parent, name, RenameFlags::NOREPLACE).is_err()
            {
                return Err(io::Error::other(format!(
                    "Could not restore the unverified entry. Inspect '{folder}/{entry}' next to the project package."
                )));
            }
            removed
        })();
        // Never recursively remove this directory. A competing entry may
        // need to stay here if the original name is already occupied again.
        if same(&parent, folder, &dir).unwrap_or(false) {
            let _ = unlinkat(&parent, folder, AtFlags::REMOVEDIR);
        }
        result
    }
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    target_os = "macos",
    target_os = "linux"
)))]
fn remove_checked(_: &File, _: &Path) -> io::Result<()> {
    Err(io::Error::other("Safe recording cleanup is unavailable."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn cleanup_removes_only_the_open_recording_after_a_late_rename() {
        let dir = tempfile::tempdir().unwrap();
        let file = NamedTempFile::new_in(dir.path()).unwrap();
        let path = file.path().to_owned();
        remove(file).unwrap();
        assert!(!path.exists());

        let mut original = NamedTempFile::new_in(dir.path()).unwrap();
        original.disable_cleanup(true);
        let path = original.path();
        access::check_published(original.as_file(), path).unwrap();
        let moved = dir.path().join("moved");
        fs::rename(path, &moved).unwrap();
        let replacement = File::create_new(path).unwrap();
        assert!(remove_checked(original.as_file(), path).is_err());
        access::check_published(original.as_file(), &moved).unwrap();
        access::check_published(&replacement, path).unwrap();
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn failed_restore_preserves_both_late_arrivals_without_recursive_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("take");
        let original = File::create_new(&path).unwrap();
        access::check_published(&original, &path).unwrap();
        let moved = dir.path().join("moved");
        fs::rename(&path, &moved).unwrap();
        let first = File::create_new(&path).unwrap();
        let mut held = None;
        let error = unix::isolate(
            &path,
            |folder, entry| {
                held = Some((
                    dir.path().join(folder).join(entry),
                    File::create_new(&path).unwrap(),
                ));
            },
            &original,
        )
        .unwrap_err();
        let (isolated, second) = held.unwrap();
        assert!(
            error
                .to_string()
                .contains(isolated.file_name().unwrap().to_str().unwrap())
        );
        access::check_published(&first, &isolated).unwrap();
        access::check_published(&second, &path).unwrap();
        access::check_published(&original, &moved).unwrap();
    }
}

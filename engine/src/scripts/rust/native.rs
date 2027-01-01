//! One approved library snapshot per worker invocation. Native code shares the
//! engine's privileges and failure domain. Cancellation only discards results.

#[cfg(any(test, target_os = "macos"))]
mod macho;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod macos;

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
pub(super) fn run(
    _image: &[u8],
    _request: &[u8],
    _cancelled: &std::sync::atomic::AtomicBool,
    _deadline: std::time::Instant,
) -> Result<Vec<u8>, String> {
    Err("Native Rust extensions require Windows x64 or macOS on Apple silicon.".into())
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(super) fn run(
    image: &[u8],
    request: &[u8],
    cancelled: &std::sync::atomic::AtomicBool,
    deadline: std::time::Instant,
) -> Result<Vec<u8>, String> {
    #[cfg(target_os = "macos")]
    use macos::Snapshot;
    #[cfg(windows)]
    use windows::Snapshot;

    crate::scripts::check(cancelled, deadline)?;
    abi::validate_sizes(image.len(), request.len())?;
    #[cfg(windows)]
    abi::validate_dll(image)?;
    #[cfg(target_os = "macos")]
    super::Extension::validate_dylib(std::io::Cursor::new(image), image.len() as u64)?;
    crate::scripts::check(cancelled, deadline)?;
    let snapshot =
        Snapshot::stage(image).map_err(|e| format!("Cannot stage native Rust extension: {e}"))?;
    crate::scripts::check(cancelled, deadline)?;
    let result = snapshot.invoke(request, cancelled, deadline);
    drop(snapshot);
    crate::scripts::check(cancelled, deadline)?;
    result
}

#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod abi {
    use crate::scripts::check;

    pub(super) type Entry = unsafe extern "C" fn(*const u8, u32, *mut u8, u32) -> u32;

    pub(super) fn validate_sizes(image_len: usize, request_len: usize) -> Result<(), String> {
        if request_len > crate::scripts::MAX_INPUT {
            return Err("Script request exceeds 32 MiB.".into());
        }
        if image_len > 64 * 1024 * 1024 {
            return Err("Native Rust extension exceeds 64 MiB.".into());
        }
        Ok(())
    }

    #[cfg(any(test, windows))]
    pub(super) fn validate_dll(image: &[u8]) -> Result<(), String> {
        // LoadLibraryExW also accepts executables with unresolved imports.
        // Require an AMD64 PE32+ DLL before letting Windows validate the image.
        let header = image.get(0x3c..0x40).and_then(|bytes| {
            let offset = u32::from_le_bytes(bytes.try_into().ok()?) as usize;
            image.get(offset..)?.get(..26)
        });
        if !image.starts_with(b"MZ")
            || !header.is_some_and(|h| {
                h.starts_with(b"PE\0\0\x64\x86") && h[23] & 0x20 != 0 && h[24..26] == [0x0b, 0x02]
            })
        {
            return Err("Native Rust extension must be a Windows x64 DLL.".into());
        }
        Ok(())
    }

    // The caller must hold the module and provide a synchronous ABI v1 entry.
    pub(super) unsafe fn invoke(
        entry: Entry,
        request: &[u8],
        cancelled: &std::sync::atomic::AtomicBool,
        deadline: std::time::Instant,
    ) -> Result<Vec<u8>, String> {
        let mut output = vec![0u8; crate::scripts::MAX_OUTPUT];
        check(cancelled, deadline)?;
        // SAFETY: The validated lengths fit u32. The buffers are disjoint and
        // live for this entire call. The approved extension must respect the
        // bounds, retain no pointers and finish all its work before returning.
        let len = unsafe {
            entry(
                request.as_ptr(),
                request.len() as u32,
                output.as_mut_ptr(),
                output.len() as u32,
            )
        } as usize;
        check(cancelled, deadline)?;
        if len == 0 || len > output.len() {
            return Err("Invalid native Rust extension response length.".into());
        }
        output.truncate(len);
        Ok(output)
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod windows {
    use std::io::{Read, Write};
    use std::os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    };
    use windows_sys::Win32::{
        Foundation::{FreeLibrary, HMODULE, LocalFree},
        Security::{
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
            },
            SECURITY_ATTRIBUTES,
        },
        Storage::FileSystem::{
            CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
            GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, VOLUME_NAME_GUID,
        },
        System::{
            LibraryLoader::{
                GetModuleFileNameW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
            },
            Memory::{
                MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
                PAGE_EXECUTE_WRITECOPY, VirtualQuery,
            },
        },
    };

    fn wide(path: &std::path::Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    fn local_path(file: &std::fs::File) -> std::io::Result<std::path::PathBuf> {
        let mut name = vec![0u16; 32768];
        // SAFETY: The handle is borrowed and the capacity is in UTF-16 units.
        // A volume GUID avoids drive remapping and excludes network shares.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                name.as_mut_ptr(),
                name.len() as u32,
                VOLUME_NAME_GUID,
            )
        } as usize;
        if len == 0 {
            return Err(std::io::Error::last_os_error());
        }
        if len >= name.len() {
            return Err(std::io::Error::other("Native extension path is too long."));
        }
        Ok(std::ffi::OsString::from_wide(&name[..len]).into())
    }

    struct Directory(std::path::PathBuf);

    impl Directory {
        fn create(root: &std::fs::File) -> std::io::Result<Self> {
            let path =
                local_path(root)?.join(format!("velto-rust-{:032x}", rand::random::<u128>()));
            let name = wide(&path);
            let mut flags = 0;
            // SAFETY: Only the flags output is requested from this live handle.
            let ok = unsafe {
                GetVolumeInformationByHandleW(
                    root.as_raw_handle(),
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut flags,
                    std::ptr::null_mut(),
                    0,
                )
            };
            if ok == 0 {
                return Err(std::io::Error::last_os_error());
            }
            const FILE_PERSISTENT_ACLS: u32 = 0x0000_0008;
            if flags & FILE_PERSISTENT_ACLS == 0 {
                return Err(std::io::Error::other(
                    "Temporary volume lacks persistent ACLs.",
                ));
            }

            // Protected DACL from creation, with inheritable full access for
            // the owner only, even if the system temp directory is shared.
            let acl: Vec<_> = "D:P(A;OICI;FA;;;OW)\0".encode_utf16().collect();
            let mut descriptor = std::ptr::null_mut();
            // SAFETY: Both strings are terminated. The descriptor is valid
            // through CreateDirectoryW and released on either outcome.
            unsafe {
                if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    acl.as_ptr(),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    std::ptr::null_mut(),
                ) == 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                let attributes = SECURITY_ATTRIBUTES {
                    nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                    lpSecurityDescriptor: descriptor,
                    bInheritHandle: 0,
                };
                let ok = CreateDirectoryW(name.as_ptr(), &attributes);
                let error = (ok == 0).then(std::io::Error::last_os_error);
                LocalFree(descriptor);
                if let Some(error) = error {
                    return Err(error);
                }
            }
            Ok(Self(path))
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            // Never recursively remove unexpected entries.
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    // Drop the file pin before TempPath removes the DLL, and the directory
    // pin before removing its directory. The temp root stays pinned throughout.
    pub(super) struct Snapshot {
        file: std::fs::File,
        pub(super) path: tempfile::TempPath,
        _pin: std::fs::File,
        _directory: Directory,
        _root: std::fs::File,
    }

    impl Snapshot {
        pub(super) fn stage(image: &[u8]) -> std::io::Result<Self> {
            let root = std::fs::File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(std::env::temp_dir())?;
            let directory = Directory::create(&root)?;
            let pin = std::fs::File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&directory.0)?;
            let metadata = pin.metadata()?;
            if !metadata.is_dir()
                || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
                || local_path(&pin)? != directory.0
            {
                return Err(std::io::Error::other("Native extension directory changed."));
            }
            let mut writer = tempfile::Builder::new()
                .rand_bytes(24)
                .suffix(".dll")
                .tempfile_in(&directory.0)?;
            writer.write_all(image)?;
            let path = writer.into_temp_path();
            let file = Self::verify(&path, image)?;
            Ok(Self {
                file,
                path,
                _pin: pin,
                _directory: directory,
                _root: root,
            })
        }

        // The loader needs the writer closed. Recheck every byte only after
        // acquiring a handle that denies writes, deletion and replacement.
        pub(super) fn verify(
            path: &std::path::Path,
            image: &[u8],
        ) -> std::io::Result<std::fs::File> {
            let mut file = std::fs::File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(path)?;
            let metadata = file.metadata()?;
            if !metadata.is_file()
                || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
                || metadata.len() != image.len() as u64
                || local_path(&file)? != path
            {
                return Err(std::io::Error::other("Native extension file changed."));
            }
            let mut buffer = [0u8; 16384];
            for chunk in image.chunks(buffer.len()) {
                file.read_exact(&mut buffer[..chunk.len()])?;
                if &buffer[..chunk.len()] != chunk {
                    return Err(std::io::Error::other("Native extension bytes changed."));
                }
            }
            Ok(file)
        }

        pub(super) fn invoke(
            &self,
            request: &[u8],
            cancelled: &std::sync::atomic::AtomicBool,
            deadline: std::time::Instant,
        ) -> Result<Vec<u8>, String> {
            let path = local_path(&self.file).map_err(|e| e.to_string())?;
            if path.as_path() != &*self.path {
                return Err("Native extension path changed.".into());
            }
            let name = wide(&path);
            crate::scripts::check(cancelled, deadline)?;
            // SAFETY: The verified absolute path and both pins outlive the
            // module. Loading itself runs approved native initialization code.
            let handle = unsafe {
                LoadLibraryExW(
                    name.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            if handle.is_null() {
                return Err(format!(
                    "Cannot load native Rust extension: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let module = Module(handle);
            crate::scripts::check(cancelled, deadline)?;
            // Reject loader redirection before resolving the entry point.
            let mut loaded = vec![0u16; name.len()];
            // SAFETY: The module is live and the buffer size is in UTF-16 units.
            let len =
                unsafe { GetModuleFileNameW(module.0, loaded.as_mut_ptr(), loaded.len() as u32) }
                    as usize;
            if len + 1 != name.len() || loaded != name {
                return Err("Windows loaded an unexpected native extension path.".into());
            }
            // SAFETY: The module stays loaded until the synchronous call
            // returns, even if another thread requests cancellation.
            unsafe { super::abi::invoke(module.entry()?, request, cancelled, deadline) }
        }
    }

    struct Module(HMODULE);

    impl Module {
        fn entry(&self) -> Result<super::abi::Entry, String> {
            // SAFETY: The module is live and the export name is terminated.
            let address = unsafe { GetProcAddress(self.0, c"velto_extension_v1".as_ptr().cast()) }
                .ok_or("Native Rust extension does not export velto_extension_v1.")?;
            let mut info = MEMORY_BASIC_INFORMATION::default();
            // SAFETY: VirtualQuery only inspects the mapping of this address.
            let size = unsafe {
                VirtualQuery(
                    address as *const std::ffi::c_void,
                    &mut info,
                    size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };
            if size == 0
                || info.AllocationBase != self.0
                || !matches!(
                    info.Protect,
                    PAGE_EXECUTE
                        | PAGE_EXECUTE_READ
                        | PAGE_EXECUTE_READWRITE
                        | PAGE_EXECUTE_WRITECOPY
                )
            {
                return Err(
                    "velto_extension_v1 must be executable code in the approved DLL.".into(),
                );
            }
            // SAFETY: Windows x64 has a common function pointer representation.
            // The approved extension is trusted to implement the v1 signature.
            Ok(unsafe { std::mem::transmute::<_, super::abi::Entry>(address) })
        }
    }

    impl Drop for Module {
        fn drop(&mut self) {
            // SAFETY: This owns exactly one successful LoadLibraryExW reference.
            unsafe { FreeLibrary(self.0) };
        }
    }
}

#[cfg(test)]
mod tests;

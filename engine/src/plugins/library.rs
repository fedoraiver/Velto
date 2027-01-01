//! Loaded only in the private probe or worker. A library must outlive all
//! factory references, callbacks, instances and processor handles it lends.
use std::{
    ffi::{CStr, c_void},
    path::Path,
    ptr::NonNull,
};

pub(super) struct Library(NonNull<c_void>);

impl Library {
    pub(super) fn open(binary: &Path) -> Result<Self, String> {
        if !binary.is_absolute() {
            return Err("Expected an absolute native module path".into());
        }
        #[cfg(windows)]
        let handle = {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::System::LibraryLoader::*;
            let mut path: Vec<_> = binary.as_os_str().encode_wide().collect();
            if path.contains(&0) {
                return Err("Invalid native module path".into());
            }
            path.push(0);
            // SAFETY: the caller holds the verified file open through unload.
            let raw = unsafe {
                LoadLibraryExW(
                    path.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            NonNull::new(raw).ok_or_else(|| {
                format!(
                    "Cannot load native module: {}",
                    std::io::Error::last_os_error()
                )
            })?
        };
        #[cfg(target_os = "macos")]
        let handle = {
            use std::{ffi::CString, os::unix::ffi::OsStrExt};
            let path = CString::new(binary.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
            // SAFETY: use only this absolute image's own symbols. Do not
            // publish its symbols to other modules sharing this worker.
            let raw = unsafe {
                libc::dlopen(
                    path.as_ptr(),
                    libc::RTLD_NOW | libc::RTLD_LOCAL | libc::RTLD_FIRST,
                )
            };
            NonNull::new(raw).ok_or("Cannot load the macOS module or its dependencies")?
        };
        Ok(Self(handle))
    }

    #[cfg(all(windows, not(test)))]
    pub(super) fn handle(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    pub(super) fn get(&self, name: &CStr) -> Option<*mut c_void> {
        // SAFETY: this object owns a live loader reference.
        unsafe { symbol(self.0.as_ptr(), name) }
    }

    #[cfg(not(test))]
    pub(super) fn retain_for_worker(self) -> *mut c_void {
        let handle = self.0.as_ptr();
        std::mem::forget(self);
        handle
    }
}

pub(super) unsafe fn symbol(handle: *mut c_void, name: &CStr) -> Option<*mut c_void> {
    // SAFETY: the caller keeps the library alive while using its symbols.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::LibraryLoader::GetProcAddress(handle, name.as_ptr().cast())
            .map(|f| f as *mut c_void)
    }
    #[cfg(target_os = "macos")]
    unsafe {
        NonNull::new(libc::dlsym(handle, name.as_ptr())).map(NonNull::as_ptr)
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: exactly one close for this successful open.
        unsafe {
            #[cfg(windows)]
            windows_sys::Win32::Foundation::FreeLibrary(self.0.as_ptr());
            #[cfg(target_os = "macos")]
            libc::dlclose(self.0.as_ptr());
        }
    }
}

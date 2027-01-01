//! The current user's known folder and registry head are independent of
//! settings files, environment overrides and package backups.
use super::{PathBuf, Store, unavailable};
use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr};
use windows_sys::{
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        System::{
            Com::CoTaskMemFree,
            Registry::{
                HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegGetValueW, RegSetKeyValueW,
            },
        },
        UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath},
    },
    core::w,
};

pub(super) fn local() -> Result<PathBuf, String> {
    let mut raw = ptr::null_mut();
    // SAFETY: Copy the shell-owned terminated string before freeing its buffer.
    unsafe {
        let status = SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, ptr::null_mut(), &mut raw);
        let path = (status >= 0 && !raw.is_null()).then(|| {
            let mut n = 0;
            while *raw.add(n) != 0 {
                n += 1;
            }
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, n)))
        });
        CoTaskMemFree(raw.cast());
        path.ok_or_else(unavailable)
    }
}

pub(super) fn protect(bytes: &mut [u8], encrypt: bool) -> Result<Vec<u8>, String> {
    velto_local::user_data::protect(bytes, encrypt).map_err(|_| unavailable())
}

pub(super) fn head(store: &Store) -> Result<Option<[u8; 32]>, String> {
    let name: Vec<_> = store.scope.encode_utf16().chain([0]).collect();
    let mut digest = [0u8; 32];
    let mut size = digest.len() as u32;
    // SAFETY: The binary value is bounded by the supplied output buffer.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Velto.PluginTrust.v1"),
            name.as_ptr(),
            RRF_RT_REG_BINARY,
            ptr::null_mut(),
            digest.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match status {
        ERROR_FILE_NOT_FOUND => Ok(None),
        0 if size == 32 => Ok(Some(digest)),
        _ => Err(unavailable()),
    }
}

pub(super) fn publish(store: &Store, digest: &[u8; 32]) -> Result<(), String> {
    let name: Vec<_> = store.scope.encode_utf16().chain([0]).collect();
    // SAFETY: Both names are terminated. The input lives through the call.
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Velto.PluginTrust.v1"),
            name.as_ptr(),
            REG_BINARY,
            digest.as_ptr().cast(),
            digest.len() as u32,
        )
    };
    if status != 0 {
        return Err(unavailable());
    }
    Ok(())
}

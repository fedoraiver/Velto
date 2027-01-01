//! Never derive the store location from a project, settings, or an environment
//! variable supplied by a launcher.
use super::{Outcome, PathBuf, unavailable};

#[cfg(all(not(test), windows, target_arch = "x86_64"))]
pub(super) fn local() -> Outcome<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr::null_mut};
    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath},
    };

    let mut raw = null_mut();
    // SAFETY: On success the shell returns a terminated string. Copy it
    // before releasing the COM allocation, including on the error path.
    unsafe {
        let hr = SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut raw);
        let path = (hr >= 0 && !raw.is_null()).then(|| {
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

#[cfg(all(not(test), windows, target_arch = "x86_64"))]
pub(super) fn protect(bytes: &mut [u8], encrypt: bool) -> Outcome<Vec<u8>> {
    crate::user_data::protect(bytes, encrypt).map_err(|_| unavailable())
}

#[cfg(all(not(test), target_os = "macos"))]
pub(super) fn local() -> Outcome<PathBuf> {
    // The shared layout appends Velto to this OS-specific data root.
    let mut root = velto_local::user_data::directory().map_err(|_| unavailable())?;
    root.pop();
    Ok(root)
}

#[cfg(target_os = "macos")]
pub(super) fn protect(bytes: &mut [u8], encrypt: bool) -> Outcome<Vec<u8>> {
    crate::session::managed::macos::protect(bytes, encrypt).map_err(|_| unavailable())
}

#[cfg(not(any(test, target_os = "macos", all(windows, target_arch = "x86_64"))))]
pub(super) fn local() -> Outcome<PathBuf> {
    Err(unavailable())
}

#[cfg(not(any(test, target_os = "macos", all(windows, target_arch = "x86_64"))))]
pub(super) fn protect(_: &mut [u8], _: bool) -> Outcome<Vec<u8>> {
    Err(unavailable())
}

#[cfg(test)]
pub(super) fn local() -> Outcome<PathBuf> {
    // Like the test Actor vault, survive a reopen on this thread only.
    thread_local! {
        static ROOT: tempfile::TempDir = tempfile::tempdir().unwrap();
    }
    ROOT.with(|root| root.path().canonicalize().map_err(|_| unavailable()))
}

#[cfg(all(test, not(target_os = "macos")))]
pub(super) fn protect(bytes: &mut [u8], encrypt: bool) -> Outcome<Vec<u8>> {
    use sha2::{Digest, Sha256};

    // Simulate corruption detection without using any real user keys.
    if encrypt {
        let mut encoded = Sha256::digest(&*bytes).to_vec();
        encoded.extend_from_slice(bytes);
        Ok(encoded)
    } else if bytes.len() >= 32 && Sha256::digest(&bytes[32..])[..] == bytes[..32] {
        Ok(bytes[32..].to_vec())
    } else {
        Err(unavailable())
    }
}

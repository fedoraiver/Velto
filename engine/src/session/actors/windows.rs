//! Persistent per-user authority, independent of the manager's volatile
//! registrations and of every caller-supplied settings or project directory.
use super::{MAX_BYTES, Outcome, unavailable};
use std::ptr;
use windows_sys::{
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_CREATE_SUB_KEY, KEY_QUERY_VALUE, KEY_SET_VALUE,
            REG_BINARY, REG_CREATED_NEW_KEY, REG_OPTION_NON_VOLATILE, REG_OPTION_OPEN_LINK,
            RRF_RT_REG_BINARY, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW,
            RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
        },
    },
    core::w,
};

pub(super) fn protect(data: &mut [u8], encrypt: bool) -> Outcome<Vec<u8>> {
    crate::user_data::protect(data, encrypt).map_err(|_| unavailable())
}

pub(super) struct Vault {
    heads: Key,
    records: Key,
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: Only successfully opened or created handles are owned.
        unsafe { RegCloseKey(self.0) };
    }
}

fn check(code: u32) -> Outcome<()> {
    if code != 0 {
        return Err(unavailable());
    }
    Ok(())
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

impl Vault {
    pub(super) fn open() -> Outcome<Self> {
        // Keep the committed digests independent of the encrypted records.
        // Restoring just the records key cannot roll back a revocation.
        let software = Key::child(HKEY_CURRENT_USER, "Software", KEY_CREATE_SUB_KEY)?;
        Ok(Self {
            heads: Key::child(software.0, "Velto.ActorHeads.v1", KEY_SET_VALUE)?,
            records: Key::child(software.0, "Velto.Actors.v1", KEY_SET_VALUE)?,
        })
    }

    fn key(&self, name: &str) -> HKEY {
        if name.contains('.') {
            self.records.0
        } else {
            self.heads.0
        }
    }

    pub(super) fn read(&self, name: &str) -> Outcome<Option<Vec<u8>>> {
        let key = self.key(name);
        let name = wide(name);
        let mut size = 0;
        // SAFETY: Query size first. The second call receives exactly the
        // requested capacity and must succeed without a size change.
        unsafe {
            let status = RegGetValueW(
                key,
                ptr::null(),
                name.as_ptr(),
                RRF_RT_REG_BINARY,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut size,
            );
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            check(status)?;
            if !(1..=MAX_BYTES as u32).contains(&size) {
                return Err(unavailable());
            }
            let mut bytes = vec![0u8; size as usize];
            check(RegGetValueW(
                key,
                ptr::null(),
                name.as_ptr(),
                RRF_RT_REG_BINARY,
                ptr::null_mut(),
                bytes.as_mut_ptr().cast(),
                &mut size,
            ))?;
            if size as usize != bytes.len() {
                return Err(unavailable());
            }
            Ok(Some(bytes))
        }
    }

    pub(super) fn write(&self, name: &str, bytes: &[u8]) -> Outcome<()> {
        let key = self.key(name);
        let name = wide(name);
        let size = u32::try_from(bytes.len()).map_err(|_| unavailable())?;
        // SAFETY: The key, terminated name and bounded input outlive the call.
        check(unsafe { RegSetValueExW(key, name.as_ptr(), 0, REG_BINARY, bytes.as_ptr(), size) })
    }

    pub(super) fn remove(&self, name: &str) {
        let key = self.key(name);
        let name = wide(name);
        // SAFETY: The key and terminated name outlive the call.
        unsafe { RegDeleteValueW(key, name.as_ptr()) };
    }
}

impl Key {
    fn child(parent: HKEY, name: &str, rights: u32) -> Outcome<Self> {
        let name = wide(name);
        let mut key = ptr::null_mut();
        let rights = rights | KEY_QUERY_VALUE;
        // Resolve each fixed component without following registry links.
        // SAFETY: The parent stays open, the name is terminated, and both
        // out-parameters are writable for the duration of their calls.
        unsafe {
            let status = RegOpenKeyExW(
                parent,
                name.as_ptr(),
                REG_OPTION_OPEN_LINK,
                rights,
                &mut key,
            );
            if status == ERROR_FILE_NOT_FOUND {
                let mut disposition = 0;
                check(RegCreateKeyExW(
                    parent,
                    name.as_ptr(),
                    0,
                    ptr::null(),
                    REG_OPTION_NON_VOLATILE,
                    rights,
                    ptr::null(),
                    &mut key,
                    &mut disposition,
                ))?;
                let owned = Self(key);
                if disposition != REG_CREATED_NEW_KEY {
                    return Err(unavailable());
                }
                return Ok(owned);
            }
            check(status)?;
            let owned = Self(key);
            let mut kind = 0;
            if RegQueryValueExW(
                key,
                w!("SymbolicLinkValue"),
                ptr::null(),
                &mut kind,
                ptr::null_mut(),
                ptr::null_mut(),
            ) != ERROR_FILE_NOT_FOUND
            {
                return Err(unavailable());
            }
            Ok(owned)
        }
    }
}

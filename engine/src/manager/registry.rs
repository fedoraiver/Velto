//! One volatile HKCU value, replaced as a unit under the manager's exclusive pipe.
//! Only engines we started have a registration. DPAPI also protects the records
//! from disclosure through a copied value or a permissive inherited registry ACL.
use super::Registration;
use std::{io, ptr};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, LocalFree},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_BINARY,
            REG_OPTION_VOLATILE, RRF_RT_REG_BINARY, RegCloseKey, RegCreateKeyExW, RegGetValueW,
            RegSetValueExW,
        },
    },
    core::w,
};

const VALUE: *const u16 = w!("Sessions");
const LIMIT: u32 = 8 * 1024 * 1024;

pub(super) struct Registry(HKEY);

fn check(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

impl Registry {
    pub fn open() -> io::Result<Self> {
        let mut key = ptr::null_mut();
        // Keep the volatile key separate from any persistent application settings.
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                w!("Software\\Velto.Manager.v1"),
                0,
                ptr::null(),
                REG_OPTION_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                ptr::null(),
                &mut key,
                ptr::null_mut(),
            )
        })?;
        Ok(Self(key))
    }

    pub fn load(&self) -> io::Result<Vec<Registration>> {
        let mut size = 0;
        let code = unsafe {
            RegGetValueW(
                self.0,
                ptr::null(),
                VALUE,
                RRF_RT_REG_BINARY,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut size,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(Vec::new());
        }
        check(code)?;
        if !(1..=LIMIT).contains(&size) {
            return Err(io::Error::other("Invalid manager registration size."));
        }
        let mut bytes = vec![0; size as usize];
        check(unsafe {
            RegGetValueW(
                self.0,
                ptr::null(),
                VALUE,
                RRF_RT_REG_BINARY,
                ptr::null_mut(),
                bytes.as_mut_ptr().cast(),
                &mut size,
            )
        })?;
        // Never treat unreadable or corrupt state as an empty directory.
        let data = protect(&mut bytes[..size as usize], false)?;
        serde_json::from_slice(&data)
            .map_err(|_| io::Error::other("Invalid manager registrations."))
    }

    pub fn save(&self, entries: &[Registration]) -> io::Result<()> {
        let mut data = serde_json::to_vec(entries)?;
        let bytes = protect(&mut data, true)?;
        if bytes.len() > LIMIT as usize {
            return Err(io::Error::other("Manager registration storage is full."));
        }
        check(unsafe {
            RegSetValueExW(
                self.0,
                VALUE,
                0,
                REG_BINARY,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        })
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

pub(crate) fn protect(data: &mut [u8], encrypt: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: data
            .len()
            .try_into()
            .map_err(|_| io::ErrorKind::InvalidData)?,
        pbData: data.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // No machine-wide scope, prompt, UI or external key. DPAPI returns a
    // LocalAlloc buffer on success, independent of the borrowed input.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let bytes = if output.cbData == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec()
        };
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

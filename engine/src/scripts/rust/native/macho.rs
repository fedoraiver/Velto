//! Preflight the same thin Rust cdylib at admission and before staging.
//! dyld remains responsible for linking and code signature enforcement.

use crate::scripts::rust::Extension;
use std::io::{Read, Seek};

const INVALID: &str = "Expected a thin macOS arm64 Mach-O dynamic library.";
const DEPENDENCY: &str = "Native Rust extensions may only link macOS system libraries.";

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

impl Extension {
    // Use a buffered file for manifest admission and the exact approved bytes
    // for invocation. Never allocate based on an unchecked load command size.
    pub(crate) fn validate_dylib(mut image: impl Read + Seek, len: u64) -> Result<(), String> {
        let mut header = [0; 32];
        image.read_exact(&mut header).map_err(|_| INVALID)?;
        let count = word(&header, 16);
        let mut remaining = word(&header, 20);
        if word(&header, 0) != 0xfeed_facf // MH_MAGIC_64, little endian
            || word(&header, 4) != 0x0100_000c // CPU_TYPE_ARM64
            || word(&header, 8) != 0 // CPU_SUBTYPE_ARM64_ALL
            || word(&header, 12) != 6 // MH_DYLIB
            || count > remaining / 8
            || 32 + u64::from(remaining) > len
        {
            return Err(INVALID.into());
        }

        let mut macos = false;
        for _ in 0..count {
            let mut command = [0; 8];
            image.read_exact(&mut command).map_err(|_| INVALID)?;
            let size = word(&command, 4);
            if size < 8 || size % 8 != 0 || size > remaining {
                return Err(INVALID.into());
            }
            remaining -= size;
            let body = (size - 8) as usize;
            match word(&command, 0) {
                0x32 => {
                    // LC_BUILD_VERSION
                    let mut build = [0; 16];
                    if macos || body < build.len() {
                        return Err(INVALID.into());
                    }
                    image.read_exact(&mut build).map_err(|_| INVALID)?;
                    if word(&build, 0) != 1 || word(&build, 12) != (size - 24) / 8 {
                        return Err(INVALID.into());
                    }
                    macos = true;
                    image
                        .seek_relative(i64::from(size - 24))
                        .map_err(|_| INVALID)?;
                }
                // LC_LOAD_DYLIB, weak, re-export, lazy and upward imports.
                0x0c | 0x8000_0018 | 0x8000_001f | 0x20 | 0x8000_0023 => {
                    let mut import = [0; 1024 + 24];
                    if !(16..=import.len()).contains(&body) {
                        return Err(DEPENDENCY.into());
                    }
                    image.read_exact(&mut import[..body]).map_err(|_| INVALID)?;
                    let offset = word(&import, 0) as usize;
                    if offset < 24 || offset >= size as usize {
                        return Err(DEPENDENCY.into());
                    }
                    let name = &import[offset - 8..body];
                    let end = name.iter().position(|&b| b == 0).ok_or(DEPENDENCY)?;
                    let name = &name[..end];
                    if !(name.starts_with(b"/usr/lib/") || name.starts_with(b"/System/Library/"))
                        || name.split(|&b| b == b'/').any(|part| part == b"..")
                    {
                        return Err(DEPENDENCY.into());
                    }
                }
                // Other platform markers, fixed-address libraries, a custom
                // dynamic linker or embedded dyld environment are unsupported.
                0x24 | 0x25 | 0x2f | 0x30 | 0x06 | 0x0e | 0x27 => return Err(INVALID.into()),
                _ => image.seek_relative(body as i64).map_err(|_| INVALID)?,
            }
        }
        if !macos || remaining != 0 {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

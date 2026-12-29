//! Static VST2 candidate check on the same locked file used for fingerprinting.
//! PE layout: https://learn.microsoft.com/windows/win32/debug/pe-format
use std::{
    cmp::Ordering,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
};

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Expected an x64 DLL with a direct VSTPluginMain or main code export",
    )
}

fn read<const N: usize>(file: &mut File, at: u64) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn dword(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// The caller has already checked MZ, PE, AMD64, DLL and PE32+.
pub(super) fn check(file: &mut File, pe: u32, header: &[u8; 26]) -> io::Result<()> {
    let count = u16::from_le_bytes([header[6], header[7]]);
    let optional = u16::from_le_bytes([header[20], header[21]]);
    if pe < 64 || !(1..=96).contains(&count) || optional < 120 {
        return Err(invalid());
    }
    let opt = u64::from(pe) + 24;
    let data = read::<12>(file, opt + 108)?;
    let exports = dword(&data, 4);
    let size = dword(&data, 8);
    if dword(&data, 0) == 0 || exports == 0 || size < 40 {
        return Err(invalid());
    }
    let end = exports.checked_add(size).ok_or_else(invalid)?;
    let table = opt + u64::from(optional);
    let headers_end = table + 40 * u64::from(count);
    let file_len = file.metadata()?.len();
    let sections = (0..count)
        .map(|i| read::<40>(file, table + 40 * u64::from(i)))
        .collect::<io::Result<Vec<_>>>()?;

    // Map only bytes present both in the image and on disk. Return the
    // remaining section length so even a short final export name is readable.
    const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
    let locate = |rva: u32, len: u32, code: bool| -> io::Result<(u64, u32)> {
        if rva == 0 {
            return Err(invalid());
        }
        rva.checked_add(len).ok_or_else(invalid)?;
        for section in &sections {
            let Some(delta) = rva.checked_sub(dword(section, 12)) else {
                continue;
            };
            let span = dword(section, 8).min(dword(section, 16));
            if delta >= span {
                continue;
            }
            let raw = u64::from(dword(section, 20));
            if raw < headers_end
                || raw + u64::from(span) > file_len
                || len > span - delta
                || (code && dword(section, 36) & IMAGE_SCN_MEM_EXECUTE == 0)
            {
                return Err(invalid());
            }
            return Ok((raw + u64::from(delta), span - delta));
        }
        Err(invalid())
    };
    let directory = read::<40>(file, locate(exports, size, false)?.0)?;
    let functions = dword(&directory, 20);
    let names = dword(&directory, 24);
    if !(1..=65_536).contains(&functions) || !(1..=65_536).contains(&names) {
        return Err(invalid());
    }
    let addresses = locate(dword(&directory, 28), functions * 4, false)?.0;
    let pointers = locate(dword(&directory, 32), names * 4, false)?.0;
    let ordinals = locate(dword(&directory, 36), names * 2, false)?.0;

    // PE name pointers are sorted. Bound work even for large support DLLs.
    // Check both spellings so a forwarded entry cannot shadow a direct one.
    let mut found = false;
    const ENTRY: &[u8] = b"VSTPluginMain\0";
    for key in [ENTRY, b"main\0"] {
        let (mut low, mut high) = (0, u64::from(names));
        while low < high {
            let mid = low + (high - low) / 2;
            let rva = u32::from_le_bytes(read(file, pointers + mid * 4)?);
            let (at, available) = locate(rva, 1, false)?;
            let mut bytes = [0; ENTRY.len()];
            let prefix = &mut bytes[..key.len().min(available as usize)];
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(prefix)?;
            match (&*prefix).cmp(key) {
                Ordering::Less => low = mid + 1,
                Ordering::Greater => high = mid,
                Ordering::Equal => {
                    let index = u16::from_le_bytes(read(file, ordinals + mid * 2)?);
                    if u32::from(index) >= functions {
                        return Err(invalid());
                    }
                    let target = u32::from_le_bytes(read(file, addresses + u64::from(index) * 4)?);
                    if target == 0 || (exports..end).contains(&target) {
                        return Err(invalid());
                    }
                    locate(target, 1, true)?;
                    found = true;
                    break;
                }
            }
        }
    }
    found.then_some(()).ok_or_else(invalid)
}

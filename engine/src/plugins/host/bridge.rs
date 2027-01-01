//! Read only the packaged bridge's native headers and named exports. This is a
//! preflight check. The approved worker must still verify the actual API table.
use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use std::fs::File;
#[cfg(any(test, not(all(target_os = "macos", target_arch = "aarch64"))))]
use std::io::{Read, Seek, SeekFrom};

#[path = "native/status.rs"]
pub(super) mod status;

pub(super) const ABI: u32 = 9;
pub(super) const API_BYTES: usize = 104;

// Read only the fixed header before accepting a table of function pointers.
// ABI 8 used the same sizes, including the 24-byte note record.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct ApiHeader {
    version: u32,
    size: u32,
    block_size: u32,
    status_size: u32,
}

impl ApiHeader {
    pub(super) fn matches(self) -> bool {
        self.version == ABI
            && self.size as usize == API_BYTES
            && self.block_size as usize == size_of::<super::shared::Block>()
            && self.status_size as usize == size_of::<status::Status>()
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) const FILE_NAME: &str = "velto_vst3.dylib";
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub(super) const FILE_NAME: &str = "velto_vst3.dll";
// The worker resolves these names again after loading the bridge.
pub(super) const API: &[u8] = b"velto_vst3_api\0";
pub(super) const MARKER: &[u8] = b"velto_vst3_abi_9\0";
pub(super) const EDITOR_SCALE: &[u8] = b"velto_vst3_editor_scale_v1\0";
pub(super) const EDITOR_WINDOW: &[u8] = b"velto_vst3_editor_window_v2\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Problem {
    Missing,
    Unreadable,
    Invalid,
    Architecture,
    Incompatible,
}

use Problem::*;

impl Problem {
    pub(super) fn message(self) -> &'static str {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        match self {
            Missing => {
                "Missing velto_vst3.dylib. Install the matching VST3 bridge beside the engine."
            }
            Unreadable => "Cannot read velto_vst3.dylib beside the engine. Check file access.",
            Invalid => "Invalid velto_vst3.dylib. Replace it with the matching macOS arm64 bridge.",
            Architecture => {
                "Wrong architecture for velto_vst3.dylib. Install the macOS arm64 bridge."
            }
            Incompatible => {
                "Incompatible velto_vst3.dylib. Install the matching ABI 9 bridge beside the engine."
            }
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        match self {
            Missing => {
                "Missing velto_vst3.dll. Install the matching VST3 bridge beside the engine."
            }
            Unreadable => "Cannot read velto_vst3.dll beside the engine. Check file access.",
            Invalid => "Invalid velto_vst3.dll. Replace it with the matching Windows x64 bridge.",
            Architecture => {
                "Wrong architecture for velto_vst3.dll. Install the Windows x64 bridge."
            }
            Incompatible => {
                "Incompatible velto_vst3.dll. Install the matching ABI 9 bridge beside the engine."
            }
        }
    }
}

pub(super) fn path() -> Result<PathBuf, Problem> {
    std::env::current_exe()
        .map(|exe| exe.with_file_name(FILE_NAME))
        .map_err(|_| Unreadable)
}

pub(super) fn check(path: &Path) -> Result<(), Problem> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        macos_image(path).map(drop)
    }
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    {
        inspect(&mut open_bridge(File::open(path))?)
    }
}

fn open_bridge(input: std::io::Result<std::fs::File>) -> Result<std::fs::File, Problem> {
    input.map_err(|e| match e.kind() {
        ErrorKind::NotFound => Missing,
        _ => Unreadable,
    })
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(super) fn macos_image(path: &Path) -> Result<crate::plugins::macos::image::Image, Problem> {
    let mut file = open_bridge(crate::plugins::macos::regular(path))?;
    let image =
        crate::plugins::macos::image::Image::read(&mut file).map_err(|err| match err.kind() {
            ErrorKind::Unsupported => Architecture,
            ErrorKind::UnexpectedEof | ErrorKind::InvalidData => Invalid,
            _ => Unreadable,
        })?;
    if !image.is_library() {
        return Err(Invalid);
    }
    for name in [API, MARKER, EDITOR_WINDOW, EDITOR_SCALE] {
        if !image.function(&name[..name.len() - 1]) {
            return Err(if name == API { Invalid } else { Incompatible });
        }
    }
    Ok(image)
}

#[cfg(any(test, not(all(target_os = "macos", target_arch = "aarch64"))))]
fn read<const N: usize>(file: &mut (impl Read + Seek), offset: u64) -> Result<[u8; N], Problem> {
    let mut bytes = [0; N];
    file.seek(SeekFrom::Start(offset))
        .and_then(|_| file.read_exact(&mut bytes))
        .map_err(|e| match e.kind() {
            ErrorKind::UnexpectedEof => Invalid,
            _ => Unreadable,
        })?;
    Ok(bytes)
}

#[cfg(any(test, not(all(target_os = "macos", target_arch = "aarch64"))))]
fn word(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

#[cfg(any(test, not(all(target_os = "macos", target_arch = "aarch64"))))]
fn dword(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[cfg(any(test, not(all(target_os = "macos", target_arch = "aarch64"))))]
fn inspect(file: &mut (impl Read + Seek)) -> Result<(), Problem> {
    let dos = read::<64>(file, 0)?;
    let pe = u64::from(dword(&dos, 60));
    if &dos[..2] != b"MZ" || pe < 64 {
        return Err(Invalid);
    }
    let header = read::<24>(file, pe)?;
    if &header[..4] != b"PE\0\0" || word(&header, 22) & 0x2000 == 0 {
        return Err(Invalid);
    }
    if word(&header, 4) != 0x8664 {
        return Err(Architecture);
    }
    let sections = word(&header, 6);
    let optional = word(&header, 20);
    if !(1..=96).contains(&sections) || optional < 120 {
        return Err(Invalid);
    }
    let opt = read::<120>(file, pe + 24)?;
    if word(&opt, 0) != 0x20b {
        return Err(Architecture);
    }
    let exports = dword(&opt, 112);
    let size = dword(&opt, 116);
    if dword(&opt, 108) == 0 || exports == 0 || size < 40 {
        return Err(Invalid);
    }
    let export_end = exports.checked_add(size).ok_or(Invalid)?;
    let table = pe + 24 + u64::from(optional);
    let sections = (0..sections)
        .map(|i| read::<40>(file, table + u64::from(i) * 40))
        .collect::<Result<Vec<_>, _>>()?;
    // Translate only ranges backed by section data, never zero-filled tails.
    let raw_offset = |rva: u32, len: u32, code: bool| {
        sections
            .iter()
            .find_map(|s| {
                let delta = rva.checked_sub(dword(s, 12))?;
                let raw = dword(s, 20);
                let executable = dword(s, 36) & 0x2000_0000 != 0;
                (raw != 0 && (!code || executable) && delta.checked_add(len)? <= dword(s, 16))
                    .then(|| u64::from(raw) + u64::from(delta))
            })
            .ok_or(Invalid)
    };
    let offset = |rva, len| raw_offset(rva, len, false);
    let dir = read::<40>(file, offset(exports, 40)?)?;
    let functions = dword(&dir, 20);
    let count = dword(&dir, 24);
    // The packaged bridge has only a handful of exports. Bound every poll.
    if !(1..=4096).contains(&count) || !(1..=4096).contains(&functions) {
        return Err(Invalid);
    }
    let addresses = offset(dword(&dir, 28), functions * 4)?;
    let names = offset(dword(&dir, 32), count * 4)?;
    let ordinals = offset(dword(&dir, 36), count * 2)?;
    let (mut api, mut abi, mut window, mut scale) = (false, false, false, false);
    for i in 0..u64::from(count) {
        let rva = u32::from_le_bytes(read(file, names + 4 * i)?);
        let name = read::<{ API.len() }>(file, offset(rva, API.len() as u32)?)?;
        let found = if name == API {
            &mut api
        } else if MARKER.starts_with(&name)
            && read::<{ MARKER.len() }>(file, offset(rva, MARKER.len() as u32)?)? == MARKER
        {
            &mut abi
        } else if EDITOR_SCALE.starts_with(&name)
            && read::<{ EDITOR_SCALE.len() }>(file, offset(rva, EDITOR_SCALE.len() as u32)?)?
                == EDITOR_SCALE
        {
            &mut scale
        } else if EDITOR_WINDOW.starts_with(&name)
            && read::<{ EDITOR_WINDOW.len() }>(file, offset(rva, EDITOR_WINDOW.len() as u32)?)?
                == EDITOR_WINDOW
        {
            &mut window
        } else {
            continue;
        };
        let ordinal = u16::from_le_bytes(read(file, ordinals + 2 * i)?) as u32;
        if ordinal >= functions {
            return Err(Invalid);
        }
        let target = u32::from_le_bytes(read(file, addresses + 4 * u64::from(ordinal))?);
        if target == 0 || (exports..export_end).contains(&target) {
            return Err(Invalid);
        }
        read::<1>(file, raw_offset(target, 1, true)?)?;
        *found = true;
        if api && abi && window && scale {
            return Ok(());
        }
    }
    Err(if api { Incompatible } else { Invalid })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::io::Cursor;

    fn put(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    // Only synthetic file data. The export directory and code RVAs are in
    // different sections, both at offsets distinct from their addresses.
    pub(in super::super) fn fixture() -> Vec<u8> {
        let mut bytes = vec![0; 0x600];
        bytes[..2].copy_from_slice(b"MZ");
        put(&mut bytes, 60, 0x80);
        bytes[0x80..0x86].copy_from_slice(b"PE\0\0\x64\x86");
        bytes[0x86] = 2;
        bytes[0x94] = 240;
        bytes[0x97] = 0x20;
        bytes[0x98..0x9a].copy_from_slice(&0x20bu16.to_le_bytes());
        put(&mut bytes, 0x98 + 108, 16);
        put(&mut bytes, 0x98 + 112, 0x2000);
        put(&mut bytes, 0x98 + 116, 0x100);
        for (section, rva, raw) in [(0x188, 0x1000, 0x200), (0x1b0, 0x2000, 0x400)] {
            put(&mut bytes, section + 8, 0x200);
            put(&mut bytes, section + 12, rva);
            put(&mut bytes, section + 16, 0x200);
            put(&mut bytes, section + 20, raw);
        }
        put(&mut bytes, 0x188 + 36, 0x2000_0000);
        put(&mut bytes, 0x414, 4);
        put(&mut bytes, 0x418, 4);
        put(&mut bytes, 0x41c, 0x2040);
        put(&mut bytes, 0x420, 0x2050);
        put(&mut bytes, 0x424, 0x2060);
        put(&mut bytes, 0x440, 0x1000);
        put(&mut bytes, 0x444, 0x1010);
        put(&mut bytes, 0x448, 0x1020);
        put(&mut bytes, 0x44c, 0x1030);
        put(&mut bytes, 0x450, 0x2080);
        put(&mut bytes, 0x454, 0x20a0);
        put(&mut bytes, 0x458, 0x20c0);
        put(&mut bytes, 0x45c, 0x20e0);
        bytes[0x462] = 1;
        bytes[0x464] = 2;
        bytes[0x466] = 3;
        bytes[0x480..0x480 + MARKER.len()].copy_from_slice(MARKER);
        bytes[0x4a0..0x4a0 + API.len()].copy_from_slice(API);
        bytes[0x4c0..0x4c0 + EDITOR_WINDOW.len()].copy_from_slice(EDITOR_WINDOW);
        bytes[0x4e0..0x4e0 + EDITOR_SCALE.len()].copy_from_slice(EDITOR_SCALE);
        bytes
    }

    fn probe(bytes: &[u8]) -> Result<(), Problem> {
        inspect(&mut Cursor::new(bytes))
    }

    #[test]
    fn mpe_api_header_rejects_old_note_layout_even_with_matching_sizes() {
        let header = ApiHeader {
            version: 9,
            size: 104,
            block_size: 12072,
            status_size: 428,
        };
        assert!(header.matches());
        assert!(
            !ApiHeader {
                version: 8,
                ..header
            }
            .matches()
        );
        assert!(
            !ApiHeader {
                version: 10,
                ..header
            }
            .matches()
        );
        assert!(
            !ApiHeader {
                size: 103,
                ..header
            }
            .matches()
        );
        assert!(
            !ApiHeader {
                block_size: 12071,
                ..header
            }
            .matches()
        );
        assert!(
            !ApiHeader {
                status_size: 427,
                ..header
            }
            .matches()
        );
    }

    #[test]
    fn requires_exact_named_exports_for_the_current_abi() {
        assert_eq!(MARKER, format!("velto_vst3_abi_{ABI}\0").as_bytes());
        let mut bytes = fixture();
        assert_eq!(probe(&bytes), Ok(()));
        bytes[0x48f] = b'8';
        assert_eq!(probe(&bytes), Err(Incompatible));
        bytes[0x48f] = b'9';
        bytes[0x490] = b'0';
        assert_eq!(probe(&bytes), Err(Incompatible));
        // The marker string is still in the file but has no export.
        let mut bytes = fixture();
        put(&mut bytes, 0x450, 0x20a0);
        assert_eq!(probe(&bytes), Err(Incompatible));
        put(&mut bytes, 0x450, 0x2080);
        bytes[0x4a0] = b'X';
        assert_eq!(probe(&bytes), Err(Invalid));
    }

    #[test]
    fn abi_9_requires_the_exact_editor_window_export() {
        let mut bytes = fixture();
        // The ABI 9 table and marker alone cannot provide a frame.
        put(&mut bytes, 0x414, 2);
        put(&mut bytes, 0x418, 2);
        assert_eq!(probe(&bytes), Err(Incompatible));
        for (index, replacement) in [
            (EDITOR_WINDOW.len() - 2, b'1'),
            (EDITOR_WINDOW.len() - 1, b'0'),
        ] {
            let mut bytes = fixture();
            bytes[0x4c0 + index] = replacement;
            assert_eq!(probe(&bytes), Err(Incompatible));
        }
    }

    #[test]
    fn abi_9_requires_the_exact_editor_scale_export() {
        let mut bytes = fixture();
        // The former three exports plus an unrelated string are insufficient.
        put(&mut bytes, 0x414, 3);
        put(&mut bytes, 0x418, 3);
        assert_eq!(probe(&bytes), Err(Incompatible));
        for (index, replacement) in [
            (EDITOR_SCALE.len() - 2, b'2'),
            (EDITOR_SCALE.len() - 1, b'0'),
        ] {
            let mut bytes = fixture();
            bytes[0x4e0 + index] = replacement;
            assert_eq!(probe(&bytes), Err(Incompatible));
        }
    }

    #[test]
    fn rejects_wrong_machine_non_dll_and_malformed_tables() {
        for (at, value, expected) in [
            (0x84, 0x0002014c, Architecture),
            (0x84, 0x0002aa64, Architecture),
            (0x98, 0x10b, Architecture),
            (0x96, 0, Invalid),
            (60, u32::MAX, Invalid),
            (0x418, u32::MAX, Invalid),
            (0x420, u32::MAX, Invalid),
            (0x450, 0x21ff, Invalid),
            (0x460, 4, Invalid),
            (0x440, 0, Invalid),
            (0x440, 0x2080, Invalid),
            (0x464, 4, Invalid),
            (0x466, 4, Invalid),
            (0x44c, 0, Invalid),
            (0x44c, 0x20e0, Invalid),
            (0x44c, 0x2100, Invalid),
            (0x448, 0, Invalid),
            (0x448, 0x20c0, Invalid),
            (0x448, 0x2100, Invalid),
        ] {
            let mut bytes = fixture();
            put(&mut bytes, at, value);
            assert_eq!(probe(&bytes), Err(expected), "offset {at:x}");
        }
        let bytes = fixture();
        for end in 0..0x4e0 + EDITOR_SCALE.len() {
            assert_eq!(probe(&bytes[..end]), Err(Invalid), "length {end}");
        }
    }
}

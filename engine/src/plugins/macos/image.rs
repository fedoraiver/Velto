//! Inspect file bytes only. Offsets in load commands are relative to the
//! selected Mach-O slice, never to the universal container.
use std::{
    fs::File,
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    ops::Range,
};

const ARM64: u32 = 0x0100_000c;
const MAX_TABLE: u64 = 4 * 1024 * 1024;

fn invalid() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "Invalid Mach-O image")
}

fn architecture() -> io::Error {
    io::Error::new(ErrorKind::Unsupported, "Expected a macOS arm64 image")
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn wide(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

fn slice(file: &mut File) -> io::Result<Range<u64>> {
    file.rewind()?;
    let size = file.metadata()?.len();
    let mut header = [0; 8];
    file.read_exact(&mut header)?;
    let stride = match u32::from_be_bytes(header[..4].try_into().unwrap()) {
        0xcafe_babe => 20,
        0xcafe_babf => 32,
        _ if word(&header, 0) == 0xfeed_facf => return Ok(0..size),
        _ => return Err(architecture()),
    };
    let count = word(&header, 4).swap_bytes();
    if !(1..=64).contains(&count) {
        return Err(invalid());
    }
    let table_end = 8 + u64::from(count) * stride as u64;
    let mut ranges = Vec::new();
    let mut selected = None;
    for _ in 0..count {
        let mut entry = [0; 32];
        file.read_exact(&mut entry[..stride])?;
        let big = |at| word(&entry, at).swap_bytes();
        let (offset, length, align) = if stride == 20 {
            (u64::from(big(8)), u64::from(big(12)), big(16))
        } else {
            (
                wide(&entry, 8).swap_bytes(),
                wide(&entry, 16).swap_bytes(),
                big(24),
            )
        };
        let end = offset.checked_add(length).ok_or_else(invalid)?;
        if offset < table_end
            || length < 32
            || end > size
            || align > 31
            || offset % (1 << align) != 0
            || ranges
                .iter()
                .any(|r: &Range<u64>| offset < r.end && r.start < end)
        {
            return Err(invalid());
        }
        ranges.push(offset..end);
        if big(0) == ARM64 && big(4) == 0 && selected.replace(offset..end).is_some() {
            return Err(invalid());
        }
    }
    selected.ok_or_else(architecture)
}

fn table(file: &mut File, image: &Range<u64>, offset: u32, size: u32) -> io::Result<Vec<u8>> {
    let size = u64::from(size);
    let offset = u64::from(offset);
    if size > MAX_TABLE || offset + size > image.end - image.start {
        return Err(invalid());
    }
    file.seek(SeekFrom::Start(image.start + offset))?;
    let mut data = vec![0; size as usize];
    file.read_exact(&mut data)?;
    Ok(data)
}

pub(in crate::plugins) struct Image {
    dylib: bool,
    exports: Vec<u8>,
    code: Vec<Range<u64>>,
}

impl Image {
    pub(in crate::plugins) fn read(file: &mut File) -> io::Result<Self> {
        let image = slice(file)?;
        let h = table(file, &image, 0, 32)?;
        if word(&h, 0) != 0xfeed_facf || word(&h, 4) != ARM64 || word(&h, 8) != 0 {
            return Err(architecture());
        }
        let dylib = match word(&h, 12) {
            6 => true,  // MH_DYLIB
            8 => false, // MH_BUNDLE
            _ => return Err(invalid()),
        };
        let bytes = table(file, &image, 32, word(&h, 20))?;
        let mut commands = bytes.as_slice();
        let mut mac = false;
        let mut exports = None;
        let mut code = Vec::new();
        let mut base = None;
        for _ in 0..word(&h, 16) {
            if commands.len() < 8 {
                return Err(invalid());
            }
            let size = word(commands, 4) as usize;
            if size < 8 || size % 8 != 0 || size > commands.len() {
                return Err(invalid());
            }
            let (cmd, rest) = commands.split_at(size);
            commands = rest;
            match word(cmd, 0) {
                0x32 if size >= 24 && word(cmd, 8) == 1 => mac = true, // LC_BUILD_VERSION
                0x24 if size == 16 => mac = true,                      // LC_VERSION_MIN_MACOSX
                0x32 | 0x25 | 0x2f | 0x30 => return Err(architecture()),
                0x19 if size >= 72 => {
                    // LC_SEGMENT_64
                    let address = wide(cmd, 24);
                    let vm_size = wide(cmd, 32);
                    let offset = wide(cmd, 40);
                    let length = wide(cmd, 48);
                    let sections = u64::from(word(cmd, 64));
                    if 72 + 80 * sections != size as u64
                        || length > vm_size
                        || offset
                            .checked_add(length)
                            .is_none_or(|end| end > image.end - image.start)
                    {
                        return Err(invalid());
                    }
                    let header_end = 32 + bytes.len() as u64;
                    if offset == 0
                        && length > 0
                        && (length < header_end || base.replace(address).is_some())
                    {
                        return Err(invalid());
                    }
                    if word(cmd, 60) & 4 != 0 && length > 0 {
                        // Even in an executable __TEXT segment the load
                        // commands cannot be used as a function entry.
                        let start = address
                            .checked_add(header_end.saturating_sub(offset))
                            .ok_or_else(invalid)?;
                        let end = address.checked_add(length).ok_or_else(invalid)?;
                        if start < end {
                            code.push(start..end);
                        }
                    }
                }
                0x8000_0033 | 0x22 | 0x8000_0022 => {
                    let at = match (word(cmd, 0), size) {
                        (0x8000_0033, 16) => 8,
                        (0x22 | 0x8000_0022, 48) => 40,
                        _ => return Err(invalid()),
                    };
                    let region = (word(cmd, at), word(cmd, at + 4));
                    if region.1 > 0 && exports.replace(region).is_some_and(|old| old != region) {
                        return Err(invalid());
                    }
                }
                0x19 => return Err(invalid()),
                _ => {}
            }
        }
        if !mac {
            return Err(architecture());
        }
        if !commands.is_empty() || code.is_empty() {
            return Err(invalid());
        }
        let base = base.ok_or_else(invalid)?;
        for range in &mut code {
            range.start = range.start.checked_sub(base).ok_or_else(invalid)?;
            range.end -= base;
        }
        let exports = match exports {
            Some((at, len)) => table(file, &image, at, len)?,
            None => vec![],
        };
        Ok(Self {
            dylib,
            exports,
            code,
        })
    }

    pub(in crate::plugins) fn is_library(&self) -> bool {
        self.dylib
    }

    // Follow only the requested spelling. Each edge consumes at least one
    // byte, so even a cyclic trie cannot force unbounded traversal.
    pub(in crate::plugins) fn function(&self, name: &[u8]) -> bool {
        let mut target = Vec::from(b"_".as_slice());
        target.extend_from_slice(name);
        let mut key = target.as_slice();
        let mut node = self.exports.as_slice();
        loop {
            let Some(len) = leb(&mut node) else {
                return false;
            };
            let Some((mut terminal, children)) = node.split_at_checked(len as usize) else {
                return false;
            };
            if key.is_empty() {
                // Regular, directly defined code only. Reject re-exports,
                // absolute symbols, thread-local data and resolver stubs.
                return leb(&mut terminal) == Some(0)
                    && leb(&mut terminal).is_some_and(|address| {
                        address.is_multiple_of(4)
                            && self.code.iter().any(|range| range.contains(&address))
                    })
                    && terminal.is_empty();
            }
            let Some((&count, mut edges)) = children.split_first() else {
                return false;
            };
            let mut next = None;
            for _ in 0..count {
                let Some(n) = edges.iter().position(|&b| b == 0) else {
                    return false;
                };
                if n == 0 {
                    return false;
                }
                let edge = &edges[..n];
                edges = &edges[n + 1..];
                let Some(at) = leb(&mut edges) else {
                    return false;
                };
                if let Some(rest) = key.strip_prefix(edge) {
                    next = self.exports.get(at as usize..).map(|node| (rest, node));
                    break;
                }
            }
            let Some(pair) = next else { return false };
            (key, node) = pair;
        }
    }
}

fn leb(input: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = input.split_first()?;
        *input = rest;
        if shift == 63 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 127) << shift;
        if byte & 128 == 0 {
            return Some(value);
        }
    }
    None
}

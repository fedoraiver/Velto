//! Velto package v1. The magic and a little-endian u32 byte count precede a
//! UTF-8 JSON header. Regular file bodies follow in header order, uncompressed.
//! The trailer is SHA-256(prefix, header, SHA-256(body 1), ..., SHA-256(body n)).
//! It detects corruption, never grants access to anything outside the package.
mod files;
mod inventory;
pub(crate) mod links;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};

const MAGIC: &[u8; 8] = b"VELTOPK\0";
const VERSION: u32 = 1;
const MIB: u64 = 1024 * 1024;
const MAX_HEADER: usize = 4 * MIB as usize;
const MAX_FILES: usize = 16_384;
const MAX_BLOBS: u64 = 256 * MIB;
pub(crate) const MAX_MEDIA: usize = 4096;
pub(crate) const MAX_MEDIA_BYTES: u64 = 1024 * MIB;
pub(crate) const MAX_LINKS: u64 = 8 * MIB;
const PROJECT: &str = "project.velto";
// This optional final member never enters the editable tree or its inventory.
const HISTORY: &str = ".velto-workspace-history";
const MAX_HISTORY: u64 = 512 * MIB;
pub(crate) const LINKS: &str = ".velto-links.json";
const RESOURCES: &str = ".velto-resources";
type Index = BTreeMap<PathBuf, [u8; 32]>;

/// Pin the resource directory with the same ancestry checks as package extraction.
pub(crate) fn resource_directory(project: &Path, create: bool) -> io::Result<fs::File> {
    let parent = project
        .parent()
        .ok_or_else(|| invalid("Missing project directory."))?;
    let _root = files::directory(parent)?;
    let store = crate::plugin_state::resources::Store::beside(project);
    files::directory(store.directory(create)?)
}

/// Return the exact preimage only for an unreferenced object that fits the
/// checkout. Once either the text or the retained index claims it, keep it.
pub(crate) fn archive_preimage(
    path: &Path,
    incoming: &crate::plugin_state::resources::Resource,
) -> io::Result<Option<[u8; 32]>> {
    if !crate::package_workspace::internal(path) {
        // Multiple loose snapshots can share a resource directory.
        return Ok(None);
    }
    let source = inventory::read(path, inventory::MAX_PROJECT)?;
    let text = std::str::from_utf8(&source).map_err(|_| invalid("Invalid UTF-8 project."))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (project, states) = crate::format::parse_with_states(text).map_err(invalid)?;
    let pool = crate::resource_pool::Pool::open(path, &project, text, &states)?;
    let mut blobs = pool.stored_blobs();
    if let Some(known) = blobs.iter().find(|key| key.digest() == incoming.digest()) {
        if *known != incoming {
            return Err(invalid("Conflicting lengths for one package resource."));
        }
        return Ok(None);
    }
    blobs.insert(incoming);
    if blobs.len() >= MAX_FILES || blobs.iter().map(|key| key.len() as u64).sum::<u64>() > MAX_BLOBS
    {
        return Err(invalid(
            "The ARA capture would exceed the package resource quota.",
        ));
    }
    let mut preimage = Sha256::new_with_prefix(Sha256::digest(&source));
    if let Some(stamp) = pool.manifest_stamp() {
        preimage.update(stamp);
    }
    Ok(Some(preimage.finalize().into()))
}

/// Reserved layout for generated copies. The spelling alone grants no read access.
pub(crate) fn freeze_path(path: &str) -> bool {
    let Some((name, extension)) = path
        .strip_prefix("Media/")
        .and_then(|file| file.rsplit_once('.'))
    else {
        return false;
    };
    let Some((kind, id)) = name.split_once('_') else {
        return false;
    };
    matches!(
        (kind, extension),
        ("freeze" | "take" | "consolidated", "wav") | ("import", "wav" | "aif" | "aiff")
    ) && id.len() == 32
        && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn invalid(reason: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.into())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    version: u32,
    media_mode: String,
    files: Vec<Member>,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Member {
    path: String,
    bytes: u64,
}

fn prefix(header: &[u8]) -> io::Result<Vec<u8>> {
    if header.len() > MAX_HEADER {
        return Err(invalid("The package header exceeds 4 MiB."));
    }
    let mut bytes = Vec::with_capacity(12 + header.len());
    bytes.extend(MAGIC);
    bytes.extend((header.len() as u32).to_le_bytes());
    bytes.extend(header);
    Ok(bytes)
}

fn transfer(
    input: &mut impl Read,
    output: &mut impl Write,
    mut bytes: u64,
    buffer: &mut [u8],
) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    while bytes != 0 {
        let count = bytes.min(buffer.len() as u64) as usize;
        let chunk = &mut buffer[..count];
        input.read_exact(chunk)?;
        output.write_all(chunk)?;
        hash.update(chunk);
        bytes -= count as u64;
    }
    Ok(hash.finalize().into())
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn write(root: &Path, output: &mut fs::File, media_mode: &str) -> Result<(), String> {
    write_indexed(root, output, media_mode).map(|_| ())
}

/// Return the hashes of the bytes actually streamed, so the workspace can
/// detect subsequent edits without reopening or unpacking the new package.
pub(crate) fn write_indexed(
    root: &Path,
    output: &mut fs::File,
    media_mode: &str,
) -> Result<Index, String> {
    encode(root, output, media_mode, None, &|name| root.join(name))
        .map_err(|e| format!("Could not write Velto package. {e}"))
}

pub(crate) fn encode(
    root: &Path,
    output: &mut fs::File,
    mode: &str,
    history: Option<&[u8]>,
    resolve: &impl Fn(&str) -> PathBuf,
) -> io::Result<Index> {
    if output.metadata()?.len() != 0 || output.stream_position()? != 0 {
        return Err(invalid("Expected an empty package output file."));
    }
    encode_with(root, mode, history, resolve, |_| Ok(output)).map(|(_, index)| index)
}

/// Reserve the exact validated size. A growing buffer can otherwise double
/// in capacity while the other complete history image is still in memory.
pub(crate) fn preview(
    root: &Path,
    mode: &str,
    history: Option<&[u8]>,
    resolve: &impl Fn(&str) -> PathBuf,
) -> io::Result<(Vec<u8>, Index)> {
    encode_with(root, mode, history, resolve, |size| {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(size).map_err(io::Error::other)?;
        Ok(bytes)
    })
}

fn encode_with<W: Write>(
    root: &Path,
    mode: &str,
    history: Option<&[u8]>,
    resolve: &impl Fn(&str) -> PathBuf,
    start: impl FnOnce(usize) -> io::Result<W>,
) -> io::Result<(W, Index)> {
    let _root = files::directory(root)?;
    let (mut header, expected) = inventory::select_with_media(root, mode, None, resolve)?;
    let mut payload = header.validate()?;
    if let Some(data) = history {
        if data.is_empty() || data.len() as u64 > MAX_HISTORY || header.files.len() >= MAX_FILES {
            return Err(invalid("Package history exceeds the member limits."));
        }
        payload += data.len() as u64;
        header.files.push(Member {
            path: HISTORY.into(),
            bytes: data.len() as u64,
        });
    }
    let prefix = prefix(&serde_json::to_vec(&header)?)?;
    let mut output = start(prefix.len() + payload as usize + 32)?;
    output.write_all(&prefix)?;
    let mut digest = Sha256::new_with_prefix(&prefix);
    let mut index = Index::new();
    let mut buffer = vec![0; 64 * 1024];
    for member in &header.files {
        if member.path == HISTORY {
            let data = history.ok_or_else(|| invalid("Missing history member."))?;
            output.write_all(data)?;
            digest.update(Sha256::digest(data));
            continue;
        }
        let mut file = files::open(&resolve(&member.path))?;
        let hash = transfer(&mut file, &mut output, member.bytes, &mut buffer)?;
        if file.read(&mut [0])? != 0 {
            return Err(invalid("A package source changed during collection."));
        }
        digest.update(hash);
        index.insert(PathBuf::from(&member.path), hash);
    }
    inventory::verify(&expected, &index)?;
    output.write_all(&digest.finalize())?;
    Ok((output, index))
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn unpack(input: &Path, root: &Path) -> Result<String, String> {
    unpack_indexed(input, root).map(|(mode, _)| mode)
}

pub(crate) fn unpack_indexed(input: &Path, root: &Path) -> Result<(String, Index), String> {
    let unpack = || {
        let mut input = files::open(input)?;
        let len = input.metadata()?.len();
        decode(&mut input, len, root)
    };
    unpack().map_err(|e| format!("Could not open Velto package. {e}"))
}

pub(crate) fn unpack_snapshot(mut input: &[u8], root: &Path) -> io::Result<(String, Index)> {
    let len = input.len() as u64;
    decode(&mut input, len, root)
}

fn detach_history(header: &mut Header) -> io::Result<u64> {
    if header.files.last().is_none_or(|m| m.path != HISTORY) {
        return Ok(0);
    }
    let bytes = header.files.pop().unwrap().bytes;
    if !(1..=MAX_HISTORY).contains(&bytes) || header.files.len() >= MAX_FILES {
        return Err(invalid("Invalid package history member."));
    }
    Ok(bytes)
}

// Called only for the exact outer version already verified by the workspace.
pub(crate) fn verified_history(bytes: &[u8]) -> io::Result<Option<&[u8]>> {
    let size = u32::from_le_bytes(
        bytes
            .get(8..12)
            .ok_or_else(|| invalid("Missing header."))?
            .try_into()
            .unwrap(),
    ) as usize;
    let mut header: Header = serde_json::from_slice(
        bytes
            .get(12..12 + size)
            .ok_or_else(|| invalid("Missing header."))?,
    )?;
    let len = detach_history(&mut header)? as usize;
    if len == 0 {
        return Ok(None);
    }
    let start = 12 + size + header.validate()? as usize;
    if start + len + 32 != bytes.len() {
        return Err(invalid("Invalid history boundary."));
    }
    Ok(Some(&bytes[start..start + len]))
}

fn decode(input: &mut impl Read, len: u64, root: &Path) -> io::Result<(String, Index)> {
    let mut prefix = [0; 12];
    input.read_exact(&mut prefix)?;
    if &prefix[..8] != MAGIC {
        return Err(invalid("Expected a Velto package."));
    }
    let size = u32::from_le_bytes(prefix[8..].try_into().unwrap()) as usize;
    if size > MAX_HEADER {
        return Err(invalid("The package header exceeds 4 MiB."));
    }
    let mut bytes = vec![0; size];
    input.read_exact(&mut bytes)?;
    let mut header: Header = serde_json::from_slice(&bytes)?;
    let history = detach_history(&mut header)?;
    let payload = header.validate()? + history;
    if len != 12 + size as u64 + payload + 32 {
        return Err(invalid("The package length does not match its header."));
    }
    let mut digest = Sha256::new_with_prefix(prefix);
    digest.update(&bytes);
    let mut index = Index::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut extraction = files::Extraction::start(root)?;
    for member in &header.files {
        let mut file = extraction.create(&member.path)?;
        let hash = transfer(input, &mut file, member.bytes, &mut buffer)?;
        digest.update(hash);
        index.insert(PathBuf::from(&member.path), hash);
    }
    if history != 0 {
        digest.update(transfer(input, &mut io::sink(), history, &mut buffer)?);
    }
    let mut trailer = [0; 32];
    input.read_exact(&mut trailer)?;
    if input.read(&mut [0])? != 0 || digest.finalize()[..] != trailer {
        return Err(invalid("The package integrity check failed."));
    }
    // A valid checksum alone cannot establish that an entry belongs to this
    // project. Reject injected files, other owners' indices and missing blobs.
    let (selected, expected) = inventory::select(root, &header.media_mode, None)?;
    if selected.files != header.files {
        return Err(invalid("The package contents do not match the project."));
    }
    inventory::verify(&expected, &index)?;
    extraction.finish();
    Ok((header.media_mode, index))
}

/// Check the projected inventory before the job has produced its bytes.
pub(crate) fn check_freeze(root: &Path, mode: &str, path: &str, bytes: u64) -> io::Result<()> {
    check_draft_freeze(root, mode, path, bytes, &|name| root.join(name))
}

pub(crate) fn check_draft_freeze(
    root: &Path,
    mode: &str,
    path: &str,
    bytes: u64,
    resolve: &impl Fn(&str) -> PathBuf,
) -> io::Result<()> {
    let (header, _) = inventory::select_with_media(root, mode, Some((path, bytes)), resolve)?;
    header.validate()?;
    prefix(&serde_json::to_vec(&header)?)?;
    Ok(())
}

/// Select only live or retained members. A sparse checkout supplies the
/// trusted media hashes separately and verifies its local tree afterwards.
pub(crate) fn draft_index(
    root: &Path,
    mode: &str,
    resolve: &impl Fn(&str) -> PathBuf,
    media: &Index,
) -> io::Result<Index> {
    let _guard = files::directory(root)?;
    let (header, expected) = inventory::select_with_media(root, mode, None, resolve)?;
    header.validate()?;
    prefix(&serde_json::to_vec(&header)?)?;
    let mut index = Index::new();
    for Member { path, bytes } in header.files {
        let key = PathBuf::from(&path);
        let hash = if path.starts_with("Media/") {
            *media
                .get(&key)
                .ok_or_else(|| invalid("Unrecognized draft media."))?
        } else if let Some(hash) = expected.get(&key) {
            *hash
        } else {
            let mut hash = Sha256::new();
            let file = files::open(&root.join(&path))?;
            if io::copy(&mut file.take(bytes + 1), &mut hash)? != bytes {
                return Err(invalid("A draft resource changed size."));
            }
            hash.finalize().into()
        };
        index.insert(key, hash);
    }
    inventory::verify(&expected, &index)?;
    Ok(index)
}

/// Validate the delta before joining any supplied name to a writable root.
/// Full quotas and membership are checked again on the resulting inventory.
pub(crate) fn validate_draft(
    mode: &str,
    source: &str,
    entries: &BTreeMap<PathBuf, Vec<u8>>,
) -> io::Result<()> {
    let mut files = vec![Member {
        path: PROJECT.into(),
        bytes: source.len() as u64,
    }];
    if mode == "symlink" && !entries.contains_key(Path::new(LINKS)) {
        files.push(Member {
            path: LINKS.into(),
            bytes: 0,
        });
    }
    for (key, data) in entries {
        let name = key.to_str().ok_or_else(|| invalid("Invalid draft path."))?;
        let path = if cfg!(windows) {
            name.replace('\\', "/")
        } else {
            name.to_owned()
        };
        if !(path.starts_with(".velto-resources/") || path == LINKS || freeze_path(&path)) {
            return Err(invalid("Unexpected draft entry."));
        }
        files.push(Member {
            path,
            bytes: data.len() as u64,
        });
    }
    Header {
        version: VERSION,
        media_mode: mode.into(),
        files,
    }
    .validate()?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod examples {
    use super::{PROJECT, Path, PathBuf};

    pub const CONTROLS: &str = "examples/adapters/controls/Controls.veltopack";
    pub const EDITOR: &str = "examples/adapters/editor/Editor.veltopack";
    pub const OFFLINE: &str = "examples/adapters/offline/Offline.veltopack";

    pub fn path(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join(name)
    }

    pub fn unpack(name: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        super::unpack(&path(name), dir.path()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let project = dir.path().join(PROJECT);
        (dir, project)
    }
}

#[cfg(test)]
fn example_source(name: &str) -> String {
    let (_dir, project) = examples::unpack(name);
    fs::read_to_string(project).unwrap()
}

#[cfg(test)]
pub(crate) fn sketch_source() -> &'static str {
    static SOURCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SOURCE.get_or_init(|| example_source("assets/templates/Sketch.veltopack"))
}

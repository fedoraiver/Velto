//! Keep the original envelope, and a distinct Git blob for each uncompressed
//! v1 package member. Package paths never become Git commands or disk paths.
use super::{git, oid, runner, utf8};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    fmt::Write as _,
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const INVALID: &str = "Invalid or incomplete Git project snapshot.";
const MAX_PACKAGE: usize = 2 * 1024 * 1024 * 1024;
const MAX_HEADER: usize = 4 * 1024 * 1024;
const MAX_FILES: usize = 16_384;
const PROJECT: &str = "project.velto";

#[derive(Deserialize)]
struct Header {
    version: u32,
    files: Vec<Member>,
}

#[derive(Deserialize)]
struct Member {
    path: String,
    bytes: usize,
}

pub(super) struct Part<'a> {
    name: String,
    bytes: &'a [u8],
    hash: [u8; 32],
}

impl<'a> Part<'a> {
    fn new(name: String, bytes: &'a [u8]) -> Self {
        Self {
            name,
            bytes,
            hash: Sha256::digest(bytes).into(),
        }
    }
}

// The caller still validates the full project inventory and permissions via
// package::unpack_indexed before using the returned bytes as a project.
pub(super) fn parts(bytes: &[u8]) -> Result<Vec<Part<'_>>, String> {
    if bytes.len() > MAX_PACKAGE || bytes.len() < 44 || &bytes[..8] != b"VELTOPK\0" {
        return Err(INVALID.into());
    }
    let size = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if size > MAX_HEADER || size > bytes.len() - 44 {
        return Err(INVALID.into());
    }
    let (prefix, mut rest) = bytes.split_at(12 + size);
    let header: Header = serde_json::from_slice(&prefix[12..]).map_err(|_| INVALID)?;
    if header.version != 1
        || header.files.len() > MAX_FILES
        || header.files.iter().filter(|m| m.path == PROJECT).count() != 1
    {
        return Err(INVALID.into());
    }
    let mut parts = vec![Part::new("prefix".into(), prefix)];
    let mut checksum = Sha256::new_with_prefix(prefix);
    for (i, member) in header.files.iter().enumerate() {
        let (body, tail) = rest.split_at_checked(member.bytes).ok_or(INVALID)?;
        let name = if member.path == PROJECT {
            PROJECT.to_owned()
        } else {
            format!("part-{i:05}")
        };
        let part = Part::new(name, body);
        checksum.update(part.hash);
        parts.push(part);
        rest = tail;
    }
    if rest.len() != 32 || checksum.finalize()[..] != *rest {
        return Err(INVALID.into());
    }
    parts.push(Part::new("trailer".into(), rest));
    Ok(parts)
}

pub(super) type Cache = BTreeMap<[u8; 32], String>;

#[cfg(test)]
thread_local! {
    pub(super) static INTERRUPT_IMPORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) struct Commit<'a> {
    pub(super) parts: &'a [Part<'a>],
    pub(super) author: &'a str,
    pub(super) committer: &'a str,
    pub(super) body: &'a str,
}

/// Import the baseline (if needed) and candidate together. The temporary
/// branch is reset to unborn before Git writes refs. Only the caller's
/// compare-and-swap transactions may update the publication refs.
pub(super) fn store(
    repo: &Path,
    parent: Option<&str>,
    commits: &[Commit<'_>],
    mut known: Cache,
) -> Result<String, String> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "Invalid Git timestamp.")?
        .as_secs();
    let branch = format!("refs/velto-import/{:032x}", rand::random::<u128>());
    #[cfg(test)]
    let interrupt = INTERRUPT_IMPORT.take();
    let result = runner::run(
        repo,
        &["fast-import", "--quiet", "--done"],
        |input| {
            let mut stdin = BufWriter::new(input);
            // Reserve the first marks for commits. Reuse verified object IDs
            // from the parent and marks for identical bytes in this batch.
            let mut mark = commits.len();
            for (i, commit) in commits.iter().enumerate() {
                for part in commit.parts {
                    if let Entry::Vacant(slot) = known.entry(part.hash) {
                        mark += 1;
                        writeln!(stdin, "blob\nmark :{mark}\ndata {}", part.bytes.len())?;
                        stdin.write_all(part.bytes)?;
                        writeln!(stdin)?;
                        slot.insert(format!(":{mark}"));
                    }
                }
                writeln!(stdin, "commit {branch}\nmark :{}", i + 1)?;
                writeln!(stdin, "author {} {time} +0000", commit.author)?;
                writeln!(stdin, "committer {} {time} +0000", commit.committer)?;
                writeln!(stdin, "data {}", commit.body.len())?;
                stdin.write_all(commit.body.as_bytes())?;
                writeln!(stdin)?;
                if i == 0
                    && let Some(id) = parent
                {
                    writeln!(stdin, "from {id}")?;
                }
                // Each image is complete. Never inherit a removed member.
                writeln!(stdin, "deleteall")?;
                for part in commit.parts {
                    writeln!(stdin, "M 100644 {} {}", known[&part.hash], part.name)?;
                }
                writeln!(stdin)?;
            }
            #[cfg(test)]
            if interrupt {
                return stdin.flush();
            }
            writeln!(stdin, "reset {branch}\n\nget-mark :{}\ndone", commits.len())?;
            stdin.flush()
        },
        runner::output,
    )?;
    Ok(oid(utf8(&result)?.trim_end())?.into())
}

struct Blob {
    name: String,
    id: String,
    size: usize,
}

fn list(repo: &Path, commit: &str) -> Result<Vec<Blob>, String> {
    let raw = git(repo, &["ls-tree", "-lz", oid(commit)?, "--"], b"")?;
    let mut entries = BTreeMap::new();
    let mut total = 0usize;
    for line in utf8(&raw)?.split_terminator('\0') {
        let (meta, name) = line.split_once('\t').ok_or(INVALID)?;
        let mut fields = meta.split_ascii_whitespace();
        if fields.next() != Some("100644") || fields.next() != Some("blob") {
            return Err(INVALID.into());
        }
        let id = oid(fields.next().ok_or(INVALID)?)?.to_owned();
        let size = fields
            .next()
            .ok_or(INVALID)?
            .parse::<usize>()
            .map_err(|_| INVALID)?;
        total = total.checked_add(size).ok_or(INVALID)?;
        let blob = Blob {
            name: name.into(),
            id,
            size,
        };
        if total > MAX_PACKAGE
            || fields.next().is_some()
            || entries.insert(name, blob).is_some()
            || entries.len() > MAX_FILES + 2
        {
            return Err(INVALID.into());
        }
    }
    let first = entries.remove("prefix").ok_or(INVALID)?;
    let last = entries.remove("trailer").ok_or(INVALID)?;
    if first.size > MAX_HEADER + 12 || last.size != 32 || !entries.contains_key(PROJECT) {
        return Err(INVALID.into());
    }
    let mut blobs = vec![first];
    // The source has a readable Git filename and occupies the single gap
    // in the numbered members. Its actual position is checked against v1.
    for i in 0..entries.len() {
        let blob = entries
            .remove(format!("part-{i:05}").as_str())
            .or_else(|| entries.remove(PROJECT))
            .ok_or(INVALID)?;
        blobs.push(blob);
    }
    blobs.push(last);
    Ok(blobs)
}

fn terminator(reader: &mut impl Read) -> Result<(), String> {
    let mut lf = [0];
    reader.read_exact(&mut lf).map_err(|_| INVALID)?;
    if lf == [b'\n'] {
        Ok(())
    } else {
        Err(INVALID.into())
    }
}

fn read_blobs(
    mut reader: impl BufRead,
    blobs: &[Blob],
    mut consume: impl FnMut(&mut dyn Read) -> io::Result<u64>,
) -> Result<(), String> {
    for blob in blobs {
        if object_size(&mut reader, &blob.id, "blob")? != blob.size as u64
            || consume(&mut reader.by_ref().take(blob.size as u64)).map_err(|_| INVALID)?
                != blob.size as u64
        {
            return Err(INVALID.into());
        }
        terminator(&mut reader)?;
    }
    if !reader.fill_buf().map_err(|_| INVALID)?.is_empty() {
        return Err(INVALID.into());
    }
    Ok(())
}

fn visit(
    repo: &Path,
    blobs: &[Blob],
    consume: impl FnMut(&mut dyn Read) -> io::Result<u64>,
) -> Result<(), String> {
    runner::run(
        repo,
        &["cat-file", "--batch"],
        |stdin| {
            for blob in blobs {
                writeln!(stdin, "{}", blob.id)?;
            }
            Ok(())
        },
        |stdout| read_blobs(BufReader::new(stdout), blobs, consume),
    )
}

fn object_size(reader: &mut impl BufRead, id: &str, kind: &str) -> Result<u64, String> {
    let mut header = String::new();
    reader
        .take(96)
        .read_line(&mut header)
        .map_err(|_| INVALID)?;
    let size = header
        .strip_prefix(&format!("{id} {kind} "))
        .and_then(|size| size.strip_suffix('\n'))
        .ok_or(INVALID)?;
    let value = size.parse::<u64>().map_err(|_| INVALID)?;
    if value.to_string() != size {
        return Err(INVALID.into());
    }
    Ok(value)
}

/// The previous package specifies the entire flat tree, including the names,
/// modes and lengths. Ask one Git process for the commit, tree and all blobs.
/// No names or object sizes from the repository control allocation.
pub(super) fn verify_tip(repo: &Path, id: &str, parts: &[Part<'_>]) -> Result<Cache, String> {
    let (send, requests) = std::sync::mpsc::channel::<String>();
    runner::run(
        repo,
        &["cat-file", "--batch"],
        move |stdin| {
            writeln!(stdin, "{id}")?;
            for request in requests {
                writeln!(stdin, "{request}")?;
            }
            Ok(())
        },
        move |stdout| {
            let mut reader = BufReader::new(stdout);
            let size = object_size(&mut reader, id, "commit")?;
            let mut first = [0; 46]; // tree <40 hex digits> LF
            let rest = size.checked_sub(first.len() as u64).ok_or(INVALID)?;
            reader.read_exact(&mut first).map_err(|_| INVALID)?;
            let tree = utf8(&first)?
                .strip_prefix("tree ")
                .and_then(|s| s.strip_suffix('\n'))
                .ok_or(INVALID)?;
            if io::copy(&mut reader.by_ref().take(rest), &mut io::sink()).map_err(|_| INVALID)?
                != rest
            {
                return Err(INVALID.into());
            }
            terminator(&mut reader)?;
            send.send(oid(tree)?.to_owned()).map_err(|_| INVALID)?;
            let size = object_size(&mut reader, tree, "tree")?;
            let mut ordered: Vec<_> = parts.iter().collect();
            ordered.sort_unstable_by(|a, b| a.name.cmp(&b.name));
            // Each entry is "100644 <name> NUL" followed by a raw object ID.
            let expected: usize = ordered.iter().map(|p| 7 + p.name.len() + 1 + 20).sum();
            if size != expected as u64 {
                return Err(super::CONFLICT.into());
            }
            let mut blobs = Vec::with_capacity(parts.len());
            for part in &ordered {
                let name = format!("100644 {}\0", part.name);
                let mut row = vec![0; name.len() + 20];
                reader.read_exact(&mut row).map_err(|_| INVALID)?;
                let raw = row.strip_prefix(name.as_bytes()).ok_or(super::CONFLICT)?;
                let mut hash = String::with_capacity(40);
                for byte in raw {
                    write!(hash, "{byte:02x}").unwrap();
                }
                send.send(oid(&hash)?.to_owned()).map_err(|_| INVALID)?;
                blobs.push(Blob {
                    name: part.name.clone(),
                    id: hash,
                    size: part.bytes.len(),
                });
            }
            drop(send);
            terminator(&mut reader)?;
            let mut hashes = Vec::<[u8; 32]>::with_capacity(parts.len());
            read_blobs(reader, &blobs, |body| {
                let mut hash = Sha256::new();
                let size = io::copy(body, &mut hash)?;
                hashes.push(hash.finalize().into());
                Ok(size)
            })?;
            if !hashes.iter().eq(ordered.iter().map(|p| &p.hash)) {
                return Err(super::CONFLICT.into());
            }
            Ok(hashes
                .into_iter()
                .zip(blobs.into_iter().map(|b| b.id))
                .collect())
        },
    )
}

fn same_layout(blobs: &[Blob], parts: &[Part<'_>]) -> bool {
    blobs.len() == parts.len()
        && blobs
            .iter()
            .zip(parts)
            .all(|(b, p)| b.name == p.name && b.size == p.bytes.len())
}

pub(super) fn matches(
    repo: &Path,
    commit: &str,
    parts: &[Part<'_>],
    known: &mut Cache,
) -> Result<bool, String> {
    let blobs = list(repo, commit)?;
    if !same_layout(&blobs, parts) {
        return Ok(false);
    }
    let mut hashes = Vec::<[u8; 32]>::new();
    visit(repo, &blobs, |body| {
        let mut hash = Sha256::new();
        let size = io::copy(body, &mut hash)?;
        hashes.push(hash.finalize().into());
        Ok(size)
    })?;
    if !hashes.iter().eq(parts.iter().map(|p| &p.hash)) {
        return Ok(false);
    }
    known.extend(hashes.into_iter().zip(blobs.into_iter().map(|b| b.id)));
    Ok(true)
}

pub(super) fn load(repo: &Path, commit: &str) -> Result<Vec<u8>, String> {
    let blobs = list(repo, commit)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(blobs.iter().map(|b| b.size).sum())
        .map_err(|_| INVALID)?;
    visit(repo, &blobs, |body| {
        body.read_to_end(&mut bytes).map(|n| n as u64)
    })?;
    if !same_layout(&blobs, &parts(&bytes)?) {
        return Err(INVALID.into());
    }
    Ok(bytes)
}

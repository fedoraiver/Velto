//! Keep the original envelope, and a distinct Git blob for each uncompressed
//! v1 package member. Package paths never become Git commands or disk paths.
use super::{git, oid, runner, utf8};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, BufReader, Read, Write},
    path::Path,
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

pub(super) fn store(repo: &Path, parts: &[Part<'_>], known: &mut Cache) -> Result<String, String> {
    let missing: BTreeMap<_, _> = parts
        .iter()
        .filter(|p| !known.contains_key(&p.hash))
        .map(|p| (p.hash, p.bytes))
        .collect();
    if !missing.is_empty() {
        // Import only length-delimited blob data. No branch commands, filters,
        // worktree, or per-file process launches, even for a large media pool.
        let result = runner::run(
            repo,
            &["fast-import", "--quiet", "--done"],
            |stdin| {
                for (i, body) in missing.values().enumerate() {
                    let mark = i + 1;
                    writeln!(stdin, "blob\nmark :{mark}\ndata {}", body.len())?;
                    stdin.write_all(body)?;
                    writeln!(stdin, "\nget-mark :{mark}")?;
                }
                stdin.write_all(b"done\n")
            },
            runner::output,
        )?;
        let marks = utf8(&result)?;
        if marks.lines().count() != missing.len() {
            return Err(INVALID.into());
        }
        for (key, id) in missing.keys().zip(marks.lines()) {
            known.insert(*key, oid(id)?.to_owned());
        }
    }
    let mut entries = String::new();
    for part in parts {
        entries.push_str(&format!(
            "100644 blob {}\t{}\0",
            known[&part.hash], part.name
        ));
    }
    let tree = git(repo, &["mktree", "-z"], entries.as_bytes())?;
    Ok(oid(utf8(&tree)?.trim_end())?.into())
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

fn visit(
    repo: &Path,
    blobs: &[Blob],
    mut consume: impl FnMut(&mut dyn Read) -> io::Result<u64>,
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
        |stdout| {
            let mut reader = BufReader::new(stdout);
            for blob in blobs {
                let mut header = String::new();
                reader
                    .by_ref()
                    .take(96)
                    .read_line(&mut header)
                    .map_err(|_| INVALID)?;
                if header != format!("{} blob {}\n", blob.id, blob.size)
                    || consume(&mut reader.by_ref().take(blob.size as u64)).map_err(|_| INVALID)?
                        != blob.size as u64
                {
                    return Err(INVALID.into());
                }
                let mut lf = [0];
                reader.read_exact(&mut lf).map_err(|_| INVALID)?;
                if lf != [b'\n'] {
                    return Err(INVALID.into());
                }
            }
            if !reader.fill_buf().map_err(|_| INVALID)?.is_empty() {
                return Err(INVALID.into());
            }
            Ok(())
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

//! Explicit, bounded discovery inside one existing grant. Keep only file identities.
use super::{Directories, MAX_BYTES, denied, local, plain};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::Instant,
};

const MAX_ENTRIES: usize = 4096;
const MAX_DEPTH: usize = 8;
const MAX_FILES: usize = 256;
const MAX_TOTAL: u64 = 512 * 1024 * 1024;
const MAX_PATH_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candidate {
    pub path: String,
    pub bytes: u64,
    pub fingerprint: String,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Wanted {
    pub name: String,
    pub fingerprint: Option<String>,
    pub bytes: Option<u64>,
    pub original_only: Option<String>,
}

impl Wanted {
    fn worth_reading(&self, name: &str, bytes: u64) -> bool {
        if self.fingerprint.is_some() {
            self.bytes.is_none_or(|n| n == bytes)
        } else {
            self.name.eq_ignore_ascii_case(name)
        }
    }

    pub(crate) fn accepts(&self, file: &Candidate) -> bool {
        let name = file.path.rsplit(['/', '\\']).next().unwrap_or_default();
        self.worth_reading(name, file.bytes)
            && self.original_only.as_ref().is_none_or(|p| p == &file.path)
            && self
                .fingerprint
                .as_ref()
                .is_none_or(|pin| pin == &file.fingerprint)
    }
}

#[derive(Default)]
pub(crate) struct Progress {
    pub cancel: AtomicBool,
    pub visited: AtomicUsize,
    pub verified: AtomicUsize,
}

#[derive(Default)]
pub(crate) struct Report {
    pub files: Vec<Candidate>,
    pub conflicts: BTreeSet<String>,
    pub skipped: usize,
    pub limited: bool,
}

fn eligible(path: &Path) -> bool {
    !crate::package_workspace::internal(path)
        && !path.components().any(|part| match part {
            Component::ParentDir => true,
            Component::Normal(s) => {
                s.eq_ignore_ascii_case(".velto-resources")
                    || s.to_str().is_none_or(|s| {
                        s.ends_with([' ', '.'])
                            || s.contains([':', '\\'])
                            || s.chars().any(|c| {
                                c.is_control()
                                    || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                            })
                    })
            }
            _ => false,
        })
}

fn checkpoint(progress: &Progress, expires: Instant) -> io::Result<()> {
    if progress.cancel.load(Ordering::Relaxed) || Instant::now() >= expires {
        return Err(io::Error::other("Media search cancelled or expired."));
    }
    Ok(())
}

fn search_hash(
    file: &mut fs::File,
    size: u64,
    progress: &Progress,
    expires: Instant,
) -> io::Result<String> {
    let mut digest = Sha256::new();
    let mut buffer = [0; super::PAGE_BYTES];
    let mut remaining = size;
    while remaining != 0 {
        checkpoint(progress, expires)?;
        let n = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..n])?;
        digest.update(&buffer[..n]);
        remaining -= n as u64;
    }
    checkpoint(progress, expires)?;
    if file.read(&mut buffer[..1])? != 0 {
        return Err(super::changed());
    }
    Ok(format!("{:x}", digest.finalize()))
}

impl Directories {
    pub(crate) fn relink_directory(&self, path: &Path) -> io::Result<()> {
        let root = self
            .roots
            .iter()
            .find(|root| path.starts_with(root))
            .ok_or_else(denied)?;
        if !eligible(path)
            || Self::check_components(root, path)? != path
            || !plain(path)?.is_dir()
            || local(&path.canonicalize()?)? != path
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(crate) fn relink_scope(&self, directory: &Path) -> io::Result<(Self, PathBuf)> {
        if !directory.is_absolute() || !eligible(directory) {
            return Err(denied());
        }
        let directory = local(directory)?;
        self.relink_directory(&directory)?;
        // Preserve the original roots for every component check on the worker.
        let grants = Self {
            roots: self.roots.clone(),
            ..Default::default()
        };
        Ok((grants, directory))
    }

    pub(crate) fn search_missing(
        &self,
        root: PathBuf,
        wanted: &[Wanted],
        progress: &Progress,
        expires: Instant,
        alias: fn(&std::ffi::OsStr) -> bool,
    ) -> io::Result<Report> {
        let mut report = Report::default();
        let mut queue = vec![(root.clone(), 0)];
        let mut remaining = MAX_TOTAL;
        let mut attempts = 0;
        let mut paths = MAX_PATH_BYTES;
        while let Some((dir, depth)) = queue.pop() {
            checkpoint(progress, expires)?;
            self.relink_directory(&dir)?;
            let entries = fs::read_dir(&dir)?;
            self.relink_directory(&dir)?;
            for entry in entries {
                checkpoint(progress, expires)?;
                if progress.visited.load(Ordering::Relaxed) >= MAX_ENTRIES {
                    report.limited = true;
                    return Ok(report);
                }
                progress.visited.fetch_add(1, Ordering::Relaxed);
                let path = entry?.path();
                if !eligible(&path) || path.file_name().is_none_or(alias) {
                    report.skipped += 1;
                    continue;
                }
                self.relink_directory(&dir)?;
                let Ok(meta) = plain(&path) else {
                    report.skipped += 1;
                    continue;
                };
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    report.skipped += 1;
                    continue;
                };
                if meta.is_dir() {
                    if !wanted.iter().any(|w| {
                        w.original_only
                            .as_ref()
                            .is_none_or(|p| Path::new(p).starts_with(&path))
                    }) {
                        continue;
                    }
                    if depth == MAX_DEPTH || path.as_os_str().len() > paths {
                        report.limited = true;
                        continue;
                    }
                    paths -= path.as_os_str().len();
                    queue.push((path, depth + 1));
                    continue;
                }
                if !meta.is_file()
                    || !path.extension().is_some_and(|ext| {
                        ["wav", "aif", "aiff"]
                            .iter()
                            .any(|s| ext.eq_ignore_ascii_case(s))
                    })
                {
                    continue;
                }
                for w in wanted {
                    if w.name.eq_ignore_ascii_case(name) && w.bytes.is_some_and(|n| n != meta.len())
                    {
                        report.conflicts.insert(w.name.clone());
                    }
                }
                if !wanted.iter().any(|w| {
                    w.worth_reading(name, meta.len())
                        && w.original_only
                            .as_ref()
                            .is_none_or(|p| Path::new(p) == path)
                }) {
                    continue;
                }
                if meta.len() > MAX_BYTES || meta.len() > remaining {
                    report.limited = true;
                    continue;
                }
                if attempts >= MAX_FILES || path.as_os_str().len() > paths {
                    report.limited = true;
                    return Ok(report);
                }
                paths -= path.as_os_str().len();
                remaining -= meta.len();
                attempts += 1;
                let Some(path) = path.to_str() else {
                    report.skipped += 1;
                    continue;
                };
                let hash = |file: &mut fs::File, size| {
                    if size != meta.len() {
                        return Err(super::changed());
                    }
                    search_hash(file, size, progress, expires)
                };
                let result = self.read_verified_with(
                    &root,
                    path,
                    None,
                    super::ReadMode::Whole,
                    |file, size| Ok(((), hash(file, size)?)),
                    hash,
                );
                checkpoint(progress, expires)?;
                let Ok(((), bytes, fingerprint)) = result else {
                    report.skipped += 1;
                    continue;
                };
                if bytes != meta.len() {
                    return Err(super::changed());
                }
                progress.verified.fetch_add(1, Ordering::Relaxed);
                let file = Candidate {
                    path: path.to_owned(),
                    bytes,
                    fingerprint,
                };
                for w in wanted {
                    if w.name.eq_ignore_ascii_case(name) && !w.accepts(&file) {
                        report.conflicts.insert(w.name.clone());
                    }
                }
                if wanted.iter().any(|w| w.accepts(&file)) {
                    report.files.push(file);
                }
            }
            self.relink_directory(&dir)?;
        }
        checkpoint(progress, expires)?;
        Ok(report)
    }
}

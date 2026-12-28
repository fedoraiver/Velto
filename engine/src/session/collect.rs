//! An explicit file operation. Never decode media, start a host, change the
//! open document or use paths supplied by a client as the list to copy.
use super::*;
use crate::{media::access::Directories, resource_pool::Pool};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind},
    path::{Component, Path},
};

const PROJECT: &str = "project.velto";
const MAX_FILES: usize = 4096;
const MAX_TOTAL: u64 = 1024 * 1024 * 1024;

fn stale() -> (&'static str, String) {
    (
        "conflict",
        "Collection inputs changed. Preview the folder again.".into(),
    )
}

fn failure(e: io::Error) -> (&'static str, String) {
    match e.kind() {
        ErrorKind::PermissionDenied => ("denied", e.to_string()),
        ErrorKind::WouldBlock => stale(),
        ErrorKind::InvalidInput => invalid(e.to_string()),
        _ => io_error(e),
    }
}

fn destination(project: &Path, name: &str) -> Outcome<PathBuf> {
    let path = Path::new(name);
    templates::check_destination(path)?;
    if name.is_empty()
        || name.trim() != name
        || name.chars().any(char::is_control)
        || path.file_name().is_none()
        || (!path.is_absolute() && path.has_root())
        || path.components().any(|part| match part {
            #[cfg(windows)]
            Component::Prefix(prefix) => {
                !path.is_absolute() || !matches!(prefix.kind(), std::path::Prefix::Disk(_))
            }
            #[cfg(windows)]
            Component::Normal(word) if backups::windows_alias(word) => true,
            Component::Normal(word) => word.eq_ignore_ascii_case(".velto-resources"),
            _ => false,
        })
    {
        return Err(invalid(
            "Choose a new local folder without links, aliases or traversal.",
        ));
    }
    let target = project.with_file_name(path);
    let parent = target
        .parent()
        .ok_or_else(|| invalid("Missing destination parent."))?;
    // Apply the same local disk and reparse point rules as a media root.
    // This check never adds the output directory to the session's grants.
    Directories::new(vec![parent.to_owned()]).map_err(failure)?;
    let target = parent
        .canonicalize()
        .map_err(io_error)?
        .join(path.file_name().unwrap());
    match target.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(target),
        Err(e) => Err(io_error(e)),
        Ok(_) => Err(invalid(
            "The destination already exists. Choose a new folder.",
        )),
    }
}

// Neither std::fs::rename nor a separate existence check guarantees that a
// competing empty directory survives. Use an exclusive rename on one volume.
#[cfg(all(windows, target_arch = "x86_64"))]
fn publish(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(from), wide(to));
    // Both buffers are NUL-terminated and live through the call.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn publish(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    target_os = "linux",
    target_os = "macos"
)))]
fn publish(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::other(
        "Exclusive folder publication is unavailable on this platform.",
    ))
}

#[derive(Serialize)]
struct File {
    source: String,
    path: String,
    bytes: u64,
    fingerprint: String,
}

#[derive(Default)]
struct Plan {
    files: Vec<File>,
    paths: BTreeMap<String, usize>,
    bytes: u64,
}

impl Plan {
    fn read(session: &Session, pool: &Pool<'_>) -> Outcome<Self> {
        let mut result = Self::default();
        let mut distinct = BTreeMap::new();
        // Check original spellings before anchoring can normalize traversal.
        let live = session.project()?.media.iter().map(|m| m.path.as_str());
        for source in live.chain(pool.media_paths()) {
            if result.paths.contains_key(source) {
                continue;
            }
            let canonical = session
                .media_dirs
                .checked_path(&session.path, source)
                .map_err(|e| {
                    let (code, reason) = failure(e);
                    (code, format!("Cannot collect '{source}'. {reason}"))
                })?;
            if let Some(&index) = distinct.get(&canonical) {
                result.paths.insert(source.into(), index);
                continue;
            }
            let index = result.files.len();
            if index >= MAX_FILES {
                return Err(invalid("Collect at most 4096 distinct media files."));
            }
            let (bytes, fingerprint) = session
                .media_dirs
                .read(&session.path, source, None)
                .map_err(failure)?;
            let bytes = bytes.len() as u64;
            result.bytes += bytes;
            if result.bytes > MAX_TOTAL {
                return Err(invalid("Collected media exceeds 1 GiB."));
            }
            // The unique prefix also protects moves to case-insensitive disks.
            let stem: String = canonical
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .chars()
                .take(48)
                .map(|c| {
                    if c.is_alphanumeric() || "-_ ".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let ext = canonical
                .extension()
                .unwrap()
                .to_string_lossy()
                .to_ascii_lowercase();
            let path = format!("Media/{:04}-{stem}.{ext}", index + 1);
            result.files.push(File {
                source: source.into(),
                path,
                bytes,
                fingerprint,
            });
            result.paths.insert(source.into(), index);
            distinct.insert(canonical, index);
        }
        Ok(result)
    }

    fn mapped(&self, name: &str) -> io::Result<String> {
        let index = self
            .paths
            .get(name)
            .ok_or_else(|| io::Error::other("Unknown collected media path."))?;
        Ok(self.files[*index].path.clone())
    }
}

impl Session {
    fn collection_source(&self) -> Outcome<bool> {
        let meta = self.path.symlink_metadata().map_err(|_| conflict())?;
        if !meta.is_file() || templates::linked(&meta) {
            return Err(conflict());
        }
        self.verify_source()?;
        Ok(meta.len() == self.doc.source.len() as u64 + 3)
    }

    pub(super) fn collect_project(
        &self,
        revision: u64,
        path: &str,
        preview_id: Option<&str>,
    ) -> Outcome<Value> {
        self.check(revision)?;
        let bom = self.collection_source()?;
        let folder = destination(&self.path, path)?;
        let pool = self.resource_pool()?;
        let plan = Plan::read(self, &pool)?;
        let project = self.project()?;
        let text = edit::map_media(project, &self.doc.source, |name| {
            plan.mapped(name).map(Some).map_err(|e| e.to_string())
        })
        .map_err(invalid)?;
        let text = identity::independent(&text);
        let target = format::parse(&text).map_err(invalid)?;
        let mut digest = Sha256::new();
        serde_json::to_writer(
            &mut digest,
            &(
                revision,
                &project.id,
                &self.path,
                &folder,
                bom,
                &self.doc.source,
                pool.manifest_stamp(),
                &plan.files,
            ),
        )
        .map_err(|e| invalid(e.to_string()))?;
        let token = format!("{:x}", digest.finalize());
        let mut result = json!({
            "revision":revision, "path":path, "project":folder.join(PROJECT),
            "preview_id":token, "created":false, "files":plan.files, "media_bytes":plan.bytes,
        });
        let verify = || {
            pool.verify_dependencies().map_err(failure)?;
            if self.collection_source()? != bom || destination(&self.path, path)? != folder {
                return Err(stale());
            }
            Ok(())
        };
        let Some(preview_id) = preview_id else {
            verify()?;
            return Ok(result);
        };
        if token != preview_id {
            return Err(stale());
        }
        // The directory may have been redirected during a long fingerprint pass.
        if destination(&self.path, path)? != folder {
            return Err(stale());
        }
        let stage = tempfile::tempdir_in(folder.parent().unwrap()).map_err(io_error)?;
        let copy = stage.path().join(PROJECT);
        let media = stage.path().join("Media");
        fs::create_dir(&media).map_err(io_error)?;
        Directories::new(vec![stage.path().to_owned(), media.clone()]).map_err(failure)?;
        pool.collect_resources(&self.path, &copy, &target, |name| plan.mapped(name))
            .map_err(failure)?;
        for item in &plan.files {
            let (bytes, _) = self
                .media_dirs
                .read(&self.path, &item.source, Some(&item.fingerprint))
                .map_err(|_| stale())?;
            let mut out = fs::File::create_new(stage.path().join(&item.path)).map_err(io_error)?;
            out.write_all(&bytes).map_err(io_error)?;
            out.sync_all().map_err(io_error)?;
        }
        let mut out = fs::File::create_new(&copy).map_err(io_error)?;
        if bom {
            out.write_all(b"\xef\xbb\xbf").map_err(io_error)?;
        }
        out.write_all(text.as_bytes()).map_err(io_error)?;
        out.sync_all().map_err(io_error)?;
        drop(out);
        if reload::read_text(&copy, String::new()).as_deref() != Ok(&text) {
            return Err(invalid("Could not verify the collected project."));
        }
        Directories::new(vec![stage.path().to_owned(), media]).map_err(failure)?;
        verify()?;
        publish(stage.path(), &folder).map_err(io_error)?;
        let _ = stage.keep();
        result["created"] = json!(true);
        result["project_id"] = json!(target.id);
        Ok(result)
    }
}

#[cfg(test)]
#[test]
fn collect_project_cannot_replace_a_competing_empty_directory() {
    let parent = tempfile::tempdir().unwrap();
    let stage = tempfile::tempdir_in(parent.path()).unwrap();
    let target = parent.path().join("reserved");
    fs::create_dir(&target).unwrap();
    fs::write(stage.path().join(PROJECT), b"unpublished").unwrap();
    assert!(publish(stage.path(), &target).is_err());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    assert!(stage.path().join(PROJECT).is_file());
}

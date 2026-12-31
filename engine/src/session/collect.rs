//! An explicit file operation. Never decode media, start a host, change the
//! open document or use paths supplied by a client as the list to copy.
use super::*;
use crate::{
    media::access::Directories,
    package::{self, links::File},
    resource_pool::Pool,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind},
    path::{Component, Path},
};

#[path = "collect/links.rs"]
pub(super) mod links;
#[path = "package_access.rs"]
pub(super) mod package_access;
#[cfg(test)]
#[path = "collect/tests.rs"]
mod tests;

pub(super) const PROJECT: &str = "project.velto";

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

pub(super) fn destination(project: &Path, name: &str) -> Outcome<PathBuf> {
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
    if crate::package_workspace::internal(&target) {
        return Err(invalid(
            "Choose a destination outside the package workspace.",
        ));
    }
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
pub(super) fn publish(from: &Path, to: &Path) -> io::Result<()> {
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
pub(super) fn publish(from: &Path, to: &Path) -> io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    Ok(renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)?)
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    target_os = "linux",
    target_os = "macos"
)))]
pub(super) fn publish(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::other(
        "Exclusive folder publication is unavailable on this platform.",
    ))
}

#[derive(Default)]
struct Plan {
    files: Vec<File>,
    paths: BTreeMap<String, usize>,
    bytes: u64,
    links: Option<links::Manifest>,
}

impl Plan {
    fn read(session: &Session, pool: &Pool<'_>, symlink: bool) -> Outcome<Self> {
        let mut result = Self {
            links: links::Manifest::load(session, pool).map_err(failure)?,
            ..Self::default()
        };
        let mut distinct = BTreeMap::new();
        // Check original spellings before anchoring can normalize traversal.
        let live = session.project()?.media.iter().map(|m| m.path.as_str());
        let (embedded, others): (Vec<_>, Vec<_>) = live
            .chain(pool.media_paths())
            .partition(|path| package::freeze_path(path));
        let mut numbered = 0;
        // Reserve each generated name before deduplicating aliases. Keep the
        // same relative name in project text and all retained versions.
        for source in embedded.into_iter().chain(others) {
            if result.paths.contains_key(source) {
                continue;
            }
            let link = result.links.as_ref().and_then(|links| links.get(source));
            if let Some(link) = link {
                links::check_for_collection(&session.path, link, symlink).map_err(failure)?;
            }
            let original = link.map_or(source, |file| file.source.as_str());
            let frozen = package::freeze_path(source);
            // A managed checkout can move without changing any media grants.
            // Only its indexed members may be read as embedded files.
            let member = session.workspace.as_ref().filter(|_| link.is_none());
            let mut approved = None;
            let canonical = if let Some(workspace) = member {
                if !workspace.contains_media(source) {
                    return Err(stale());
                }
                session.path.with_file_name(source)
            } else {
                match session.media_dirs.checked_path(&session.path, original) {
                    Ok(path) => path,
                    Err(e) => {
                        let denied = e.kind() == io::ErrorKind::PermissionDenied;
                        let (code, reason) = failure(e);
                        if !symlink
                            && denied
                            && let Some((path, bytes, hash)) =
                                session.read_package_source(original)?
                        {
                            if let Some(link) = link {
                                if links::absolute_name(&path).map_err(failure)? != original {
                                    return Err(stale());
                                }
                                links::check_content(link, bytes.len() as u64, &hash)
                                    .map_err(failure)?;
                            }
                            approved = Some((bytes, hash));
                            path
                        } else {
                            return Err((code, format!("Cannot collect '{source}'. {reason}")));
                        }
                    }
                }
            };
            if symlink
                && !frozen
                && (member.is_some() || crate::package_workspace::internal(&canonical))
            {
                return Err(invalid(
                    "A link cannot depend on temporary package media. Collect a direct copy in a permanent folder first.",
                ));
            }
            if let Some(&index) = distinct.get(&canonical) {
                if let Some(link) = link {
                    let seen: &File = &result.files[index];
                    links::check_content(link, seen.bytes, &seen.fingerprint).map_err(failure)?;
                }
                result.paths.insert(source.into(), index);
                continue;
            }
            let index = result.files.len();
            if index >= package::MAX_MEDIA {
                return Err(invalid("Collect at most 4096 distinct media files."));
            }
            let (bytes, fingerprint) = match approved {
                Some(data) => data,
                None => session
                    .read_original(original, link, None)
                    .map_err(failure)?,
            };
            let bytes = bytes.len() as u64;
            result.bytes += bytes;
            if result.bytes > package::MAX_MEDIA_BYTES {
                return Err(invalid("Collected media exceeds 1 GiB."));
            }
            let path = if frozen || member.is_some() {
                source.to_owned()
            } else {
                numbered += 1;
                numbered_path(&canonical, numbered)
            };
            result.files.push(File {
                source: if !frozen && (symlink || link.is_some()) {
                    links::absolute_name(&canonical).map_err(failure)?
                } else {
                    source.into()
                },
                path,
                bytes,
                fingerprint,
            });
            result.paths.insert(source.into(), index);
            if session.workspace.is_some() && source.starts_with("Media/") {
                // Without a portable pool, live definitions are also exposed
                // under their anchored spellings. Map them to the same member.
                let anchored = crate::media::anchored(&session.path, source).map_err(invalid)?;
                result.paths.insert(anchored, index);
            }
            distinct.insert(canonical, index);
        }
        if let Some(workspace) = &session.workspace
            && workspace
                .freeze_paths()
                .any(|path| !result.paths.contains_key(path))
        {
            return Err(invalid("Missing retained package freeze reference."));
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

// The unique prefix also protects moves to case-insensitive disks.
fn numbered_path(canonical: &Path, numbered: usize) -> String {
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
    format!("Media/{numbered:04}-{stem}.{ext}")
}

impl Session {
    pub(super) fn collection_source(&self) -> Outcome<bool> {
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
        self.collect_project_mode(revision, path, preview_id, "copy")
    }

    pub(super) fn collect_project_mode(
        &self,
        revision: u64,
        path: &str,
        preview_id: Option<&str>,
        media_mode: &str,
    ) -> Outcome<Value> {
        self.collect(revision, path, preview_id, media_mode, false)
    }

    pub(super) fn collect_for_pack(
        &self,
        revision: u64,
        path: &str,
        preview_id: Option<&str>,
        media_mode: &str,
    ) -> Outcome<Value> {
        self.collect(revision, path, preview_id, media_mode, true)
    }

    fn collect(
        &self,
        revision: u64,
        path: &str,
        preview_id: Option<&str>,
        media_mode: &str,
        pack: bool,
    ) -> Outcome<Value> {
        self.check(revision)?;
        let symlink = match media_mode {
            "copy" => false,
            "symlink" => true,
            _ => return Err(invalid("Use copy or symlink for media_mode.")),
        };
        let bom = self.collection_source()?;
        let folder = destination(self.output_base(), path)?;
        let pool = self.resource_pool()?;
        let plan = Plan::read(self, &pool, symlink)?;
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
                // The pack caller binds the final package path. Its private
                // staging directory and the fresh project ID change per call.
                if pack {
                    "pack_project"
                } else {
                    "collect_project"
                },
                (!pack).then_some(&folder),
                media_mode,
                bom,
                &self.doc.source,
                pool.manifest_stamp(),
                &plan.links,
                &plan.files,
            ),
        )
        .map_err(|e| invalid(e.to_string()))?;
        let token = format!("{:x}", digest.finalize());
        let mut result = json!({
            "revision":revision, "path":path, "project":folder.join(PROJECT),
            "preview_id":token, "created":false, "files":plan.files, "media_bytes":plan.bytes,
            "media_mode":media_mode,
        });
        let verify = || {
            pool.verify_dependencies().map_err(failure)?;
            if self.collection_source()? != bom || destination(self.output_base(), path)? != folder
            {
                return Err(stale());
            }
            if links::Manifest::load(self, &pool).map_err(failure)? != plan.links {
                return Err(stale());
            }
            if let Some(links) = &plan.links {
                for item in &links.files {
                    links::check_for_collection(&self.path, item, symlink).map_err(failure)?;
                }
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
        if destination(self.output_base(), path)? != folder {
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
            let bytes = match self.read_original(&item.source, None, Some(&item.fingerprint)) {
                Ok((bytes, _)) => bytes,
                Err(e) if !symlink && e.kind() == io::ErrorKind::PermissionDenied => {
                    let (_, bytes, hash) =
                        self.read_package_source(&item.source)?.ok_or_else(stale)?;
                    if hash != item.fingerprint || bytes.len() as u64 != item.bytes {
                        return Err(stale());
                    }
                    bytes
                }
                Err(_) => return Err(stale()),
            };
            if symlink && !package::freeze_path(&item.path) {
                links::create_link(&copy, item).map_err(failure)?;
            } else {
                let mut out =
                    fs::File::create_new(stage.path().join(&item.path)).map_err(io_error)?;
                out.write_all(&bytes).map_err(io_error)?;
                out.sync_all().map_err(io_error)?;
            }
        }
        if symlink {
            links::Manifest::write_new(&copy, &plan.files).map_err(failure)?;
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

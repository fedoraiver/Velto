//! A descriptor identifies an original but grants no access to it. Check the
//! link as directory data only. All byte reads open the original independently
//! through the normal startup grants, including when converting to a copy.
use super::*;
use crate::media::access::{Prepared, ReadMode};
pub(super) use crate::package::links::Manifest;
use crate::package::{LINKS as INDEX, MAX_LINKS as MAX_INDEX, links::malformed};

fn denied(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::PermissionDenied, message.into())
}

pub(in crate::session) fn absolute_name(path: &Path) -> io::Result<String> {
    let name = path.to_str().ok_or_else(malformed)?;
    #[cfg(windows)]
    let name = name.strip_prefix(r"\\?\").unwrap_or(name);
    if !Path::new(name).is_absolute() || crate::media::validate_path(name).is_err() {
        return Err(malformed());
    }
    Ok(name.to_owned())
}

fn valid_source(source: &str) -> bool {
    let path = Path::new(source);
    path.is_absolute()
        && !crate::package_workspace::internal(path)
        && !path.components().any(|part| match part {
            Component::ParentDir => true,
            #[cfg(windows)]
            Component::Normal(name) => backups::windows_alias(name),
            _ => false,
        })
}

impl Manifest {
    fn check_sources(&self) -> io::Result<()> {
        if self.files.iter().any(|file| !valid_source(&file.source)) {
            return Err(malformed());
        }
        Ok(())
    }

    pub(in crate::session) fn load(session: &Session, pool: &Pool<'_>) -> io::Result<Option<Self>> {
        let project = &session.path;
        if project.file_name().is_none_or(|name| name != PROJECT) {
            return Ok(None);
        }
        let path = project.with_file_name(INDEX);
        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if session
                    .workspace
                    .as_ref()
                    .is_some_and(|w| w.mode() == "symlink")
                {
                    return Err(malformed());
                }
                return Ok(None);
            }
            result => result?,
        };
        if session
            .workspace
            .as_ref()
            .is_some_and(|w| w.mode() == "copy")
        {
            return Err(malformed());
        }
        Directories::new(vec![project.parent().ok_or_else(malformed)?.to_owned()])?;
        if templates::linked(&meta) || !meta.is_file() || meta.len() > MAX_INDEX {
            return Err(malformed());
        }
        let live = session
            .doc
            .project
            .iter()
            .flat_map(|p| &p.media)
            .map(|m| m.path.as_str());
        let (index, bytes) = Self::read(
            project.parent().ok_or_else(malformed)?,
            live.chain(pool.media_paths()),
        )?;
        if bytes.len() as u64 != meta.len() {
            return Err(malformed());
        }
        index.check_sources()?;
        Ok(Some(index))
    }

    pub(in crate::session) fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        self.check_sources()?;
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() as u64 > MAX_INDEX {
            return Err(malformed());
        }
        Ok(bytes)
    }

    pub(super) fn write_new(project: &Path, files: &[File]) -> io::Result<()> {
        let index = Self {
            version: 1,
            files: files
                .iter()
                .filter(|file| !package::freeze_path(&file.path))
                .cloned()
                .collect(),
        };
        let mut out = fs::File::create_new(project.with_file_name(INDEX))?;
        out.write_all(&index.encode()?)?;
        out.sync_all()
    }

    pub(in crate::session) fn get(&self, path: &str) -> Option<&File> {
        self.files.iter().find(|file| file.path == path)
    }
}

fn media_directory(project: &Path) -> io::Result<PathBuf> {
    let media = project.with_file_name("Media");
    Directories::new(vec![
        project.parent().ok_or_else(malformed)?.to_owned(),
        media.clone(),
    ])?;
    Ok(media)
}

pub(in crate::session) fn destination_link(project: &Path, file: &File) -> io::Result<PathBuf> {
    let name = file.path.strip_prefix("Media/").ok_or_else(malformed)?;
    Ok(media_directory(project)?.join(name))
}

pub(in crate::session) fn matches_link(path: &Path, file: &File) -> io::Result<bool> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        result => result?,
    };
    #[cfg(windows)]
    let symlink = {
        use std::os::windows::fs::FileTypeExt;
        meta.file_type().is_symlink_file()
    };
    #[cfg(not(windows))]
    let symlink = meta.is_symlink();
    if !symlink || absolute_name(&fs::read_link(path)?)? != file.source {
        return Err(denied(format!(
            "Unexpected media link or file at '{}'.",
            file.path
        )));
    }
    Ok(true)
}

// A user without symlink privileges can still explicitly convert an unpacked
// descriptor to a fresh copy. Never ignore an existing conflicting entry.
pub(super) fn check_for_collection(
    project: &Path,
    file: &File,
    require_link: bool,
) -> io::Result<()> {
    if !matches_link(&destination_link(project, file)?, file)? && require_link {
        return Err(io::Error::new(
            ErrorKind::NotFound,
            format!("Missing media link '{}'. Relink its original.", file.path),
        ));
    }
    Ok(())
}

pub(in crate::session) fn symlink(source: &str, path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    let result = std::os::windows::fs::symlink_file(source, path);
    #[cfg(unix)]
    let result = std::os::unix::fs::symlink(source, path);
    #[cfg(not(any(unix, windows)))]
    let result: io::Result<()> = Err(io::Error::other(
        "File symlinks are unavailable on this platform.",
    ));
    result.map_err(|e| {
        if e.kind() == ErrorKind::PermissionDenied
            || (cfg!(windows) && e.raw_os_error() == Some(1314))
        {
            denied(format!(
                "Cannot create a media symlink. Allow file symlinks or choose copy. {e}"
            ))
        } else {
            e
        }
    })
}

pub(super) fn create_link(project: &Path, file: &File) -> io::Result<()> {
    symlink(&file.source, &destination_link(project, file)?)?;
    check_for_collection(project, file, true)
}

pub(super) fn check_content(file: &File, bytes: u64, fingerprint: &str) -> io::Result<()> {
    if file.bytes != bytes || file.fingerprint != fingerprint {
        return Err(io::Error::other(format!(
            "The original for '{}' changed. Expected {} bytes and SHA-256 {}.",
            file.path, file.bytes, file.fingerprint
        )));
    }
    Ok(())
}

impl Session {
    pub(super) fn read_original(
        &self,
        name: &str,
        link: Option<&File>,
        pin: Option<&str>,
    ) -> io::Result<(Vec<u8>, String)> {
        self.snapshot_original(name, link, pin, ReadMode::Whole)?
            .into_bytes()
    }

    fn checked_original<T>(
        &self,
        file: &File,
        name: &str,
        read: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        // Project paths accept both separators. A native symlink must use
        // exactly the spelling of the file that passed the grant check.
        let canonical = self
            .media_dirs
            .checked_path(&self.path, name)
            .map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("Cannot access the original for '{}'. {e}", file.path),
                )
            })?;
        if crate::package_workspace::internal(&canonical) || absolute_name(&canonical)? != name {
            return Err(malformed());
        }
        read().map_err(|e| {
            io::Error::new(
                e.kind(),
                format!("Cannot read the original for '{}'. {e}", file.path),
            )
        })
    }

    fn snapshot_original(
        &self,
        name: &str,
        link: Option<&File>,
        pin: Option<&str>,
        mode: ReadMode,
    ) -> io::Result<Prepared> {
        let read = || self.media_dirs.snapshot(&self.path, name, pin, mode);
        if let Some(file) = link {
            let data = self.checked_original(file, name, read)?;
            check_content(file, data.len, &data.fingerprint)?;
            return Ok(data);
        }
        if name.starts_with("Media/")
            && let Some(workspace) = &self.workspace
        {
            return workspace.snapshot_media_member(name, pin, mode);
        }
        read()
    }

    #[cfg(test)]
    pub(in crate::session) fn read_project_media(
        &self,
        name: &str,
        pin: Option<&str>,
    ) -> io::Result<(Vec<u8>, String)> {
        self.snapshot_project_media(name, pin, ReadMode::Whole)?
            .into_bytes()
    }

    pub(in crate::session) fn snapshot_project_media(
        &self,
        name: &str,
        pin: Option<&str>,
        mode: ReadMode,
    ) -> io::Result<Prepared> {
        if package::freeze_path(name) {
            return self.snapshot_original(name, None, pin, mode);
        }
        if name.starts_with("Media/") && self.path.file_name().is_some_and(|n| n == PROJECT) {
            let pool = self
                .resource_pool()
                .map_err(|(_, reason)| io::Error::other(reason))?;
            if let Some(index) = Manifest::load(self, &pool)? {
                let file = index.get(name).ok_or_else(malformed)?;
                check_for_collection(&self.path, file, true)?;
                let data = self.snapshot_original(&file.source, Some(file), pin, mode)?;
                check_for_collection(&self.path, file, true)?;
                if Manifest::load(self, &pool)?.as_ref() != Some(&index) {
                    return Err(malformed());
                }
                return Ok(data);
            }
        }
        self.snapshot_original(name, None, pin, mode)
    }

    // Omit original absolute paths and content hashes from the link picker.
    pub(in crate::session) fn link_targets(&self) -> Outcome<Vec<String>> {
        let pool = self.resource_pool()?;
        let index = Manifest::load(self, &pool)
            .map_err(failure)?
            .ok_or_else(|| invalid("Missing media manifest."))?;
        Ok(index.files.into_iter().map(|file| file.path).collect())
    }

    /// Called only after unpacking a symlink package and installing the user's
    /// startup grants. Validate the complete plan before creating any links.
    pub(crate) fn restore_media_links(&self) -> Outcome<Value> {
        self.collection_source()?;
        let pool = self.resource_pool()?;
        let index = Manifest::load(self, &pool)
            .map_err(failure)?
            .ok_or_else(|| invalid("Missing .velto-links.json media manifest."))?;
        let mut missing = Vec::new();
        for file in &index.files {
            let (len, hash) = self
                .checked_original(file, &file.source, || {
                    self.media_dirs.verify_original(&self.path, &file.source)
                })
                .map_err(failure)?;
            check_content(file, len, &hash).map_err(failure)?;
            if !matches_link(&destination_link(&self.path, file).map_err(failure)?, file)
                .map_err(failure)?
            {
                missing.push(file);
            }
        }
        self.collection_source()?;
        pool.verify_dependencies().map_err(failure)?;
        if Manifest::load(self, &pool).map_err(failure)?.as_ref() != Some(&index) {
            return Err(stale());
        }
        for file in &missing {
            create_link(&self.path, file).map_err(failure)?;
        }
        Ok(json!({"revision":self.doc.revision,"restored":missing.len(),"files":index.files}))
    }

    /// Repair a moved original for every placement and retained version that
    /// shares this path. A different recording needs an ordinary edit_media
    /// edit. This operation changes no version, document text or undo entry.
    pub(in crate::session) fn relink_media_link(
        &self,
        revision: u64,
        path: &str,
        source: &str,
    ) -> Outcome<Value> {
        self.check(revision)?;
        self.collection_source()?;
        let pool = self.resource_pool()?;
        let index = Manifest::load(self, &pool)
            .map_err(failure)?
            .ok_or_else(|| invalid("Missing .velto-links.json media manifest."))?;
        let old = index
            .get(path)
            .ok_or_else(|| invalid("Unknown media link path."))?;
        let link = destination_link(&self.path, old).map_err(failure)?;
        let present = matches_link(&link, old).map_err(failure)?;
        let canonical = self
            .media_dirs
            .checked_path(&self.path, source)
            .map_err(failure)?;
        let mut updated = index.clone();
        let new = updated
            .files
            .iter_mut()
            .find(|item| item.path == path)
            .unwrap();
        crate::package_workspace::check_destination(&canonical).map_err(invalid)?;
        new.source = absolute_name(&canonical).map_err(failure)?;
        self.read_original(&new.source, Some(new), None)
            .map_err(failure)?;
        let result = json!({"revision":revision,"file":new,"changed":!present || old != new});
        if present && old == new {
            return Ok(result);
        }
        let stage = tempfile::tempdir_in(link.parent().unwrap()).map_err(io_error)?;
        let replacement = stage.path().join("new");
        let backup = stage.path().join("previous");
        symlink(&new.source, &replacement).map_err(failure)?;
        if !matches_link(&replacement, new).map_err(failure)? {
            return Err(stale());
        }
        let mut output = NamedTempFile::new_in(self.path.parent().unwrap()).map_err(io_error)?;
        output
            .write_all(&updated.encode().map_err(failure)?)
            .map_err(io_error)?;
        output.as_file().sync_all().map_err(io_error)?;
        self.collection_source()?;
        pool.verify_dependencies().map_err(failure)?;
        if Manifest::load(self, &pool).map_err(failure)?.as_ref() != Some(&index)
            || destination_link(&self.path, old).map_err(failure)? != link
            || matches_link(&link, old).map_err(failure)? != present
        {
            return Err(stale());
        }
        // Rename directory entries, never write through a symlink. Exclusive
        // moves keep competing files intact, including during rollback.
        if present {
            publish(&link, &backup).map_err(io_error)?;
            if !matches_link(&backup, old).unwrap_or(false) {
                if publish(&backup, &link).is_err() {
                    let _ = stage.keep();
                }
                return Err(stale());
            }
        }
        if let Err(error) = publish(&replacement, &link) {
            if present && publish(&backup, &link).is_err() {
                let _ = stage.keep();
            }
            return Err(io_error(error));
        }
        if let Err(error) = output.persist(self.path.with_file_name(INDEX)) {
            let new = updated.get(path).unwrap();
            if !matches_link(&link, new).unwrap_or(false)
                || publish(&link, &replacement).is_err()
                || (present && publish(&backup, &link).is_err())
            {
                let _ = stage.keep();
            }
            return Err(io_error(error.error));
        }
        Ok(result)
    }
}

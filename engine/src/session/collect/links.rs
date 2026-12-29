//! A descriptor identifies an original but grants no access to it. Check the
//! link as directory data only. All byte reads open the original independently
//! through the normal startup grants, including when converting to a copy.
use super::*;
use std::{collections::BTreeSet, io::Read};

const INDEX: &str = ".velto-links.json";
const MAX_INDEX: u64 = 8 * 1024 * 1024;

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    version: u32,
    pub(super) files: Vec<File>,
}

fn malformed() -> io::Error {
    io::Error::new(
        ErrorKind::InvalidInput,
        "Invalid .velto-links.json media manifest.",
    )
}

fn denied(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::PermissionDenied, message.into())
}

pub(super) fn absolute_name(path: &Path) -> io::Result<String> {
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
        && crate::media::validate_path(source).is_ok()
        && !path.components().any(|part| match part {
            Component::ParentDir => true,
            #[cfg(windows)]
            Component::Normal(name) => backups::windows_alias(name),
            _ => false,
        })
        && path.extension().is_some_and(|ext| {
            ["wav", "aif", "aiff"]
                .iter()
                .any(|s| ext.eq_ignore_ascii_case(s))
        })
}

// Only the flat, numbered names emitted by Plan can become link destinations.
// In particular neither a path separator nor a Windows stream can be smuggled
// into the stem, and the number makes even case-folded names unambiguous.
fn valid_target(path: &str, index: usize) -> bool {
    let Some((stem, ext)) = path
        .strip_prefix(&format!("Media/{:04}-", index + 1))
        .and_then(|name| name.rsplit_once('.'))
    else {
        return false;
    };
    matches!(ext, "wav" | "aif" | "aiff")
        && (1..=48).contains(&stem.chars().count())
        && stem
            .chars()
            .all(|c| c.is_alphanumeric() || "-_ ".contains(c))
}

impl Manifest {
    fn validate(&self) -> io::Result<()> {
        if self.version != 1 || self.files.len() > MAX_FILES {
            return Err(malformed());
        }
        let mut total = 0;
        for (index, file) in self.files.iter().enumerate() {
            if !valid_target(&file.path, index)
                || !valid_source(&file.source)
                || file.bytes > crate::media::access::MAX_BYTES
                || file.fingerprint.len() != 64
                || !file
                    .fingerprint
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            {
                return Err(malformed());
            }
            total += file.bytes;
        }
        if total > MAX_TOTAL {
            return Err(malformed());
        }
        Ok(())
    }

    pub(super) fn load(project: &Path, pool: &Pool<'_>) -> io::Result<Option<Self>> {
        if project.file_name().is_none_or(|name| name != PROJECT) {
            return Ok(None);
        }
        let path = project.with_file_name(INDEX);
        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        Directories::new(vec![project.parent().ok_or_else(malformed)?.to_owned()])?;
        if templates::linked(&meta) || !meta.is_file() || meta.len() > MAX_INDEX {
            return Err(malformed());
        }
        let mut options = fs::File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1).custom_flags(0x00200000); // Open the reparse point itself.
        }
        let input = options.open(&path)?;
        let opened = input.metadata()?;
        if !opened.is_file() || templates::linked(&opened) || opened.len() != meta.len() {
            return Err(malformed());
        }
        let mut bytes = Vec::new();
        input.take(MAX_INDEX + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != meta.len() {
            return Err(malformed());
        }
        let index: Self = serde_json::from_slice(&bytes).map_err(|_| malformed())?;
        index.validate()?;
        let mut expected: BTreeSet<_> = pool
            .media_paths()
            .filter(|s| s.starts_with("Media/"))
            .collect();
        for file in &index.files {
            if !expected.remove(file.path.as_str()) {
                return Err(malformed());
            }
        }
        if !expected.is_empty() {
            return Err(malformed());
        }
        Ok(Some(index))
    }

    fn encode(&self) -> io::Result<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() as u64 > MAX_INDEX {
            return Err(malformed());
        }
        Ok(bytes)
    }

    pub(super) fn write_new(project: &Path, files: &[File]) -> io::Result<()> {
        let index = Self {
            version: 1,
            files: files.to_vec(),
        };
        let mut out = fs::File::create_new(project.with_file_name(INDEX))?;
        out.write_all(&index.encode()?)?;
        out.sync_all()
    }

    pub(super) fn get(&self, path: &str) -> Option<&File> {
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

fn destination_link(project: &Path, file: &File) -> io::Result<PathBuf> {
    let name = file.path.strip_prefix("Media/").ok_or_else(malformed)?;
    Ok(media_directory(project)?.join(name))
}

fn matches_link(path: &Path, file: &File) -> io::Result<bool> {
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

fn symlink(source: &str, path: &Path) -> io::Result<()> {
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
        if let Some(file) = link {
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
            if absolute_name(&canonical)? != name {
                return Err(malformed());
            }
        }
        let (bytes, hash) = self.media_dirs.read(&self.path, name, pin).map_err(|e| {
            if let Some(file) = link {
                io::Error::new(
                    e.kind(),
                    format!("Cannot read the original for '{}'. {e}", file.path),
                )
            } else {
                e
            }
        })?;
        if let Some(file) = link {
            check_content(file, bytes.len() as u64, &hash)?;
        }
        Ok((bytes, hash))
    }

    pub(in crate::session) fn read_project_media(
        &self,
        name: &str,
        pin: Option<&str>,
    ) -> io::Result<(Vec<u8>, String)> {
        if name.starts_with("Media/") && self.path.file_name().is_some_and(|n| n == PROJECT) {
            let pool = self
                .resource_pool()
                .map_err(|(_, reason)| io::Error::other(reason))?;
            if let Some(index) = Manifest::load(&self.path, &pool)? {
                let file = index.get(name).ok_or_else(malformed)?;
                check_for_collection(&self.path, file, true)?;
                let data = self.read_original(&file.source, Some(file), pin)?;
                check_for_collection(&self.path, file, true)?;
                if Manifest::load(&self.path, &pool)?.as_ref() != Some(&index) {
                    return Err(malformed());
                }
                return Ok(data);
            }
        }
        self.media_dirs.read(&self.path, name, pin)
    }

    // Omit original absolute paths and content hashes from the link picker.
    pub(in crate::session) fn link_targets(&self) -> Outcome<Vec<String>> {
        let pool = self.resource_pool()?;
        let index = Manifest::load(&self.path, &pool)
            .map_err(failure)?
            .ok_or_else(|| invalid("Missing media manifest."))?;
        Ok(index.files.into_iter().map(|file| file.path).collect())
    }

    /// Called only after unpacking a symlink package and installing the user's
    /// startup grants. Validate the complete plan before creating any links.
    pub(crate) fn restore_media_links(&self) -> Outcome<Value> {
        self.collection_source()?;
        let pool = self.resource_pool()?;
        let index = Manifest::load(&self.path, &pool)
            .map_err(failure)?
            .ok_or_else(|| invalid("Missing .velto-links.json media manifest."))?;
        let mut missing = Vec::new();
        for file in &index.files {
            self.read_original(&file.source, Some(file), None)
                .map_err(failure)?;
            if !matches_link(&destination_link(&self.path, file).map_err(failure)?, file)
                .map_err(failure)?
            {
                missing.push(file);
            }
        }
        self.collection_source()?;
        pool.verify_dependencies().map_err(failure)?;
        if Manifest::load(&self.path, &pool).map_err(failure)?.as_ref() != Some(&index) {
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
        let index = Manifest::load(&self.path, &pool)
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
        let result = json!({"revision":revision,"file":new});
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
        if Manifest::load(&self.path, &pool).map_err(failure)?.as_ref() != Some(&index)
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

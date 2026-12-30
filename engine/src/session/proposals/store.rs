//! One bounded JSON-lines file per project in the active settings directory.
//! No field in a proposal is ever interpreted as a file name.
use super::*;
use crate::{media::access, reload};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const MAX_BYTES: usize = 2 * 1024 * 1024;

pub(super) struct Inbox {
    path: PathBuf,
    original: Option<String>,
    pub(super) owner: String,
    pub(super) source: String,
    pub(super) entries: Vec<(String, Proposal)>,
}

fn directory(path: &Path) -> Outcome<()> {
    templates::check_destination(path)?;
    for ancestor in path.ancestors() {
        let meta = ancestor.symlink_metadata().map_err(io_error)?;
        if !meta.is_dir() || templates::linked(&meta) {
            return Err(invalid("Expected a local directory without links."));
        }
    }
    access::Directories::new(vec![path.to_owned()]).map_err(io_error)?;
    Ok(())
}

fn read(path: &Path, limit: usize) -> Outcome<Option<String>> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result.map_err(io_error)?,
    };
    if !meta.is_file() || templates::linked(&meta) || meta.len() > limit as u64 {
        return Err(invalid(
            "Expected a regular file without links within the size limit.",
        ));
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x00200000);
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = options.open(path).map_err(io_error)?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_file() || templates::linked(&metadata) {
        return Err(invalid("Unexpected proposal file type."));
    }
    access::check_handle(&file, path).map_err(io_error)?;
    let mut text = String::new();
    (&file)
        .take(limit as u64 + 1)
        .read_to_string(&mut text)
        .map_err(io_error)?;
    if text.len() > limit || text.len() as u64 != meta.len() {
        return Err(conflict());
    }
    access::check_handle(&file, path).map_err(io_error)?;
    Ok(Some(text))
}

fn canonical_file(path: &Path) -> Outcome<PathBuf> {
    templates::check_destination(path)?;
    let parent = path.parent().ok_or_else(conflict)?;
    directory(parent)?;
    Ok(parent
        .canonicalize()
        .map_err(io_error)?
        .join(path.file_name().ok_or_else(conflict)?))
}

fn owner(path: &Path, project_id: Option<&str>) -> String {
    let mut owner = Sha256::new();
    owner.update(path.as_os_str().as_encoded_bytes());
    if let Some(id) = project_id {
        owner.update([0]);
        owner.update(id.as_bytes());
    }
    format!("{:x}", owner.finalize())
}

#[cfg(test)]
#[test]
fn package_inbox_is_bound_to_both_the_outer_path_and_project_identity() {
    let outer = Path::new("Shared.veltopack");
    let key = owner(outer, Some("review"));
    for other in [
        owner(Path::new("Copy.veltopack"), Some("review")),
        owner(Path::new("draft/project.velto"), Some("review")),
        owner(outer, Some("replacement")),
        owner(outer, None),
    ] {
        assert_ne!(key, other);
    }
}

fn project(session: &Session) -> Outcome<(String, String)> {
    let base = session.proposal_base();
    if base.error.is_some() {
        // A failed reload may still expose the previous project's identity.
        return Err(conflict());
    }
    let (owner, path) = if let Some(package) = session.proposal_package() {
        // Never key a shared inbox by a participant's disposable workspace.
        // With no persisted ID, isolate the inbox to this open package.
        let project = base.project.as_ref().ok_or_else(conflict)?;
        let package = canonical_file(package)?;
        let metadata = package.symlink_metadata().map_err(|_| conflict())?;
        if !metadata.is_file() || templates::linked(&metadata) {
            return Err(conflict());
        }
        let file = File::open(&package).map_err(|_| conflict())?;
        access::check_published(&file, &package).map_err(|_| conflict())?;
        let canonical = package.canonicalize().map_err(|_| conflict())?;
        access::check_handle(&file, &canonical).map_err(|_| conflict())?;
        let workspace = session.shared_workspace().ok_or_else(conflict)?;
        (
            owner(&canonical, Some(&project.id)),
            canonical_file(workspace.project())?,
        )
    } else {
        session.check(session.doc.revision)?;
        let project = session.project()?;
        let path = canonical_file(&session.path)?;
        let id = project.id_persisted.then_some(project.id.as_str());
        (owner(&path, id), path)
    };
    let source = read(&path, 4 * 1024 * 1024)?.ok_or_else(conflict)?;
    if source.strip_prefix('\u{feff}').unwrap_or(&source) != base.source {
        return Err(conflict());
    }
    Ok((owner, digest(source)))
}

impl Inbox {
    pub(super) fn open(session: &Session) -> Outcome<Self> {
        let (owner, source) = project(session)?;
        let prefs = session.settings.path().parent().ok_or_else(conflict)?;
        directory(prefs)?;
        let root = prefs.canonicalize().map_err(io_error)?.join("proposals");
        let path = root.join(format!("{owner}.velto-proposals"));
        let original = match root.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            other => {
                other.map_err(io_error)?;
                directory(&root)?;
                read(&path, MAX_BYTES)?
            }
        };
        let mut entries = Vec::new();
        if let Some(text) = &original {
            for line in text.lines() {
                let id = digest(line);
                if entries.len() == MAX_PROPOSALS || entries.iter().any(|(key, _)| key == &id) {
                    return Err(invalid("Invalid or duplicate proposal records."));
                }
                let p: Proposal = serde_json::from_str(line).map_err(invalid_record)?;
                if p.owner != owner || p.diff.len() > MAX_DIFF_BYTES {
                    return Err(invalid("Invalid proposal owner or diff."));
                }
                check_request(&p.title, &p.actor, &p.edits)?;
                entries.push((id, p));
            }
        }
        Ok(Self {
            path,
            original,
            owner,
            source,
            entries,
        })
    }

    pub(super) fn append(&mut self, session: &Session, proposal: &Proposal) -> Outcome<String> {
        let line = serde_json::to_string(proposal).map_err(invalid_record)?;
        let mut next = self.original.clone().unwrap_or_default();
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(&line);
        next.push('\n');
        self.save(Some(session), next)?;
        Ok(digest(line))
    }

    pub(super) fn remove(&mut self, session: &Session, index: usize) -> Outcome<String> {
        let text = self.original.as_deref().ok_or_else(conflict)?;
        let next = text
            .split_inclusive('\n')
            .enumerate()
            .filter_map(|(i, line)| (i != index).then_some(line))
            .collect();
        self.save(Some(session), next)?.ok_or_else(conflict)
    }

    pub(super) fn restore(&mut self, previous: String) -> Outcome<()> {
        self.save(None, previous).map(|_| ())
    }

    fn save(&mut self, session: Option<&Session>, next: String) -> Outcome<Option<String>> {
        if next.len() > MAX_BYTES {
            return Err(invalid(
                "Pending proposals exceed 2 MiB. Resolve some proposals first.",
            ));
        }
        let root = self.path.parent().ok_or_else(conflict)?;
        directory(root.parent().ok_or_else(conflict)?)?;
        if self.original.is_none()
            && let Err(e) = fs::create_dir(root)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(io_error(e));
        }
        directory(root)?;
        let mut temp = NamedTempFile::new_in(root).map_err(io_error)?;
        temp.write_all(next.as_bytes()).map_err(io_error)?;
        temp.as_file().sync_all().map_err(io_error)?;
        let verify = || {
            directory(root)?;
            if read(&self.path, MAX_BYTES)? != self.original {
                return Err((
                    "conflict",
                    "The proposal file changed. Review it again.".into(),
                ));
            }
            if let Some(session) = session {
                let (owner, source) = project(session)?;
                if owner != self.owner || source != self.source {
                    return Err(conflict());
                }
            }
            Ok(())
        };
        if self.original.is_none() {
            verify()?;
            temp.persist_noclobber(&self.path)
                .map_err(|e| io_error(e.error))?;
        } else {
            reload::replace(temp, &self.path, verify, io_error)?;
        }
        Ok(self.original.replace(next))
    }
}

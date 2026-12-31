//! Automatic copies contain saved project data only. One worker owns a frozen
//! revision at a time and never receives a live adapter or session handle.
use super::*;
use crate::{
    background::{Ticket, Work},
    model::{BackupInfo, BackupSettings},
    plugin_state::{self, resources::Store},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::Path,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const SOURCE: &str = ".velto-backup";
const RECORD: &str = ".meta";

fn source_path(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{id}{SOURCE}"))
}

fn record_path(root: &Path, id: &str) -> PathBuf {
    root.join(format!("{id}{RECORD}"))
}

#[derive(Default)]
pub(super) struct Scheduler {
    waiting: Option<Ticket>,
    worker: Option<JoinHandle<Outcome<()>>>,
    last: Option<(PathBuf, Instant)>,
    pub(super) error: Option<String>,
}

impl Scheduler {
    pub(super) fn busy(&self) -> bool {
        self.worker.is_some() || self.waiting.is_some()
    }
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Backup {
    info: BackupInfo,
    sha256: String,
    pool_sha256: String,
}

fn directory(path: &Path) -> Outcome<()> {
    let meta = fs::symlink_metadata(path).map_err(io_error)?;
    if !meta.is_dir() || templates::linked(&meta) {
        return Err(invalid(
            "Expected a directory without links or reparse points.",
        ));
    }
    Ok(())
}

fn same_path(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        let normalize = |p: &Path| {
            p.to_string_lossy()
                .trim_start_matches(r"\\?\")
                .to_lowercase()
        };
        normalize(a) == normalize(b)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

// Snapshot tag components must be portable even when Git runs on another OS.
pub(super) fn windows_alias(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy();
    let stem = name
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    name.ends_with([' ', '.'])
        || matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
}

fn regular(path: &Path) -> Outcome<()> {
    let meta = fs::symlink_metadata(path).map_err(io_error)?;
    if !meta.is_file() || templates::linked(&meta) {
        return Err(invalid("Expected a regular backup file without links."));
    }
    Ok(())
}

fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn read_record(root: &Path, id: &str) -> Outcome<Backup> {
    if !valid_id(id) {
        return Err(invalid("Expected a backup ID from list_backups."));
    }
    directory(root)?;
    let path = record_path(root, id);
    regular(&path)?;
    let text = reload::read_text(&path, String::new()).map_err(invalid)?;
    let entry: Backup = serde_json::from_str(&text).map_err(|e| invalid(e.to_string()))?;
    if entry.info.id != id || !entry.info.file.is_absolute() {
        return Err(invalid("Invalid backup metadata."));
    }
    regular(&source_path(root, id))?;
    Ok(entry)
}

fn catalog(root: &Path) -> Outcome<Vec<Backup>> {
    if let Err(e) = fs::symlink_metadata(root)
        && e.kind() == io::ErrorKind::NotFound
    {
        return Ok(Vec::new());
    }
    directory(root)?;
    let mut entries = Vec::new();
    for item in fs::read_dir(root).map_err(io_error)? {
        let item = item.map_err(io_error)?;
        // An interrupted write or damaged record must not hide older copies.
        if let Some(id) = item
            .file_name()
            .to_str()
            .and_then(|name| name.strip_suffix(RECORD))
            && valid_id(id)
            && let Ok(entry) = read_record(root, id)
        {
            entries.push(entry);
        }
    }
    entries.sort_by_key(|e| std::cmp::Reverse((e.info.created_ms, e.info.revision)));
    Ok(entries)
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

impl Backup {
    fn source(&self, root: &Path) -> Outcome<String> {
        if read_record(root, &self.info.id)? != *self {
            return Err(("conflict", "Backup changed. Select it again.".into()));
        }
        let path = source_path(root, &self.info.id);
        let text = reload::read_text(&path, String::new()).map_err(invalid)?;
        if digest(&text) != self.sha256 {
            return Err(invalid("Backup source checksum mismatch."));
        }
        Ok(text)
    }

    fn check_pool(
        &self,
        path: &Path,
        project: &crate::model::Project,
        verify_blobs: bool,
    ) -> Outcome<()> {
        let digest =
            crate::resource_pool::manifest_digest(path, project, verify_blobs).map_err(io_error)?;
        if digest != self.pool_sha256 {
            return Err(invalid("Backup resource manifest mismatch."));
        }
        Ok(())
    }

    fn intact(&self, root: &Path) -> Outcome<()> {
        let (project, states) = format::parse_with_states(&self.source(root)?).map_err(invalid)?;
        self.check_pool(&source_path(root, &self.info.id), &project, true)?;
        let store = Store::beside(&source_path(root, &self.info.id));
        for key in plugin_state::referenced_resources(&states) {
            store.read(key).map_err(io_error)?;
        }
        Ok(())
    }

    // Resource lifetime belongs to the project resource pool. Even an expired
    // snapshot can share blobs with another document or an unknown reference.
    fn retire(&self, root: &Path) -> Outcome<()> {
        self.source(root)?;
        fs::remove_file(record_path(root, &self.info.id)).map_err(io_error)?;
        fs::remove_file(source_path(root, &self.info.id)).map_err(io_error)
    }

    fn save(
        mut self,
        root: &Path,
        origin: &Path,
        text: &str,
        settings: BackupSettings,
    ) -> Outcome<()> {
        if let Err(e) = fs::create_dir(root)
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(io_error(e));
        }
        let mut previous = catalog(root)?;
        if self
            .info
            .file
            .parent()
            .is_some_and(|parent| same_path(parent, root))
        {
            return Err(invalid("Keep active projects outside the backup store."));
        }
        previous.retain(|entry| {
            same_path(&entry.info.file, &self.info.file)
                && entry.info.id_persisted == self.info.id_persisted
                && (!self.info.id_persisted || entry.info.project_id == self.info.project_id)
        });
        self.sha256 = digest(text);
        let project = format::parse(text).map_err(invalid)?;
        self.pool_sha256 =
            crate::resource_pool::manifest_digest(origin, &project, false).map_err(io_error)?;
        let duplicate = previous.first().is_some_and(|e| {
            e.sha256 == self.sha256 && e.pool_sha256 == self.pool_sha256 && e.intact(root).is_ok()
        });
        if !duplicate {
            let path = source_path(root, &self.info.id);
            files::write_new(&path, text, Some((origin, text)), || directory(root))?;
            self.check_pool(&path, &project, true)?;
            // The record is the commit marker. No reader can select this
            // copy until the document and all its resources are synced.
            let mut marker = NamedTempFile::new_in(root).map_err(io_error)?;
            serde_json::to_writer(&mut marker, &self).map_err(|e| invalid(e.to_string()))?;
            marker.as_file().sync_all().map_err(io_error)?;
            directory(root)?;
            marker
                .persist_noclobber(record_path(root, &self.info.id))
                .map_err(|e| io_error(e.error))?;
        }
        let keep = usize::from(settings.keep) - usize::from(!duplicate);
        for old in previous.into_iter().skip(keep) {
            old.retire(root)?;
        }
        Ok(())
    }
}

impl Session {
    fn backup_root(&self) -> PathBuf {
        self.settings.path().with_extension("backups")
    }

    /// Resource maintenance must include both history stacks and all saved
    /// sources, even a copy left without a marker by an interrupted write.
    /// Resolve relative resources beside the supplied path. Fail closed on
    /// unreadable input, an unknown reference or a concurrent backup.
    pub(crate) fn visit_recovery_sources(
        &self,
        mut visit: impl FnMut(&Path, &str) -> Outcome<()>,
    ) -> Outcome<()> {
        if self.backups.worker.is_some() {
            return Err(("conflict", "Wait for the current backup to finish.".into()));
        }
        for step in self.undo.iter().chain(&self.redo) {
            visit(&self.path, &step.source)?;
        }
        let root = self.backup_root();
        if let Err(e) = fs::symlink_metadata(&root)
            && e.kind() == io::ErrorKind::NotFound
        {
            return Ok(());
        }
        directory(&root)?;
        for item in fs::read_dir(&root).map_err(io_error)? {
            let path = item.map_err(io_error)?.path();
            if let Some(id) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(RECORD))
                .filter(|id| valid_id(id))
            {
                read_record(&root, id)?;
            }
            if path
                .extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("velto-backup"))
            {
                regular(&path)?;
                let id = path
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .unwrap_or("");
                let source =
                    if valid_id(id) && record_path(&root, id).try_exists().map_err(io_error)? {
                        read_record(&root, id)?.source(&root)?
                    } else {
                        reload::read_text(&path, String::new()).map_err(invalid)?
                    };
                visit(&path, &source)?;
            }
        }
        Ok(())
    }

    /// Only a verified, independently stored copy can be recovered without
    /// relying on the active project. Unpublished copies have no such proof.
    pub(super) fn recovery_info(
        &self,
        path: &Path,
        project: &crate::model::Project,
    ) -> Outcome<Option<BackupInfo>> {
        let root = self.backup_root();
        let id = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if !valid_id(id) || !record_path(&root, id).try_exists().map_err(io_error)? {
            return Ok(None);
        }
        let entry = read_record(&root, id)?;
        if entry.info.id_persisted != project.id_persisted
            || (project.id_persisted && entry.info.project_id != project.id)
        {
            return Err(invalid("Backup project identity mismatch."));
        }
        entry.check_pool(path, project, false)?;
        // Purge compares the active source path, including for projects with
        // no persisted ID. Keep the external path in the catalog itself.
        let mut info = entry.info;
        if same_path(&info.file, self.output_base()) {
            info.file = self.path.clone();
        }
        Ok(Some(info))
    }

    pub(super) fn poll_backups(&mut self, now: Instant) {
        if let Some(worker) = &self.backups.worker {
            if !worker.is_finished() {
                return;
            }
            let result = self
                .backups
                .worker
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err(("io", "Backup worker stopped unexpectedly.".into())));
            self.backups.error = result
                .err()
                .map(|(_, error)| format!("Automatic backup failed. {error}"));
        }
        // Recheck eligibility on every poll. Any early return withdraws the
        // ticket without advancing the interval or retaining a stale revision.
        let mut waiting = self.backups.waiting.take();
        let Some(settings) = self.settings.backups().filter(|s| s.enabled) else {
            return;
        };
        // The backup catalog belongs to the installation. It must never
        // receive a particular actor's unpublished text or resource pool.
        let document = self.shared_document();
        let origin = self
            .shared_workspace()
            .map_or(self.path.as_path(), |w| w.project());
        let Some(project) = &document.project else {
            return;
        };
        if document.error.is_some()
            || self.backups.last.as_ref().is_some_and(|(path, time)| {
                path == origin
                    && now.duration_since(*time)
                        < Duration::from_secs(settings.interval_seconds.into())
            })
        {
            return;
        }
        let Some(permit) = self.background.try_start(Work::Backup, &mut waiting) else {
            self.backups.waiting = waiting;
            return;
        };
        let entry = Backup {
            info: BackupInfo {
                id: format!("{:032x}", rand::random::<u128>()),
                file: self.output_base().to_owned(),
                revision: document.revision,
                project_id: project.id.clone(),
                id_persisted: project.id_persisted,
                created_ms: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
            },
            sha256: String::new(),
            pool_sha256: String::new(),
        };
        let text = document.source.clone();
        let root = self.backup_root();
        // Resource manifests live beside project.velto inside the workspace.
        let origin = origin.to_owned();
        self.backups.last = Some((origin.clone(), now));
        match thread::Builder::new()
            .name("project-backup".into())
            .spawn(permit.guard(move || entry.save(&root, &origin, &text, settings)))
        {
            Ok(worker) => {
                self.backups.worker = Some(worker);
            }
            Err(e) => self.backups.error = Some(format!("Could not start automatic backup. {e}")),
        }
    }

    pub(super) fn list_backups(&self) -> Outcome<Value> {
        let entries: Vec<_> = catalog(&self.backup_root())?
            .into_iter()
            .map(|entry| entry.info)
            .collect();
        Ok(json!({"backups":entries, "backup_error":self.backups.error}))
    }

    fn recovery_path(&self, name: &str, original: &Path) -> Outcome<PathBuf> {
        use std::path::Component;
        let name = Path::new(name.trim());
        templates::check_destination(name)?;
        files::package_extension(name)?;
        if !name.is_absolute()
            && (name.has_root() || matches!(name.components().next(), Some(Component::Prefix(_))))
        {
            return Err(invalid("Choose a relative or absolute project path."));
        }
        #[cfg(windows)]
        if name.components().any(|part| match part {
            Component::Prefix(prefix) => !matches!(
                prefix.kind(),
                std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
            ),
            Component::Normal(word) => windows_alias(word),
            _ => false,
        }) {
            return Err(invalid(
                "Choose a local project path without device names or aliases.",
            ));
        }
        let path = self.output_base().with_file_name(name);
        crate::package_workspace::check_destination(&path).map_err(invalid)?;
        let parent = path
            .parent()
            .ok_or_else(|| invalid("Missing project directory."))?;
        for dir in parent.ancestors() {
            directory(dir)?;
        }
        let parent = parent.canonicalize().map_err(io_error)?;
        let path = parent.join(path.file_name().unwrap());
        let root = self.backup_root().canonicalize().map_err(io_error)?;
        // Metadata can describe a missing file. Never open its path, even for
        // canonicalization. The engine records the canonical project name.
        if parent.ancestors().any(|dir| same_path(dir, &root))
            || same_path(&path, original)
            || same_path(&path, self.output_base())
        {
            return Err(invalid(
                "Choose a new destination outside the backup store and original paths.",
            ));
        }
        match fs::symlink_metadata(&path) {
            Ok(_) => Err(invalid("The destination already exists.")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(path),
            Err(e) => Err(io_error(e)),
        }
    }

    pub(super) fn recover_backup(&self, revision: u64, id: &str, name: &str) -> Outcome<Value> {
        // Recovery must still work when the active project is unreadable.
        if revision != self.doc.revision {
            return Err(conflict());
        }
        let root = self.backup_root();
        let entry = read_record(&root, id)?;
        let path = self.recovery_path(name, &entry.info.file)?;
        let text = entry.source(&root)?;
        let (project, states) =
            format::parse_document(&text, &entry.info.project_id).map_err(invalid)?;
        if project.id != entry.info.project_id || project.id_persisted != entry.info.id_persisted {
            return Err(invalid("Backup project identity mismatch."));
        }
        let origin = source_path(&root, id);
        let pool = crate::resource_pool::Pool::open(&origin, &project, &text, &states)
            .map_err(io_error)?;
        templates::check_snapshot_media(&pool)?;
        let copy = identity::independent(&text);
        files::write_package(&path, &copy, Some((&origin, &text)), || {
            entry.check_pool(&origin, &project, false)?;
            if self.recovery_path(name, &entry.info.file)? != path || entry.source(&root)? != text {
                return Err(conflict());
            }
            Ok(())
        })?;
        Ok(json!({"revision":revision,"path":path}))
    }
}

#[cfg(test)]
#[path = "backups/tests.rs"]
mod tests;

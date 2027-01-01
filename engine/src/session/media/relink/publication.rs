//! A package link is shared by all references to its member, including retained
//! versions. Keep its bytes, fingerprint and member name fixed throughout.
use super::*;
use crate::{
    model::history::{Edit, Operation, Receipt},
    package::links::File,
    package_workspace::{MemberVersion, pin_relink_directory, regular_member, verify_directory},
    session::{collect::publish, history},
};
use std::io::{Read, Write};

const ACTION: &str = "Relink missing originals";

#[cfg(test)]
thread_local! {
    pub(super) static COMPETING_FILE: std::cell::Cell<Option<PathBuf>> = const { std::cell::Cell::new(None) };
}

struct Pair {
    old: File,
    present: bool,
    new: File,
}

pub(super) struct Repair {
    project: PathBuf,
    package: Option<PathBuf>,
    project_id: String,
    actor: String,
    edit: Edit,
    pairs: Vec<Pair>,
    original: Vec<u8>,
    updated: Vec<u8>,
}

impl RelinkState {
    fn repair(&self, step: &history::Step) -> Option<&Repair> {
        self.history.get(&step.id).filter(|repair| {
            step.name == ACTION && step.actor_id == repair.actor && step.edit == repair.edit
        })
    }

    // The session owns both the paths and the right to reverse this repair.
    // Never read link repair instructions from a portable history archive.
    pub(in crate::session) fn omit_repairs(&self, stack: &mut Vec<history::Step>, current: &str) {
        let mut next = current;
        let mut omit = BTreeSet::new();
        for (i, step) in stack.iter().enumerate().rev() {
            if step.source == next && self.repair(step).is_some() {
                omit.insert(i);
            }
            next = &step.source;
        }
        let mut index = 0;
        stack.retain(|_| {
            index += 1;
            !omit.contains(&(index - 1))
        });
    }
}

pub(super) fn descriptor(path: &Path) -> Outcome<Vec<u8>> {
    let mut bytes = Vec::new();
    regular_member(path)
        .map_err(io_error)?
        .take(package::MAX_LINKS + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() as u64 > package::MAX_LINKS {
        return Err(stale());
    }
    Ok(bytes)
}

enum Entry<'a> {
    Link(&'a File),
    Manifest(&'a [u8]),
}

impl Entry<'_> {
    fn matches(&self, path: &Path) -> bool {
        match self {
            Self::Link(file) => links::matches_link(path, file).unwrap_or(false),
            Self::Manifest(bytes) => descriptor(path).is_ok_and(|data| data == *bytes),
        }
    }
}

// Both moves are exclusive. Record each successful move before inspecting it,
// so a racing replacement also takes the rollback path.
struct Swap<'a> {
    path: PathBuf,
    old: Option<Entry<'a>>,
    new: Option<Entry<'a>>,
    backup: PathBuf,
    staged: PathBuf,
    moved: bool,
    installed: bool,
}

impl Swap<'_> {
    fn install(&mut self) -> Outcome<()> {
        if let Some(old) = &self.old {
            publish(&self.path, &self.backup).map_err(io_error)?;
            self.moved = true;
            if !old.matches(&self.backup) {
                return Err(stale());
            }
        }
        if let Some(new) = &self.new {
            publish(&self.staged, &self.path).map_err(io_error)?;
            self.installed = true;
            if !new.matches(&self.path) {
                return Err(stale());
            }
        }
        Ok(())
    }

    fn rollback(&self) -> bool {
        if self.installed
            && (!self.new.as_ref().is_some_and(|n| n.matches(&self.path))
                || publish(&self.path, &self.staged).is_err()
                || !self.new.as_ref().is_some_and(|n| n.matches(&self.staged)))
        {
            return false;
        }
        !self.moved || publish(&self.backup, &self.path).is_ok()
    }
}

#[cfg(test)]
#[test]
fn batch_relink_rollback_keeps_competing_entries_and_the_original_backup() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let mut swap = Swap {
        path: dir.path().join("index"),
        old: Some(Entry::Manifest(b"original")),
        new: Some(Entry::Manifest(b"updated")),
        backup: dir.path().join("previous"),
        staged: dir.path().join("next"),
        moved: false,
        installed: false,
    };
    fs::write(&swap.path, b"original").unwrap();
    fs::write(&swap.staged, b"updated").unwrap();
    swap.install().unwrap();
    assert!(swap.rollback());
    assert_eq!(fs::read(&swap.path).unwrap(), b"original");
    swap.install().unwrap();
    fs::write(&swap.path, b"competing").unwrap();
    assert!(!swap.rollback());
    assert_eq!(fs::read(&swap.path).unwrap(), b"competing");
    assert_eq!(fs::read(&swap.backup).unwrap(), b"original");
}

impl Repair {
    fn verify_workspace(&self, session: &Session) -> Outcome<()> {
        if let Some(w) = &session.workspace {
            if w.project() != session.path || w.mode() != "symlink" {
                return Err(stale());
            }
            w.verify_original().map_err(|_| stale())?;
            w.verify_resource_owners().map_err(|_| stale())?;
        } else if session.package_path.is_some() {
            return Err(stale());
        }
        Ok(())
    }

    fn verify_files(&self, session: &Session) -> Outcome<()> {
        let mut verified = BTreeSet::new();
        for pair in &self.pairs {
            let file = &pair.new;
            if pair.old.source != file.source
                && session
                    .media_dirs
                    .checked_path(&session.path, &pair.old.source)
                    .is_ok()
            {
                return Err(stale());
            }
            if !verified.insert((&file.source, &file.fingerprint, file.bytes)) {
                continue;
            }
            let canonical = session
                .media_dirs
                .checked_path(&session.path, &file.source)
                .map_err(|_| stale())?;
            crate::package_workspace::check_destination(&canonical).map_err(invalid)?;
            if links::absolute_name(&canonical).map_err(io_error)? != file.source {
                return Err(stale());
            }
            let (bytes, pin) = session
                .media_dirs
                .verify_original(&session.path, &file.source)
                .map_err(|_| stale())?;
            if bytes != file.bytes || pin != file.fingerprint {
                return Err(stale());
            }
        }
        Ok(())
    }

    fn install(&self, session: &Session, forward: bool, preview: Option<&Preview>) -> Outcome<()> {
        if self.project != session.path
            || self.package != session.package_path
            || self.project_id != session.project()?.id
            || session.doc.error.is_some()
        {
            return Err(stale());
        }
        if session.managed.is_some()
            && !session.connection.is_some_and(|id| {
                session.desktop_media_access(id)
                    && session.has_capability(id, "structure")
                    && session.has_capability(id, "edit")
                    && session.shares_workspace(id)
            })
        {
            return Err(denied());
        }
        let (before, after) = if forward {
            (&self.original, &self.updated)
        } else {
            (&self.updated, &self.original)
        };
        self.verify_workspace(session)?;
        let index = session.path.with_file_name(package::LINKS);
        let pool = session.resource_pool()?;
        let bom = session.collection_source()?;
        let manifest = Manifest::load(session, &pool)
            .map_err(io_error)?
            .ok_or_else(stale)?;
        if descriptor(&index)? != *before {
            return Err(stale());
        }
        let root = session.path.parent().ok_or_else(stale)?;
        let media = root.join("Media");
        let root_pin = pin_relink_directory(root).map_err(io_error)?;
        let media_pin = pin_relink_directory(&media).map_err(io_error)?;
        let original = MemberVersion::published(
            regular_member(&index).map_err(io_error)?,
            <sha2::Sha256 as sha2::Digest>::digest(before).into(),
        )
        .map_err(io_error)?;
        original.verify(&index).map_err(|_| stale())?;
        if let Some(p) = preview {
            p.check(session)?;
        }
        let stage = match &session.workspace {
            Some(w) => w.relink_stage(),
            None => tempfile::Builder::new()
                .prefix(".velto-relink-")
                .tempdir_in(root),
        }
        .map_err(io_error)?;
        let stage_pin = pin_relink_directory(stage.path()).map_err(io_error)?;
        let locations = || -> Outcome<()> {
            verify_directory(root, &root_pin).map_err(|_| stale())?;
            verify_directory(&media, &media_pin).map_err(|_| stale())?;
            verify_directory(stage.path(), &stage_pin).map_err(|_| stale())?;
            Ok(())
        };
        let mut swaps = Vec::new();
        for (i, pair) in self.pairs.iter().enumerate() {
            let (old, present, new, wanted) = if forward {
                (&pair.old, pair.present, &pair.new, true)
            } else {
                (&pair.new, true, &pair.old, pair.present)
            };
            if manifest.get(&old.path) != Some(old) {
                return Err(stale());
            }
            let path = links::destination_link(&session.path, old).map_err(io_error)?;
            if links::matches_link(&path, old).map_err(io_error)? != present {
                return Err(stale());
            }
            locations()?;
            let staged = stage.path().join(format!("new-{i}"));
            if wanted {
                links::symlink(&new.source, &staged).map_err(io_error)?;
                if !links::matches_link(&staged, new).map_err(io_error)? {
                    return Err(stale());
                }
            }
            swaps.push(Swap {
                path,
                old: present.then_some(Entry::Link(old)),
                new: wanted.then_some(Entry::Link(new)),
                backup: stage.path().join(format!("old-{i}")),
                staged,
                moved: false,
                installed: false,
            });
        }
        if before != after {
            locations()?;
            let staged = stage.path().join("manifest");
            let mut output = std::fs::File::create_new(&staged).map_err(io_error)?;
            output.write_all(after).map_err(io_error)?;
            output.sync_all().map_err(io_error)?;
            swaps.push(Swap {
                path: index.clone(),
                old: Some(Entry::Manifest(before)),
                new: Some(Entry::Manifest(after)),
                backup: stage.path().join("previous"),
                staged,
                moved: false,
                installed: false,
            });
        }
        self.verify_files(session)?;
        let check = |expected: &[u8]| -> Outcome<()> {
            locations()?;
            self.verify_workspace(session)?;
            pool.verify_dependencies().map_err(io_error)?;
            if session.collection_source()? != bom || descriptor(&index)? != expected {
                return Err(stale());
            }
            Ok(())
        };
        check(before)?;
        if let Some(p) = preview {
            session
                .media_dirs
                .relink_directory(&p.directory)
                .map_err(|_| stale())?;
            if pool.manifest_stamp() != p.inputs.resources || p.inputs.bom != bom {
                return Err(stale());
            }
        }
        let result = (|| {
            for swap in &mut swaps {
                locations()?;
                if swap.path == index {
                    check(before)?;
                } else if let Some(Entry::Link(file)) = swap.old.as_ref().or(swap.new.as_ref())
                    && links::destination_link(&session.path, file).map_err(io_error)? != swap.path
                {
                    return Err(stale());
                }
                original.verify(&index).map_err(|_| stale())?;
                if let Some(p) = preview {
                    p.check(session)?;
                }
                swap.install()?;
                #[cfg(test)]
                if let Some(path) = COMPETING_FILE.take() {
                    std::fs::File::create_new(path)
                        .unwrap()
                        .write_all(b"competing")
                        .unwrap();
                }
            }
            for pair in &self.pairs {
                let (file, present) = if forward {
                    (&pair.new, true)
                } else {
                    (&pair.old, pair.present)
                };
                let path = links::destination_link(&session.path, file).map_err(io_error)?;
                if links::matches_link(&path, file).map_err(io_error)? != present {
                    return Err(stale());
                }
            }
            self.verify_files(session)?;
            check(after)?;
            if let Some(p) = preview {
                p.check(session)?;
            }
            Ok(())
        })();
        if result.is_err() {
            let mut restored = true;
            for swap in swaps.iter().rev() {
                restored &= locations().is_ok() && swap.rollback();
            }
            if !restored {
                let _ = stage.keep();
                return Err((
                    "conflict",
                    "A competing file blocked rollback. Check the .velto-relink- staging directory for retained originals.".into(),
                ));
            }
        }
        result
    }
}

impl Session {
    pub(in crate::session) fn relink_package_error(&self) -> Option<String> {
        match (&self.package_error, &self.media_relink.link_error) {
            (Some(other), Some(link)) => Some(format!("{other} {link}")),
            (other, link) => other.clone().or_else(|| link.clone()),
        }
    }

    // Diagnostics never materialize skipped members or open unselected originals.
    pub(in crate::session) fn refresh_relink_diagnostics(&mut self) {
        let check = || -> Outcome<()> {
            if self.managed.is_some()
                && !self
                    .desktop_connection
                    .is_some_and(|id| self.desktop_media_access(id))
            {
                return Err(denied());
            }
            let pool = self.resource_pool()?;
            let Some(manifest) = Manifest::load(self, &pool).map_err(io_error)? else {
                return Ok(());
            };
            for file in &manifest.files {
                let path = links::destination_link(&self.path, file).map_err(io_error)?;
                if !links::matches_link(&path, file).map_err(io_error)?
                    || self
                        .media_dirs
                        .checked_path(&self.path, &file.source)
                        .is_err()
                {
                    return Err(stale());
                }
            }
            Ok(())
        };
        self.media_relink.link_error = check().err().map(|_| {
            "Some package media links are missing or inaccessible. Check the originals and media folders.".into()
        });
    }

    // A fork copies the descriptor, but transient symlinks may not be present.
    // A matching document or a reused revision alone cannot authorize a repair.
    fn can_rebind_repair(&self, repair: &Repair, redo: bool) -> Outcome<()> {
        if self.workspace.is_none()
            || self.package_path.is_none()
            || self.package_path != repair.package
            || self.project()?.id != repair.project_id
            || self.actor_id != repair.actor
            || self.relink_epoch().is_none()
        {
            return Err(stale());
        }
        repair.verify_workspace(self)?;
        self.collection_source()?;
        let pool = self.resource_pool()?;
        pool.verify_dependencies().map_err(io_error)?;
        let manifest = Manifest::load(self, &pool)
            .map_err(io_error)?
            .ok_or_else(stale)?;
        let before = if redo {
            &repair.original
        } else {
            &repair.updated
        };
        if descriptor(&self.path.with_file_name(package::LINKS))? != *before {
            return Err(stale());
        }
        repair.verify_files(self)?;
        for pair in &repair.pairs {
            let (file, present) = if redo {
                (&pair.old, pair.present)
            } else {
                (&pair.new, true)
            };
            let path = links::destination_link(&self.path, file).map_err(io_error)?;
            if manifest.get(&file.path) != Some(file)
                || links::matches_link(&path, file).map_err(io_error)? != present
            {
                return Err(stale());
            }
        }
        Ok(())
    }

    pub(in crate::session) fn rebind_relink_history(&mut self) {
        if self.media_relink.history.is_empty() {
            return;
        }
        let mut keep = BTreeSet::new();
        let mut remove = BTreeSet::new();
        for (stack, redo) in [(&self.undo, false), (&self.redo, true)] {
            let mut next = &self.doc.source;
            for step in stack.iter().rev() {
                if step.source == *next
                    && let Some(repair) = self.media_relink.repair(step)
                {
                    if repair.project == self.path || self.can_rebind_repair(repair, redo).is_ok() {
                        keep.insert(step.id);
                    } else {
                        remove.insert(step.id);
                    }
                }
                next = &step.source;
            }
        }
        for stack in [&mut self.undo, &mut self.redo] {
            stack.retain(|step| {
                !remove.contains(&step.id) || self.media_relink.repair(step).is_none()
            });
        }
        self.media_relink.history.retain(|id, repair| {
            if !keep.contains(id) {
                return false;
            }
            repair.project.clone_from(&self.path);
            true
        });
    }

    fn finish_repair(&mut self) {
        self.doc.revision += 1;
        self.package_dirty |= self.workspace.is_some();
        self.track_transaction(ACTION);
        self.sync_history();
        self.media_relink.history.retain(|id, _| {
            self.undo
                .iter()
                .chain(&self.redo)
                .any(|step| step.id == *id)
        });
        self.refresh_relink_diagnostics();
        self.note_private_edit();
    }

    pub(super) fn publish_relink(
        &mut self,
        preview: &Preview,
        paths: &BTreeMap<String, String>,
    ) -> Outcome<()> {
        let inputs = &preview.inputs;
        let mut updated = inputs.links.clone().ok_or_else(stale)?;
        let mut pairs = Vec::new();
        let mut covered = 0;
        for file in &mut updated.files {
            let rows = inputs.rows.iter().filter(|r| r.path == file.path);
            let Some(target) = rows.clone().find_map(|r| paths.get(&r.id)) else {
                continue;
            };
            let mut present = None;
            for row in rows {
                if paths.get(&row.id) != Some(target) {
                    return Err(invalid(
                        "Choose the same file for every use of a shared link.",
                    ));
                }
                present = row.link_present;
                covered += 1;
            }
            let old = file.clone();
            file.source.clone_from(target);
            pairs.push(Pair {
                old,
                present: present.ok_or_else(stale)?,
                new: file.clone(),
            });
        }
        if covered != paths.len() {
            return Err(invalid(
                "Repair package links separately from loose references.",
            ));
        }
        let mut edit = Edit {
            operation: Operation::RelinkMedia,
            ..Default::default()
        };
        for id in paths.keys().take(4) {
            history::target(&mut edit, &format!("media:{id}"));
        }
        let repair = Repair {
            project: self.path.clone(),
            package: self.package_path.clone(),
            project_id: self.project()?.id.clone(),
            actor: self.actor_id.clone(),
            edit: edit.clone(),
            pairs,
            original: inputs.descriptor.clone().ok_or_else(stale)?,
            updated: updated.encode().map_err(io_error)?,
        };
        repair.install(self, true, Some(preview))?;
        let id = self.doc.revision + 1;
        self.redo.clear();
        self.media.discard_redo();
        self.undo.push(history::Step {
            actor_id: self.actor_id.clone(),
            name: ACTION.into(),
            source: self.doc.source.clone(),
            id,
            edit,
            version_focus: None,
        });
        self.media_relink.history.insert(id, repair);
        self.finish_repair();
        Ok(())
    }

    pub(in crate::session) fn restore_relink_step(&mut self, redo: bool) -> Option<Outcome<Value>> {
        let step = if redo { &self.redo } else { &self.undo }.last()?;
        let repair = self.media_relink.repair(step)?;
        let receipt = Receipt {
            id: step.id,
            redo,
            edit: step.edit.clone(),
        };
        if let Err(e) = repair.install(self, redo, None) {
            return Some(Err(e));
        }
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        history::transfer(from, to, self.doc.source.clone());
        self.finish_repair();
        Some(Ok(
            json!({"revision":self.doc.revision,"status":self.state,"history":receipt}),
        ))
    }
}

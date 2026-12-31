//! A package link is shared by all references to its member, including retained
//! versions. Keep its bytes, fingerprint and member name fixed throughout.
use super::*;
use crate::{
    model::history::{Edit, Operation, Receipt},
    package::links::File,
    package_workspace::regular_member,
    session::{collect::publish, history},
};
use std::io::{Read, Write};

const ACTION: &str = "Relink missing originals";

struct Pair {
    old: File,
    present: bool,
    new: File,
}

pub(super) struct Repair {
    project: PathBuf,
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

    fn install(&self, session: &Session, forward: bool) -> Outcome<()> {
        if self.project != session.path || session.doc.error.is_some() {
            return Err(stale());
        }
        if session.managed.is_some()
            && !session
                .connection
                .is_some_and(|id| session.desktop_media_access(id))
        {
            return Err(denied());
        }
        let (before, after) = if forward {
            (&self.original, &self.updated)
        } else {
            (&self.updated, &self.original)
        };
        let index = session.path.with_file_name(package::LINKS);
        let pool = session.resource_pool()?;
        let bom = session.collection_source()?;
        let manifest = Manifest::load(session, &pool)
            .map_err(io_error)?
            .ok_or_else(stale)?;
        if descriptor(&index)? != *before {
            return Err(stale());
        }
        let stage = tempfile::Builder::new()
            .prefix(".velto-relink-")
            .tempdir_in(session.path.parent().ok_or_else(stale)?)
            .map_err(io_error)?;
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
            if let Some(workspace) = &session.workspace {
                workspace.verify_original().map_err(|_| stale())?;
            }
            pool.verify_dependencies().map_err(io_error)?;
            if session.collection_source()? != bom || descriptor(&index)? != expected {
                return Err(stale());
            }
            Ok(())
        };
        check(before)?;
        let result = (|| {
            for swap in &mut swaps {
                if swap.path == index {
                    check(before)?;
                } else if let Some(Entry::Link(file)) = swap.old.as_ref().or(swap.new.as_ref())
                    && links::destination_link(&session.path, file).map_err(io_error)? != swap.path
                {
                    return Err(stale());
                }
                swap.install()?;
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
            check(after)
        })();
        if result.is_err() {
            let mut restored = true;
            for swap in swaps.iter().rev() {
                restored &= swap.rollback();
            }
            if !restored {
                let _ = stage.keep();
                return Err((
                    "conflict",
                    "A competing file blocked rollback. Check the .velto-relink- staging directory in the project for retained originals.".into(),
                ));
            }
        }
        result
    }
}

impl Session {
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
        self.note_private_edit();
    }

    pub(super) fn publish_relink(
        &mut self,
        inputs: &Inputs,
        paths: &BTreeMap<String, String>,
    ) -> Outcome<()> {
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
            actor: self.actor_id.clone(),
            edit: edit.clone(),
            pairs,
            original: inputs.descriptor.clone().ok_or_else(stale)?,
            updated: updated.encode().map_err(io_error)?,
        };
        repair.install(self, true)?;
        let id = self.doc.revision + 1;
        self.redo.clear();
        self.media.discard_redo();
        self.undo.push(history::Step {
            actor_id: self.actor_id.clone(),
            name: ACTION.into(),
            source: self.doc.source.clone(),
            id,
            edit,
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
        if let Err(e) = repair.install(self, redo) {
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

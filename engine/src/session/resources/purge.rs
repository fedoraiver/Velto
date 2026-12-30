//! A preview holds a short-lived capability and input fingerprints, never
//! client-supplied deletion targets or a second copy of the history.
use super::*;
use crate::{
    model::history::{Edit, Operation},
    session::history::Step,
};
use crate::{
    plugin_state::resources::linked,
    reload,
    resource_pool::purge::{Plan, Recovery, history_ids},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

type DigestBytes = [u8; 32];

#[derive(PartialEq)]
struct Inputs {
    path: PathBuf,
    revision: u64,
    project_id: String,
    source: DigestBytes,
    bom: bool,
    manifest: Option<DigestBytes>,
    recovery: BTreeMap<String, DigestBytes>,
}

pub(in crate::session) struct Preview {
    id: String,
    recursive: bool,
    include_history: bool,
    inputs: Inputs,
}

fn stale() -> (&'static str, String) {
    (
        "conflict",
        "Purge preview is missing or stale. Preview the project again.".into(),
    )
}

fn check_file(path: &Path, expected: &str) -> Outcome<bool> {
    let meta = fs::symlink_metadata(path).map_err(io_error)?;
    if !meta.is_file()
        || linked(&meta)
        || reload::read_text(path, String::new()).as_deref() != Ok(expected)
    {
        return Err(stale());
    }
    Ok(meta.len() == expected.len() as u64 + 3)
}

fn stage(path: &Path, text: &str, bom: bool) -> Outcome<NamedTempFile> {
    let mut file = NamedTempFile::new_in(path.parent().unwrap()).map_err(io_error)?;
    if bom {
        file.write_all(b"\xef\xbb\xbf").map_err(io_error)?;
    }
    file.write_all(text.as_bytes()).map_err(io_error)?;
    file.as_file().sync_all().map_err(io_error)?;
    Ok(file)
}

fn discard(
    stack: &mut Vec<Step>,
    name: &str,
    affected: &BTreeSet<String>,
    current: &str,
    mut gap: bool,
) {
    // The stack has at most 20 entries. Walk from the current document
    // outward so each retained edge can be checked against its new neighbor.
    let len = stack.len();
    for i in (0..len).rev() {
        let adjacent = stack.get(i + 1).map_or(current, |s| s.source.as_str());
        if stack[i].source == adjacent {
            stack.remove(i);
            gap = false;
        } else if affected.contains(&format!("{name}:{}", len - i)) {
            stack.remove(i);
            gap = true;
        } else if gap {
            // A step crossing a discarded state may now cover several edits.
            stack[i].edit = Edit {
                operation: Operation::RestoreSnapshot,
                ..Default::default()
            };
            gap = false;
        }
    }
}

#[test]
fn discarded_neighbor_cannot_reuse_an_inaccurate_edit_label() {
    let mut stack: Vec<_> = ["A", "B", "C", "D"]
        .into_iter()
        .enumerate()
        .map(|(i, text)| Step {
            id: i as u64 + 1,
            source: text.into(),
            edit: Edit {
                operation: Operation::SetTempo,
                ..Edit::default()
            },
            ..Step::default()
        })
        .collect();
    discard(
        &mut stack,
        "undo",
        &BTreeSet::from(["undo:2".into()]),
        "E",
        false,
    );
    assert_eq!(stack.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2, 4]);
    assert_eq!(stack[1].edit.operation, Operation::RestoreSnapshot);
    assert_eq!(stack[2].edit.operation, Operation::SetTempo);
    discard(&mut stack, "undo", &BTreeSet::new(), "D", true);
    assert_eq!(stack.len(), 2);
    assert_eq!(stack[1].source, "B");
}

impl Session {
    // Two manually copied files with the same persisted ID in a directory
    // share a manifest. Do not change it on behalf of just one of them.
    pub(super) fn check_pool_owner(&self, project: &Project) -> Outcome<PathBuf> {
        // The pool belongs to internal source text, never to a sibling package.
        let is_source = |path: &Path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("velto"))
        };
        let path = self.path.canonicalize().map_err(io_error)?;
        if !is_source(&self.path) || !is_source(&path) {
            return Err(invalid("Expected internal project source text."));
        }
        if project.id_persisted {
            for item in fs::read_dir(path.parent().unwrap()).map_err(io_error)? {
                let other = item.map_err(io_error)?.path();
                if other == path || !is_source(&other) {
                    continue;
                }
                let meta = fs::symlink_metadata(&other).map_err(io_error)?;
                if !meta.is_file() || linked(&meta) {
                    return Err(invalid("Cannot establish exclusive project ownership."));
                }
                let text = reload::read_text(&other, String::new()).map_err(invalid)?;
                let header = text
                    .lines()
                    .map(|s| s.split("//").next().unwrap().trim())
                    .find(|s| !s.is_empty())
                    .unwrap_or("");
                if header.split_whitespace().nth(3) == Some(project.id.as_str()) {
                    return Err(invalid(
                        "Another project file shares this resource pool. Use pack_project to create an independent .veltopack.",
                    ));
                }
            }
        }
        Ok(path)
    }

    fn purge_inputs(&self, expected: &str) -> Outcome<(Pool<'_>, Inputs, Recovery)> {
        let project = self.project()?;
        let path = self.check_pool_owner(project)?;
        let pool = self.resource_pool()?;
        pool.verify_dependencies().map_err(pool_error)?;
        let mut recovery = Recovery::new();
        let mut stamps = BTreeMap::new();
        let mut undo = self.undo.len();
        let mut redo = self.redo.len();
        self.visit_recovery_sources(|origin, text| {
            let (p, states) = format::parse_document(text, &self.temporary_id).map_err(invalid)?;
            let mut hash = Sha256::new();
            hash.update(Sha256::digest(text.as_bytes()));
            let label = if origin == self.path {
                // The visitor walks both stacks from oldest to newest.
                let label = if undo != 0 {
                    undo -= 1;
                    format!("undo:{}", undo + 1)
                } else {
                    redo -= 1;
                    format!("redo:{}", redo + 1)
                };
                for id in history_ids(origin, &p, text, &states).map_err(pool_error)? {
                    recovery
                        .entry(id)
                        .or_default()
                        .history
                        .insert(label.clone());
                }
                label
            } else {
                let backup = Pool::open(origin, &p, text, &states).map_err(pool_error)?;
                backup.verify_dependencies().map_err(pool_error)?;
                let info = self.recovery_info(origin, &p)?;
                serde_json::to_writer(&mut hash, &(backup.manifest_stamp(), &info))
                    .map_err(|e| invalid(e.to_string()))?;
                let label = info.as_ref().map(|b| b.id.clone()).unwrap_or_else(|| {
                    format!(
                        "interrupted:{:x}",
                        Sha256::digest(origin.as_os_str().as_encoded_bytes())
                    )
                });
                if info.as_ref().is_none_or(|b| {
                    b.file == self.path
                        || (project.id_persisted && b.id_persisted && b.project_id == project.id)
                }) {
                    for id in backup.backup_ids() {
                        let refs = recovery.entry(id.clone()).or_default();
                        refs.backups.insert(label.clone());
                        refs.interrupted |= info.is_none();
                    }
                }
                label
            };
            stamps.insert(label, hash.finalize().into());
            Ok(())
        })?;
        let inputs = Inputs {
            path,
            revision: self.doc.revision,
            project_id: project.id.clone(),
            source: Sha256::digest(self.doc.source.as_bytes()).into(),
            bom: check_file(&self.path, expected)?,
            manifest: pool.manifest_stamp(),
            recovery: stamps,
        };
        Ok((pool, inputs, recovery))
    }

    pub(in crate::session) fn preview_purge(
        &mut self,
        revision: u64,
        recursive: bool,
        include_history: bool,
    ) -> Outcome<Value> {
        self.purge_preview = None;
        self.check(revision)?;
        let (pool, inputs, recovery) = self.purge_inputs(&self.doc.source)?;
        let plan = pool
            .plan(&self.doc.source, &recovery, recursive, include_history)
            .map_err(pool_error)?;
        format::parse_document(&plan.source, &self.temporary_id).map_err(invalid)?;
        let id = format!("{:032x}", rand::random::<u128>());
        let result = json!({"preview_id":id,"revision":revision,"project_id":inputs.project_id,
            "recursive":recursive,"include_history":include_history,"resources":plan.resources,
            "candidates":plan.candidates,"affected_history":plan.affected_history,
            "reclaimable_bytes":plan.reclaimable_bytes});
        self.purge_preview = Some(Preview {
            id,
            recursive,
            include_history,
            inputs,
        });
        Ok(result)
    }

    fn publish_purge(&self, plan: &mut Plan, inputs: &Inputs) -> Outcome<()> {
        let recheck = |source: &str| {
            let (_, actual, _) = self.purge_inputs(source).map_err(|_| stale())?;
            if actual != *inputs {
                return Err(stale());
            }
            Ok(())
        };
        let original = &self.doc.source;
        let proposed = std::mem::take(&mut plan.source);
        let mut rollback = None;
        if proposed != *original {
            let staged = stage(&self.path, &proposed, inputs.bom)?;
            rollback = Some(stage(&self.path, original, inputs.bom)?);
            reload::replace(
                staged,
                &self.path,
                || {
                    plan.verify().map_err(pool_error)?;
                    recheck(original)
                },
                io_error,
            )?;
        }
        // Publish the manifest last. Roll back our own source replacement
        // on failure, without ever overwriting a concurrent external edit.
        let result = plan.publish(|| {
            recheck(&proposed).map_err(|(_, msg)| io::Error::new(io::ErrorKind::WouldBlock, msg))
        });
        if let Err(error) = result {
            if let Some(file) = rollback {
                reload::replace(
                    file,
                    &self.path,
                    || {
                        if check_file(&self.path, &proposed)? != inputs.bom {
                            return Err(stale());
                        }
                        Ok(())
                    },
                    io_error,
                )?;
            }
            return Err(pool_error(error));
        }
        plan.source = proposed;
        Ok(())
    }

    fn reviewed_purge(&self, preview: &Preview) -> Outcome<(Plan, Inputs)> {
        let (pool, inputs, recovery) = self.purge_inputs(&self.doc.source).map_err(|_| stale())?;
        if inputs != preview.inputs {
            return Err(stale());
        }
        let plan = pool
            .plan(
                &self.doc.source,
                &recovery,
                preview.recursive,
                preview.include_history,
            )
            .map_err(pool_error)?;
        Ok((plan, inputs))
    }

    pub(in crate::session) fn purge(
        &mut self,
        revision: u64,
        preview_id: &str,
        confirm_history: bool,
    ) -> Outcome<Value> {
        self.check(revision)?;
        let preview = self
            .purge_preview
            .as_ref()
            .filter(|p| p.id == preview_id)
            .ok_or_else(stale)?;
        let (mut plan, inputs) = self.reviewed_purge(preview).inspect_err(|_| {
            self.purge_preview = None;
        })?;
        if !plan.affected_history.is_empty() && !confirm_history {
            return Err(invalid(
                "Review affected_history and explicitly set confirm_history to true.",
            ));
        }
        if !plan.candidates.is_empty() {
            let (project, states) =
                format::parse_document(&plan.source, &self.temporary_id).map_err(invalid)?;
            if states != self.plugins.index || project.id != inputs.project_id {
                return Err(invalid(
                    "Purge would change active plugin state or project identity.",
                ));
            }
            if self.workspace.is_some() {
                // With the proposed source and the original manifest, a removed
                // definition still resolves only if the pool retained it. Purge
                // cannot unlink orphaned blobs or rewrite the media link index.
                let retained =
                    Pool::open(&self.path, &project, &plan.source, &states).map_err(pool_error)?;
                if retained.manifest_stamp() != inputs.manifest {
                    return Err(stale());
                }
                if plan
                    .candidates
                    .iter()
                    .any(|id| id.starts_with("media:") || retained.resolve(id, None).is_some())
                {
                    return Err(invalid(
                        "This purge could leave package files or media links unreferenced. Use protect_resource on the retained resources and media, then preview the purge again.",
                    ));
                }
            }
            self.purge_preview = None;
            self.publish_purge(&mut plan, &inputs)?;
            let changed = plan.source != self.doc.source;
            discard(
                &mut self.undo,
                "undo",
                &plan.affected_history,
                &plan.source,
                changed,
            );
            discard(
                &mut self.redo,
                "redo",
                &plan.affected_history,
                &plan.source,
                changed,
            );
            self.sync_history();
            self.doc.revision += 1;
            self.package_dirty |= self.workspace.is_some();
            if plan.source != self.doc.source {
                self.watcher.saved(&plan.source);
                self.doc.source = plan.source;
                self.refresh();
                self.install(project);
            }
            self.note_private_edit();
        } else {
            self.purge_preview = None;
        }
        Ok(
            json!({"project_id":inputs.project_id,"revision":self.doc.revision,
            "preview_id":preview_id,"purged":plan.candidates,
            "affected_history":plan.affected_history,"reclaimed_bytes":plan.reclaimable_bytes}),
        )
    }
}

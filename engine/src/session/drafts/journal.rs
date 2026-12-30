//! Durable workspace state is independent of the number of undo steps retained.
use super::*;
use history::Step;
use sha2::{Digest, Sha256};

// This envelope never contains credentials, private drafts or recovery entries.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    workspace_history_version: u32,
    project_id: String,
    source_digest: [u8; 32],
    revision: u64,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SavedHistory {
    undo: Vec<Step>,
    redo: Vec<Step>,
    pending: versions::Summary,
    dirty: bool,
}

impl Session {
    pub(super) fn workspace_key(&self) -> &str {
        if self.drafts.remote {
            &self.actor_id
        } else {
            "shared"
        }
    }

    pub(super) fn behind(&self) -> bool {
        self.drafts.base.as_ref().is_some_and(|base| {
            let latest = self.shared_document();
            base.revision != latest.revision || base.source != latest.source
        })
    }

    pub(super) fn package_history(
        &self,
        next: &Document,
        stacks: Option<&(Vec<Step>, Vec<Step>)>,
    ) -> Outcome<Option<Vec<u8>>> {
        let policy = &self.drafts.policy;
        if !policy.in_package() || self.drafts.remote || self.drafts.isolated {
            return Ok(None);
        }
        let Some((mut undo, mut redo)) = stacks.cloned() else {
            return Ok(None);
        };
        let project = next.project.as_ref().ok_or_else(conflict)?;
        if !project.id_persisted {
            return Ok(None);
        }
        versions::trim(
            &mut undo,
            &mut redo,
            policy.persisted_steps,
            policy.persisted_bytes,
        );
        if undo.is_empty() && redo.is_empty() {
            return Ok(None);
        }
        let archive = Archive {
            workspace_history_version: 1,
            project_id: project.id.clone(),
            source_digest: Sha256::digest(next.source.as_bytes()).into(),
            revision: self
                .doc
                .revision
                .max(next.revision)
                .checked_add(1)
                .ok_or_else(conflict)?,
            undo,
            redo,
        };
        let mut data =
            serde_json::to_vec(&archive).map_err(|_| invalid("Cannot encode saved history."))?;
        draft_store::protect_history(&mut data, true).map(Some)
    }

    fn restore_package_history(&mut self, current: &Document) -> Outcome<()> {
        let Some(mut blob) = self.head()?.workspace.saved_history().map_err(changed)? else {
            return Ok(());
        };
        let bytes = draft_store::protect_history(&mut blob, false)?;
        let archive: Archive =
            serde_json::from_slice(&bytes).map_err(|_| invalid("Invalid saved history."))?;
        let digest: [u8; 32] = Sha256::digest(current.source.as_bytes()).into();
        if archive.workspace_history_version != 1
            || archive.project_id != current.project.as_ref().ok_or_else(conflict)?.id
            || archive.source_digest != digest
        {
            return Err(conflict());
        }
        let mut seen = std::collections::BTreeSet::new();
        for step in archive.undo.iter().chain(&archive.redo) {
            if step.id == 0 || step.id > archive.revision || !seen.insert(step.id) {
                return Err(conflict());
            }
            self.parse_view(step.source.clone(), step.id)?;
        }
        self.doc.revision = self
            .doc
            .revision
            .max(archive.revision)
            .checked_add(1)
            .ok_or_else(conflict)?;
        self.install_stacks((archive.undo, archive.redo));
        Ok(())
    }

    pub(super) fn load_workspace(&mut self) -> Outcome<()> {
        let current = self.head()?.document.clone();
        let project = current.project.as_ref().ok_or_else(conflict)?;
        if !project.id_persisted {
            return Ok(());
        }
        let Some(data) = self.drafts.policy.location().load(
            self.output_base(),
            &project.id,
            self.workspace_key(),
        )?
        else {
            // A newer local journal always wins. A package from another user
            // remains usable even if this account cannot read its history.
            if !self.drafts.remote
                && self.drafts.policy.in_package()
                && let Err((_, reason)) = self.restore_package_history(&current)
            {
                self.package_error = Some(format!(
                    "Could not restore saved workspace history. {reason}"
                ));
            }
            return Ok(());
        };
        let mut base = self.parse_view(data.base, data.base_revision)?;
        let mut next = self.parse_view(data.source, data.revision)?;
        let mut saved: SavedHistory = if data.history.is_empty() {
            SavedHistory {
                dirty: next.source != base.source || !data.entries.is_empty(),
                ..Default::default()
            }
        } else {
            serde_json::from_slice(&data.history)
                .map_err(|_| invalid("Invalid workspace history."))?
        };
        let mut checkout = self.fork_current()?;
        let same_resources = data.base_resources == checkout.base_resource_digest();
        if current.source == base.source && same_resources {
            // Session counters restart on reopen. Content and resource identity
            // establish equality even when the old counter was higher.
            base.revision = current.revision;
        } else if base.revision == current.revision {
            base.revision = 0;
        }
        let completed = !data.isolated && next.source == current.source && data.entries.is_empty();
        if completed {
            base = current.clone();
            saved.dirty = false;
            saved.pending = Default::default();
        }
        checkout
            .restore_draft(&next.source, &data.entries)
            .map_err(changed)?;
        next.revision = next
            .revision
            .max(current.revision)
            .checked_add(1)
            .ok_or_else(conflict)?;
        for step in saved.undo.iter().chain(&saved.redo) {
            if step.id >= next.revision {
                return Err(conflict());
            }
            self.parse_view(step.source.clone(), step.id)?;
        }
        self.switch_checkout(checkout, next, base, saved.dirty || data.isolated)?;
        self.drafts.isolated = data.isolated || (!data.entries.is_empty() && !same_resources);
        self.drafts.retained = Some(self.doc.revision);
        self.drafts.stored = true;
        self.drafts.pending = saved.pending;
        self.install_stacks((saved.undo, saved.redo));
        Ok(())
    }

    pub(super) fn store_workspace(&mut self, append: bool) -> Outcome<()> {
        let project = self.project()?;
        if !project.id_persisted {
            return Err(invalid(
                "A persistent project ID is required to keep a workspace.",
            ));
        }
        let w = self.workspace.as_ref().ok_or_else(conflict)?;
        let base = self.drafts.base.as_ref().ok_or_else(conflict)?;
        let policy = &self.drafts.policy;
        let mut history = SavedHistory {
            undo: self.undo.clone(),
            redo: self.redo.clone(),
            pending: self.drafts.pending.clone(),
            dirty: self.package_dirty,
        };
        versions::trim(
            &mut history.undo,
            &mut history.redo,
            policy.persisted_steps,
            policy.persisted_bytes,
        );
        let data = draft_store::Stored {
            base: base.source.clone(),
            source: self.doc.source.clone(),
            isolated: self.drafts.isolated,
            base_resources: w.base_resource_digest(),
            base_revision: base.revision,
            revision: self.doc.revision,
            entries: w.draft_entries().map_err(changed)?,
            history: serde_json::to_vec(&history)
                .map_err(|_| invalid("Cannot encode workspace history."))?,
        };
        let location = policy.location();
        if append {
            location.append(self.output_base(), &project.id, self.workspace_key(), &data)?;
        } else {
            location.save(self.output_base(), &project.id, self.workspace_key(), &data)?;
        }
        self.drafts.stored = true;
        Ok(())
    }

    pub(super) fn checkpoint_workspace(&mut self, append: bool) {
        if !self.private_view() || !self.project().is_ok_and(|p| p.id_persisted) {
            return;
        }
        if let Err((_, message)) = self.store_workspace(append) {
            self.drafts.retained = None;
            self.package_error = Some(format!(
                "Workspace recovery could not be updated. Keep the session open. {message}"
            ));
        } else {
            self.drafts.retained = Some(self.doc.revision);
        }
    }

    // Move every undo destination across the same unrelated changes as the
    // working document. An old snapshot must never erase another writer's edit.
    pub(super) fn rebase_stacks(&self, target: &Document) -> Outcome<(Vec<Step>, Vec<Step>)> {
        let rebase = |stack: &[Step]| -> Outcome<Vec<Step>> {
            let mut result = stack.to_vec();
            if target.source != self.doc.source {
                for step in &mut result {
                    let old = self.parse_view(step.source.clone(), step.id)?;
                    step.source = changes::rebase_draft(&self.doc, &old, target)?;
                }
            }
            Ok(result)
        };
        Ok((rebase(&self.undo)?, rebase(&self.redo)?))
    }
    pub(super) fn install_stacks(&mut self, (undo, redo): (Vec<Step>, Vec<Step>)) {
        self.undo = undo;
        self.redo = redo;
        self.trim_history();
        self.sync_history();
    }
}

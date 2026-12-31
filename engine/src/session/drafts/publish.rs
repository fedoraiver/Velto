use super::*;

impl Session {
    pub(in crate::session) fn draft_candidate(&self) -> Outcome<Document> {
        self.require_private_view()?;
        self.check_draft_identity()?;
        self.verify_source()?;
        if self.drafts.isolated {
            return Err(invalid("Save recovered changes as a separate package."));
        }
        let shared = self.shared_document();
        let base = self.drafts.base.as_ref().ok_or_else(conflict)?;
        let source = if base.source == shared.source {
            self.doc.source.clone()
        } else {
            changes::rebase_draft(base, &self.doc, shared)?
        };
        self.parse_view(source, shared.revision)
    }

    pub(in crate::session) fn commit_draft(
        &mut self,
        revision: u64,
        message: Option<&str>,
    ) -> Outcome<Value> {
        self.require_private_view()?;
        self.check(revision)?;
        if self.take.is_some() || self.recordings.is_recording() {
            return Err(("busy", "Finish recording before committing a draft.".into()));
        }
        let candidate = self.draft_candidate()?;
        let head = self.head()?;
        let shared = &head.document;
        self.check_draft_text(&self.actor_id, shared, &candidate, false)?;
        let w = self.workspace.as_ref().ok_or_else(conflict)?;
        let entries = w.draft_entries().map_err(changed)?;
        let base = self.drafts.base.as_ref().ok_or_else(conflict)?;
        let id = &self.project()?.id;
        if !entries.is_empty()
            && !self
                .resource_pool()?
                .text_history_only(w.base_manifest(), &entries)
        {
            let c = self.connection.ok_or_else(denied)?;
            if !self.has_capability(c, "files")
                || !self.actor_lookup(&self.actor_id)?.tracks.is_empty()
            {
                return Err(denied());
            }
        }
        let entries = if w.can_rebase_resources(&head.workspace) && base.source == shared.source {
            entries
        } else {
            crate::resource_pool::rebase_entries(
                w.base_manifest(),
                &entries,
                head.workspace.project(),
                &shared.source,
                &candidate.source,
                id,
            )
            .map_err(changed)?
        };
        let commit = if self.package_dirty || !self.project_id_persisted() {
            self.publish_candidate(candidate, entries, None, message, false)?
        } else {
            head.workspace.verify_original().map_err(changed)?;
            Value::Null
        };
        Ok(
            json!({"revision":self.doc.revision,"shared_revision":self.shared_document().revision,
            "saved":true,"commit":commit,"path":self.package_path,"package":self.package_view(),"draft":self.draft_status()?}),
        )
    }

    pub(in crate::session) fn publish_reviewed_draft(
        &mut self,
        author: &str,
        candidate: &Document,
    ) -> Outcome<()> {
        self.require_private_view()?;
        if self.drafts.isolated {
            return Err(denied());
        }
        let shared = self.shared_document();
        if candidate.revision != shared.revision {
            return Err(conflict());
        }
        self.check_draft_text(author, shared, candidate, true)?;
        self.check_draft_review_text(self.connection.ok_or_else(denied)?, shared, candidate)?;
        // Reconstruct resource history from the frozen review and the current
        // package. Never publish the reviewer's working directory.
        let head = self.head()?;
        let entries = crate::resource_pool::rebase_entries(
            None,
            &Files::new(),
            head.workspace.project(),
            &shared.source,
            &candidate.source,
            &self.project()?.id,
        )
        .map_err(changed)?;
        self.publish_candidate(candidate.clone(), entries, Some(author), None, false)
            .map(drop)
    }

    pub(in crate::session) fn sync_workspace(
        &mut self,
        revision: u64,
        preview: bool,
    ) -> Outcome<Value> {
        self.check(revision)?;
        let mut next = self.draft_candidate()?;
        let shared = self.shared_document().clone();
        let diff = proposals::difference(&self.doc.source, &next.source)?;
        let update = self.behind();
        if update {
            let w = self.workspace.as_ref().ok_or_else(conflict)?;
            let entries = w.draft_entries().map_err(changed)?;
            let entries = if entries.is_empty() {
                entries
            } else {
                crate::resource_pool::rebase_entries(
                    w.base_manifest(),
                    &entries,
                    self.head()?.workspace.project(),
                    &shared.source,
                    &next.source,
                    &self.project()?.id,
                )
                .map_err(changed)?
            };
            let history = self.rebase_stacks(&next)?;
            let mut checkout = self.fork_current()?;
            checkout
                .restore_draft(&next.source, &entries)
                .map_err(changed)?;
            if !preview {
                self.head()?.workspace.verify_original().map_err(changed)?;
                next.revision = revision.checked_add(1).ok_or_else(conflict)?;
                let pending = self.drafts.pending.clone();
                let dirty = next.source != shared.source || !entries.is_empty();
                self.switch_checkout(checkout, next, shared, dirty)?;
                self.install_stacks(history);
                self.drafts.pending = pending;
                self.checkpoint_workspace(false);
            }
        }
        Ok(
            json!({"revision":self.doc.revision,"changed":update,"preview":preview,"diff":diff,"draft":self.draft_status()?}),
        )
    }

    pub(in crate::session) fn restore_version(
        &mut self,
        revision: u64,
        commit: &str,
        preview: bool,
    ) -> Outcome<Value> {
        self.require_private_view()?;
        self.check(revision)?;
        self.verify_source()?;
        if !self.can_manage_versions(true) || self.drafts.isolated {
            return Err(denied());
        }
        if self.package_dirty || self.behind() || self.managed_work_busy().is_some() {
            return Err((
                "busy",
                "Finish edits and synchronize before restoring a snapshot.".into(),
            ));
        }
        let raw = version_git::snapshot(&self.version_repo()?, commit).map_err(changed)?;
        let (source, entries) = self
            .head()?
            .workspace
            .snapshot_delta(&raw)
            .map_err(changed)?;
        let next = self.parse_view(source, self.shared_document().revision)?;
        self.check_draft_text(&self.actor_id, self.shared_document(), &next, false)?;
        let diff = proposals::difference(&self.doc.source, &next.source)?;
        let changed = next.source != self.doc.source || !entries.is_empty();
        let id = if preview || !changed {
            Value::Null
        } else {
            self.publish_candidate(next, entries, None, Some("Restore saved snapshot"), true)?
        };
        Ok(
            json!({"revision":self.doc.revision,"changed":changed,"preview":preview,"diff":diff,"commit":id}),
        )
    }

    fn publish_candidate(
        &mut self,
        mut next: Document,
        entries: Files,
        author: Option<&str>,
        message: Option<&str>,
        restore: bool,
    ) -> Outcome<Value> {
        let personal = author.is_none();
        let head = self.head()?;
        if head.document.revision != next.revision {
            return Err(conflict());
        }
        // Authorization and resource merging above cover the actual edits.
        // The engine may only add the ID already bound to this opening.
        let original = head.document.project.as_ref().ok_or_else(conflict)?;
        let previous_recovery = if !original.id_persisted {
            next = pin::persisted(next, &original.id)?;
            Some(head.workspace.local_recovery_key())
        } else {
            None
        };
        let mut history = if restore {
            let mut undo = self.undo.clone();
            if next.source != self.doc.source {
                undo.push(history::Step {
                    source: self.doc.source.clone(),
                    id: self.doc.revision.checked_add(1).ok_or_else(conflict)?,
                    actor_id: self.actor_id.clone(),
                    name: "Restore saved snapshot".into(),
                    ..Default::default()
                });
            }
            Some((undo, Vec::new()))
        } else if personal || !self.package_dirty && !self.drafts.remote {
            Some(self.rebase_stacks(&next)?)
        } else {
            None
        };
        let project = next.project.as_ref().ok_or_else(conflict)?;
        if !project.id_persisted || project.id != original.id {
            return Err(conflict());
        }
        let archive = self.package_history(&next, history.as_ref())?;
        next.revision = next.revision.checked_add(1).ok_or_else(conflict)?;
        let view_revision = if history.is_some() {
            next.revision
                .max(self.doc.revision.checked_add(1).ok_or_else(conflict)?)
        } else {
            next.revision
        };
        let (before, after) = head
            .workspace
            .preview_publication(
                &head.document.source,
                &next.source,
                &entries,
                archive.as_deref(),
            )
            .map_err(changed)?;
        let pending = self.prepare_version(&before, &after, author, message)?;
        if history.is_some() {
            self.verify_source()?;
        }
        let head = self.drafts.head.as_mut().ok_or_else(denied)?;
        head.workspace
            .publish_draft(
                &head.document.source,
                &next.source,
                &entries,
                archive.as_deref(),
                &after,
            )
            .map_err(changed)?;
        head.previous_recovery = previous_recovery;
        // The outer package is durable. Never return a retryable edit error
        // after this point, including on a failed Git ref compare-and-swap.
        let commit = self.complete_version(pending);
        self.with_published_document(|s| {
            s.reconcile_participants(project);
            s.reconcile_client_contexts(project);
        });
        self.drafts.head.as_mut().unwrap().document = next.clone();
        if let Some(stacks) = history.take() {
            let mut view = next.clone();
            view.revision = view_revision;
            match self
                .fork_current()
                .and_then(|w| self.switch_checkout(w, view, next, false))
            {
                Ok(()) => {
                    self.install_stacks(stacks);
                    self.checkpoint_workspace(false);
                }
                Err((_, e)) => {
                    self.package_error = Some(e);
                }
            }
        }
        Ok(commit)
    }
}

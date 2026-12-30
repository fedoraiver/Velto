use super::*;

impl Session {
    pub(in crate::session) fn draft_candidate(&self) -> Outcome<Document> {
        self.require_private_view()?;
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

    pub(in crate::session) fn commit_draft(&mut self, revision: u64) -> Outcome<Value> {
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
        if self.package_dirty || !entries.is_empty() {
            self.publish_candidate(candidate, entries, true)?;
        } else {
            head.workspace.verify_original().map_err(changed)?;
        }
        Ok(
            json!({"revision":self.doc.revision,"shared_revision":self.shared_document().revision,
            "saved":true,"path":self.package_path,"package":self.package_view(),"draft":self.draft_status()?}),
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
        self.publish_candidate(candidate.clone(), entries, false)
    }

    fn publish_candidate(
        &mut self,
        mut next: Document,
        entries: Files,
        personal: bool,
    ) -> Outcome<()> {
        let project = next.project.as_ref().ok_or_else(conflict)?;
        let head = self.drafts.head.as_mut().ok_or_else(denied)?;
        if head.document.revision != next.revision {
            return Err(conflict());
        }
        next.revision = next.revision.checked_add(1).ok_or_else(conflict)?;
        head.workspace
            .publish_draft(&head.document.source, &next.source, &entries)
            .map_err(changed)?;
        // From here the package really has advanced. A failure to open another
        // checkout must not turn a durable publication into a retryable error.
        self.with_published_document(|s| {
            s.reconcile_participants(project);
            s.reconcile_client_contexts(project);
        });
        self.drafts.head.as_mut().unwrap().document = next.clone();
        if personal {
            self.package_dirty = false;
            self.drafts.retained = None;
            self.undo.clear();
            self.redo.clear();
            self.changes = Default::default();
            self.sync_history();
            if project.id_persisted
                && draft_store::remove(self.output_base(), &project.id, &self.actor_id).is_err()
            {
                self.package_error = Some(
                    "The package was committed. A previously kept draft could not be removed."
                        .into(),
                );
            } else {
                self.drafts.stored = false;
            }
        }
        if !self.package_dirty {
            let mut view = next.clone();
            view.revision = view.revision.max(self.doc.revision.saturating_add(1));
            if let Err((_, e)) = self
                .fork_current()
                .and_then(|w| self.switch_checkout(w, view, next, false))
            {
                self.package_error = Some(e);
            }
        }
        Ok(())
    }
}

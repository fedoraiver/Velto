//! Authorize the net changes against the current shared project, including
//! dependencies that may have gained new users since the draft was started.
use super::*;

#[path = "drafts/source.rs"]
mod source;

impl Participant {
    pub(super) fn check_draft_command(&self, doc: &Document, command: &Command) -> Outcome<()> {
        use Command::*;
        let grant = &self.grant;
        require(grant.role != "revoked")?;
        match command {
            DraftStatus {}
            | SharedSnapshot {}
            | KeepDraft { .. }
            | DiscardDraft { .. }
            | WithdrawDraftProposal { .. }
            | ListTransactions {}
            | ListCommits {} => Ok(()),
            SyncWorkspace { .. } => require(grant.has("edit")),
            RevertTransaction { .. } | RevertCommit { .. } => grant.may_restore(),
            SetSnapshotTag { .. } => require(grant.global() && grant.has("manage")),
            RestoreSnapshot { .. } => require(
                grant.global()
                    && grant.has("manage")
                    && grant.has("save")
                    && grant.has("edit")
                    && grant.has("files")
                    && grant.has("plugins")
                    && grant.has("structure"),
            ),
            SavePackage { .. } => grant.may_publish(false),
            SubmitDraft { .. } | UpdateDraftProposal { .. } => grant.may_publish(true),
            Undo { .. } | Redo { .. } => grant.may_restore(),
            UndoChange { actor, .. } => {
                require(actor.as_deref().is_none_or(|id| id == self.actor_id))?;
                grant.may_restore()
            }
            _ => self.check(doc, command),
        }
    }
}

impl Grant {
    fn may_publish(&self, proposal: bool) -> Outcome<()> {
        require(if proposal {
            self.has("propose")
        } else {
            self.role != "contributor" && self.has("edit") && self.has("save")
        })
    }

    pub(super) fn may_restore(&self) -> Outcome<()> {
        require(self.has("edit") && self.has("undo"))
    }

    // The private view may predate tracks included in the current grant.
    // Validate the stored scope against the latest shared base.
    pub(super) fn draft_author(
        before: &Project,
        identity: &actors::Identity,
        proposal: bool,
    ) -> Outcome<Self> {
        let grant = Self::for_project(
            Some(before),
            &identity.role,
            &identity.tracks,
            identity.capabilities.as_deref(),
        )?;
        grant.may_publish(proposal)?;
        Ok(grant)
    }
}

fn valid_project(doc: &Document) -> Outcome<&Project> {
    doc.project
        .as_ref()
        .filter(|_| doc.error.is_none())
        .ok_or_else(denied)
}

impl Session {
    fn draft_author_scope(
        &self,
        actor_id: &str,
        before: &Project,
        after: &Project,
        proposal: bool,
    ) -> Outcome<Grant> {
        require(
            !self.participants.reconciliation_failed && valid_project(&self.doc)?.id == before.id,
        )?;
        // The author may be offline. Never inherit the reviewer's authority
        // or reuse the capabilities captured when the proposal was submitted.
        let identity = self.actor_lookup(actor_id)?;
        let grant = Grant::draft_author(before, &identity, proposal)?;
        grant.check_delta(before, after)?;
        Ok(grant)
    }

    pub(in crate::session) fn check_draft_scope(
        &self,
        actor_id: &str,
        before: &Project,
        after: &Project,
        proposal: bool,
    ) -> Outcome<()> {
        self.draft_author_scope(actor_id, before, after, proposal)
            .map(drop)
    }

    pub(in crate::session) fn check_draft_text(
        &self,
        actor_id: &str,
        before: &Document,
        after: &Document,
        proposal: bool,
    ) -> Outcome<()> {
        let (a, b) = (valid_project(before)?, valid_project(after)?);
        if before.source == after.source {
            return self.check_draft_scope(actor_id, a, b, proposal);
        }
        self.draft_author_scope(actor_id, a, b, proposal)?
            .delta_scope()
            .check_source_rows(a, &before.source, b, &after.source)
    }

    pub(in crate::session) fn check_reverse_text(&self, next: &Document) -> Outcome<()> {
        let c = self.connection.ok_or_else(denied)?;
        let grant = &self.participant(c).ok_or_else(denied)?.grant;
        let (before, after) = (valid_project(&self.doc)?, valid_project(next)?);
        self.check_draft_history(c, before, after)?;
        grant
            .delta_scope()
            .check_source_rows(before, &self.doc.source, after, &next.source)
    }
    fn draft_reviewer(&self, connection: u64) -> Outcome<DeltaScope<'_>> {
        let grant = &self.participant(connection).ok_or_else(denied)?.grant;
        grant.project(&self.doc)?;
        grant.review_scope()
    }

    pub(in crate::session) fn check_draft_review(
        &self,
        connection: u64,
        before: &Project,
        after: &Project,
    ) -> Outcome<()> {
        self.draft_reviewer(connection)?.check_delta(before, after)
    }

    pub(in crate::session) fn check_draft_review_text(
        &self,
        connection: u64,
        before: &Document,
        after: &Document,
    ) -> Outcome<()> {
        let (a, b) = (valid_project(before)?, valid_project(after)?);
        if before.source == after.source {
            return self.check_draft_review(connection, a, b);
        }
        let scope = self.draft_reviewer(connection)?;
        scope.check_delta(a, b)?;
        scope.check_source_rows(a, &before.source, b, &after.source)
    }

    pub(in crate::session) fn check_draft_history(
        &self,
        connection: u64,
        before: &Project,
        after: &Project,
    ) -> Outcome<()> {
        let grant = &self.participant(connection).ok_or_else(denied)?.grant;
        grant.may_restore()?;
        grant.project(&self.doc)?;
        grant.check_delta(before, after)
    }
}

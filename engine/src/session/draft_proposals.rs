//! Submitted drafts live only in the session. Keep the exact reviewed text
//! separate from both the author's working copy and the transaction inbox.
use super::proposals::difference;
use super::{Document, Outcome, Project, Session, Value, conflict, format, invalid, json};

#[cfg(test)]
#[path = "draft_proposals/tests.rs"]
mod tests;

const MAX_REVIEWS: usize = 32;
const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Reviews {
    pending: Vec<Review>,
}

// Retaining parsed projects would multiply the cost of repeated patterns.
// Boxed text has no spare capacity and can be charged to a single byte limit.
struct Review {
    id: String,
    open_id: String,
    project_id: String,
    actor: String,
    title: String,
    shared_revision: u64,
    ticket: u128,
    original: Box<str>,
    candidate: Box<str>,
    diff: Box<str>,
}

fn denied() -> (&'static str, String) {
    ("denied", "Participant permission denied.".into())
}

fn check_request(title: &str, has_resources: bool) -> Outcome<()> {
    if title.trim().is_empty() || title.len() > 256 || title.chars().any(char::is_control) {
        return Err(invalid(
            "Use a single-line proposal title of 1 to 256 UTF-8 bytes.",
        ));
    }
    if has_resources {
        return Err(invalid(
            "A draft proposal cannot include private resources.",
        ));
    }
    Ok(())
}

fn project(doc: &Document) -> Outcome<&Project> {
    doc.project
        .as_ref()
        .filter(|_| doc.error.is_none())
        .ok_or_else(conflict)
}

fn check_text(before: &Document, after: &Document) -> Outcome<()> {
    let (a, b) = (project(before)?, project(after)?);
    if a.id != b.id || before.revision != after.revision {
        return Err(conflict());
    }
    if before.source == after.source {
        return Err(invalid("The draft would not change the shared project."));
    }
    // Source offsets may shift when an unrelated line is inserted.
    if a.media.len() != b.media.len()
        || a.media.iter().zip(&b.media).any(|(old, new)| {
            old.id != new.id
                || old.path != new.path
                || old.duration_seconds != new.duration_seconds
                || old.sample_rate != new.sample_rate
                || old.frames != new.frames
        })
    {
        return Err(invalid("A draft proposal cannot change media references."));
    }
    Ok(())
}

impl Reviews {
    fn insert(&mut self, entry: Review) -> Outcome<()> {
        if self.pending.len() >= MAX_REVIEWS
            || self.pending.iter().map(Review::bytes).sum::<usize>() + entry.bytes() > MAX_BYTES
        {
            return Err(invalid(
                "Resolve pending draft proposals before adding more (limit 32 or 16 MiB).",
            ));
        }
        self.pending.push(entry);
        Ok(())
    }

    fn lookup(&self, id: &str, open_id: &str, shared: &Document) -> Outcome<&Review> {
        self.pending
            .iter()
            .find(|entry| entry.id == id && entry.belongs_to(open_id, shared))
            .ok_or_else(|| {
                (
                    "conflict",
                    "Unknown or already resolved draft proposal.".into(),
                )
            })
    }

    fn finish(&mut self, id: &str, publication: Outcome<()>) -> Outcome<()> {
        publication?;
        self.pending.retain(|entry| entry.id != id);
        Ok(())
    }
}

impl Review {
    fn new(
        open_id: &str,
        actor: &str,
        title: &str,
        shared: &Document,
        candidate: &Document,
    ) -> Outcome<Self> {
        check_text(shared, candidate)?;
        Ok(Self {
            id: format!("draft-{:032x}", rand::random::<u128>()),
            open_id: open_id.into(),
            project_id: project(shared)?.id.clone(),
            actor: actor.into(),
            title: title.into(),
            shared_revision: shared.revision,
            ticket: rand::random(),
            diff: difference(&shared.source, &candidate.source)?.into_boxed_str(),
            original: shared.source.as_str().into(),
            candidate: candidate.source.as_str().into(),
        })
    }

    fn bytes(&self) -> usize {
        self.id.len()
            + self.open_id.len()
            + self.project_id.len()
            + self.actor.len()
            + self.title.len()
            + self.original.len()
            + self.candidate.len()
            + self.diff.len()
    }

    fn belongs_to(&self, open_id: &str, shared: &Document) -> bool {
        self.open_id == open_id
            && shared
                .project
                .as_ref()
                .is_some_and(|p| p.id == self.project_id)
    }

    fn current(&self, shared: &Document) -> bool {
        shared.error.is_none()
            && shared.revision == self.shared_revision
            && shared.source == self.original.as_ref()
    }

    fn document(&self, file: &str, source: &str) -> Outcome<Document> {
        let project = format::parse_with_id(source, &self.open_id).map_err(|_| conflict())?;
        if project.id != self.project_id {
            return Err(conflict());
        }
        Ok(Document {
            file: file.into(),
            revision: self.shared_revision,
            source: source.into(),
            project: Some(project),
            error: None,
        })
    }

    fn reviewed_candidate(
        &self,
        shared: &Document,
        check_review: impl FnOnce(&Document, &Document) -> Outcome<()>,
    ) -> Outcome<Document> {
        // A stale proposal can still be rejected. Check the reviewer's current
        // grant against the submitted delta, never against intervening edits.
        let original;
        let before = if self.current(shared) {
            shared
        } else {
            original = self.document(&shared.file, &self.original)?;
            &original
        };
        let after = self.document(&shared.file, &self.candidate)?;
        // An out-of-scope caller must not get diagnostics about the draft.
        check_review(before, &after).map_err(|_| denied())?;
        Ok(after)
    }

    fn check_acceptance(
        &self,
        shared: &Document,
        after: &Document,
        check_author: impl FnOnce(&str, &Document, &Document) -> Outcome<()>,
    ) -> Outcome<()> {
        if !self.current(shared) || after.source != self.candidate.as_ref() {
            return Err(conflict());
        }
        check_text(shared, after)?;
        check_author(&self.actor, shared, after)?;
        if difference(&shared.source, &after.source)? != self.diff.as_ref() {
            return Err(conflict());
        }
        Ok(())
    }

    fn summary(
        &self,
        actor: &str,
        revision: u64,
        shared: &Document,
        can_reject: bool,
        author_allowed: bool,
    ) -> Option<Value> {
        if !can_reject && actor != self.actor {
            return None;
        }
        let stale = !self.current(shared);
        Some(json!({
            "kind":"draft", "proposal_id":self.id, "actor":self.actor, "title":self.title,
            "project_id":self.project_id, "revision":revision, "shared_revision":self.shared_revision,
            "preview":true, "changed":true, "count":0, "edits":[], "diff":self.diff,
            "stale":stale, "can_reject":can_reject, "can_accept":can_reject && !stale && author_allowed
        }))
    }
}

impl Session {
    fn draft_proposal_connection(&self) -> Outcome<u64> {
        self.connection
            .filter(|&id| self.participant_actor(id) == Some(self.actor_id.as_str()))
            .ok_or_else(denied)
    }

    pub(super) fn submit_draft(&mut self, revision: u64, title: &str) -> Outcome<Value> {
        let connection = self.draft_proposal_connection()?;
        self.check(revision)?;
        let workspace = self.workspace.as_ref().ok_or_else(conflict)?;
        let entries = workspace.draft_entries().map_err(invalid)?;
        check_request(
            title,
            !self
                .resource_pool()?
                .text_history_only(workspace.base_manifest(), &entries),
        )?;
        project(&self.doc)?;
        let candidate = self.draft_candidate()?;
        let shared = self.shared_document();
        self.check_draft_text(&self.actor_id, shared, &candidate, true)?;
        let mut entry = Review::new(
            &self.temporary_id,
            &self.actor_id,
            title,
            shared,
            &candidate,
        )?;
        let can_reject = self.has_capability(connection, "review")
            && self
                .check_draft_review_text(connection, shared, &candidate)
                .is_ok();
        let summary = entry
            .summary(&self.actor_id, revision, shared, can_reject, true)
            .ok_or_else(denied)?;
        if let Some(ticket) = self.drafts.submission {
            entry.ticket = ticket
        }
        let ticket = entry.ticket;
        self.draft_reviews.insert(entry)?;
        self.drafts.submission = Some(ticket);
        Ok(summary)
    }

    pub(super) fn append_draft_proposals(&self, list: &mut Value) {
        let (Ok(connection), Some(rows)) = (
            self.draft_proposal_connection(),
            list.get_mut("proposals").and_then(Value::as_array_mut),
        ) else {
            return;
        };
        let shared = self.shared_document();
        let reviewer = self.has_capability(connection, "review");
        for entry in &self.draft_reviews.pending {
            if !entry.belongs_to(&self.temporary_id, shared)
                || (!reviewer && entry.actor != self.actor_id)
            {
                continue;
            }
            let reviewed = reviewer
                .then(|| {
                    entry.reviewed_candidate(shared, |a, b| {
                        self.check_draft_review_text(connection, a, b)
                    })
                })
                .and_then(Result::ok);
            let can_accept = reviewed.as_ref().is_some_and(|after| {
                entry
                    .check_acceptance(shared, after, |actor, a, b| {
                        self.check_draft_text(actor, a, b, true)
                    })
                    .is_ok()
            });
            if let Some(row) = entry.summary(
                &self.actor_id,
                self.doc.revision,
                shared,
                reviewed.is_some(),
                can_accept,
            ) {
                rows.push(row);
            }
        }
    }

    pub(super) fn resolve_draft_proposal(
        &mut self,
        revision: u64,
        proposal_id: &str,
        accept: bool,
    ) -> Outcome<Value> {
        let connection = self.draft_proposal_connection()?;
        if !self.has_capability(connection, "review") {
            return Err(denied());
        }
        self.check(revision)?;
        let shared = self.shared_document();
        let entry = self
            .draft_reviews
            .lookup(proposal_id, &self.temporary_id, shared)?;
        let candidate = entry.reviewed_candidate(shared, |a, b| {
            self.check_draft_review_text(connection, a, b)
        })?;
        let publication = if accept {
            entry.check_acceptance(shared, &candidate, |actor, a, b| {
                self.check_draft_text(actor, a, b, true)
            })?;
            let actor = entry.actor.clone();
            let ticket = entry.ticket;
            self.publish_reviewed_draft(&actor, &candidate)
                .map(|()| self.note_approval(actor, ticket))
        } else {
            Ok(())
        };
        self.draft_reviews.finish(proposal_id, publication)?;
        Ok(json!({
            "revision":self.doc.revision, "shared_revision":self.shared_document().revision,
            "proposal_id":proposal_id, "accepted":accept, "changed":accept
        }))
    }
}

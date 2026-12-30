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
    previous: Vec<Snapshot>,
    latest: Snapshot,
}

struct Snapshot {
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
    fn check_capacity(&self, bytes: usize, new_proposal: bool) -> Outcome<()> {
        if (new_proposal && self.pending.len() >= MAX_REVIEWS)
            || self.pending.iter().map(Review::bytes).sum::<usize>() + bytes > MAX_BYTES
        {
            return Err(invalid(
                "Resolve pending draft proposals before adding more (limit 32 or 16 MiB).",
            ));
        }
        Ok(())
    }

    fn insert(&mut self, entry: Review) -> Outcome<usize> {
        self.check_capacity(entry.bytes(), true)?;
        let index = self.pending.len();
        self.pending.push(entry);
        Ok(index)
    }

    fn update(&mut self, index: usize, next: Snapshot) -> Outcome<()> {
        self.check_capacity(next.bytes(), false)?;
        let entry = &mut self.pending[index];
        let previous = std::mem::replace(&mut entry.latest, next);
        entry.previous.push(previous);
        Ok(())
    }

    fn lookup(&self, id: &str, open_id: &str, shared: &Document) -> Outcome<usize> {
        self.pending
            .iter()
            .position(|entry| entry.id == id && entry.belongs_to(open_id, shared))
            .ok_or_else(|| {
                (
                    "conflict",
                    "Unknown or no longer pending draft proposal.".into(),
                )
            })
    }

    fn author_index(
        &self,
        id: &str,
        open_id: &str,
        shared: &Document,
        actor: &str,
        version: u64,
    ) -> Outcome<usize> {
        let index = self.lookup(id, open_id, shared)?;
        let entry = &self.pending[index];
        if entry.actor != actor {
            return Err(denied());
        }
        entry.check_version(Some(version))?;
        Ok(index)
    }

    fn finish(&mut self, id: &str, publication: Outcome<()>) -> Outcome<()> {
        publication?;
        self.pending.retain(|entry| entry.id != id);
        Ok(())
    }

    fn withdraw(&mut self, index: usize, revision: u64, shared_revision: u64) -> Value {
        let entry = self.pending.remove(index);
        json!({
            "revision":revision, "shared_revision":shared_revision,
            "proposal_id":entry.id, "version":entry.version(), "versions":entry.records(|_| true),
            "withdrawn":true, "changed":false
        })
    }
}

impl Snapshot {
    fn new(title: &str, shared: &Document, candidate: &Document) -> Outcome<Self> {
        check_text(shared, candidate)?;
        Ok(Self {
            title: title.into(),
            shared_revision: shared.revision,
            ticket: rand::random(),
            diff: difference(&shared.source, &candidate.source)?.into_boxed_str(),
            original: shared.source.as_str().into(),
            candidate: candidate.source.as_str().into(),
        })
    }

    fn bytes(&self) -> usize {
        self.title.len() + self.original.len() + self.candidate.len() + self.diff.len()
    }

    fn current(&self, shared: &Document) -> bool {
        shared.error.is_none()
            && shared.revision == self.shared_revision
            && shared.source == self.original.as_ref()
    }

    fn record(&self, version: u64) -> Value {
        json!({
            "version":version, "title":self.title,
            "shared_revision":self.shared_revision, "diff":self.diff
        })
    }
}

impl Review {
    fn new(open_id: &str, actor: &str, project_id: &str, latest: Snapshot) -> Self {
        Self {
            id: format!("draft-{:032x}", rand::random::<u128>()),
            open_id: open_id.into(),
            project_id: project_id.into(),
            actor: actor.into(),
            previous: Vec::new(),
            latest,
        }
    }

    fn bytes(&self) -> usize {
        self.id.len()
            + self.open_id.len()
            + self.project_id.len()
            + self.actor.len()
            + self.latest.bytes()
            + self.previous.iter().map(Snapshot::bytes).sum::<usize>()
    }

    fn belongs_to(&self, open_id: &str, shared: &Document) -> bool {
        self.open_id == open_id
            && shared
                .project
                .as_ref()
                .is_some_and(|p| p.id == self.project_id)
    }

    fn version(&self) -> u64 {
        self.previous.len() as u64 + 1
    }

    fn check_version(&self, version: Option<u64>) -> Outcome<()> {
        // Legacy clients can only have reviewed an unmodified proposal.
        if version.unwrap_or(1) != self.version() {
            return Err((
                "conflict",
                "Draft proposal changed. Review the latest version and retry.".into(),
            ));
        }
        Ok(())
    }

    fn document(&self, file: &str, revision: u64, source: &str) -> Outcome<Document> {
        let project = format::parse_with_id(source, &self.open_id).map_err(|_| conflict())?;
        if project.id != self.project_id {
            return Err(conflict());
        }
        Ok(Document {
            file: file.into(),
            revision,
            source: source.into(),
            project: Some(project),
            error: None,
        })
    }

    fn reviewed_candidate(
        &self,
        snapshot: &Snapshot,
        shared: &Document,
        check_review: impl FnOnce(&Document, &Document) -> Outcome<()>,
    ) -> Outcome<Document> {
        // A stale proposal can still be rejected. Check the reviewer's current
        // grant against the submitted delta, never against intervening edits.
        let original;
        let before = if snapshot.current(shared) {
            shared
        } else {
            original = self.document(&shared.file, snapshot.shared_revision, &snapshot.original)?;
            &original
        };
        let after = self.document(&shared.file, snapshot.shared_revision, &snapshot.candidate)?;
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
        if !self.latest.current(shared) || after.source != self.latest.candidate.as_ref() {
            return Err(conflict());
        }
        check_text(shared, after)?;
        check_author(&self.actor, shared, after)?;
        if difference(&shared.source, &after.source)? != self.latest.diff.as_ref() {
            return Err(conflict());
        }
        Ok(())
    }

    fn candidate_for_resolution(
        &self,
        shared: &Document,
        version: Option<u64>,
        accept: bool,
        check_review: impl FnOnce(&Document, &Document) -> Outcome<()>,
        check_author: impl FnOnce(&str, &Document, &Document) -> Outcome<()>,
    ) -> Outcome<Option<Document>> {
        let after = self.reviewed_candidate(&self.latest, shared, check_review)?;
        self.check_version(version)?;
        if !accept {
            return Ok(None);
        }
        self.check_acceptance(shared, &after, check_author)?;
        Ok(Some(after))
    }

    fn records(&self, mut visible: impl FnMut(&Snapshot) -> bool) -> Value {
        let mut records = Vec::new();
        for (index, snapshot) in self.previous.iter().enumerate() {
            if visible(snapshot) {
                records.push(snapshot.record(index as u64 + 1));
            }
        }
        records.push(self.latest.record(self.version()));
        Value::Array(records)
    }

    // The caller has authorized the latest snapshot. A previous version may
    // touch different tracks, even when it has the same shared revision.
    fn versions(
        &self,
        actor: &str,
        shared: &Document,
        mut check_review: impl FnMut(&Document, &Document) -> Outcome<()>,
    ) -> Value {
        self.records(|snapshot| {
            actor == self.actor
                || self
                    .reviewed_candidate(snapshot, shared, &mut check_review)
                    .is_ok()
        })
    }

    fn summary(
        &self,
        actor: &str,
        revision: u64,
        shared: &Document,
        can_reject: bool,
        author_allowed: bool,
        check_review: impl FnMut(&Document, &Document) -> Outcome<()>,
    ) -> Option<Value> {
        if !can_reject && actor != self.actor {
            return None;
        }
        let stale = !self.latest.current(shared);
        Some(json!({
            "kind":"draft", "proposal_id":self.id, "actor":self.actor, "title":self.latest.title,
            "version":self.version(), "versions":self.versions(actor, shared, check_review),
            "project_id":self.project_id, "revision":revision, "shared_revision":self.latest.shared_revision,
            "preview":true, "changed":true, "count":0, "edits":[], "diff":self.latest.diff,
            "stale":stale, "can_reject":can_reject, "can_accept":can_reject && !stale && author_allowed
        }))
    }
}

impl Session {
    fn draft_proposal_connection(&self) -> Outcome<u64> {
        self.require_private_view()?;
        self.connection.ok_or_else(denied)
    }

    fn own_draft_proposal(&self, proposal_id: &str, version: u64) -> Outcome<usize> {
        self.draft_reviews.author_index(
            proposal_id,
            &self.temporary_id,
            self.shared_document(),
            &self.actor_id,
            version,
        )
    }

    pub(super) fn submit_draft(&mut self, revision: u64, title: &str) -> Outcome<Value> {
        self.submit_draft_version(revision, title, None)
    }

    pub(super) fn update_draft_proposal(
        &mut self,
        revision: u64,
        proposal_id: &str,
        version: u64,
        title: &str,
    ) -> Outcome<Value> {
        self.submit_draft_version(revision, title, Some((proposal_id, version)))
    }

    fn submit_draft_version(
        &mut self,
        revision: u64,
        title: &str,
        update: Option<(&str, u64)>,
    ) -> Outcome<Value> {
        let connection = self.draft_proposal_connection()?;
        self.check(revision)?;
        let target = update
            .map(|(id, version)| self.own_draft_proposal(id, version))
            .transpose()?;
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
        let mut snapshot = Snapshot::new(title, shared, &candidate)?;
        let can_reject = self.has_capability(connection, "review")
            && self
                .check_draft_review_text(connection, shared, &candidate)
                .is_ok();
        if let Some(ticket) = self.drafts.submission {
            snapshot.ticket = ticket;
        }
        let ticket = snapshot.ticket;
        let index = if let Some(index) = target {
            self.draft_reviews.update(index, snapshot)?;
            index
        } else {
            let entry = Review::new(
                &self.temporary_id,
                &self.actor_id,
                &project(shared)?.id,
                snapshot,
            );
            self.draft_reviews.insert(entry)?
        };
        self.drafts.submission = Some(ticket);
        self.draft_reviews.pending[index]
            .summary(
                &self.actor_id,
                revision,
                self.shared_document(),
                can_reject,
                true,
                |a, b| self.check_draft_review_text(connection, a, b),
            )
            .ok_or_else(denied)
    }

    pub(super) fn withdraw_draft_proposal(
        &mut self,
        revision: u64,
        proposal_id: &str,
        version: u64,
    ) -> Outcome<Value> {
        self.require_private_view()?;
        self.check(revision)?;
        let index = self.own_draft_proposal(proposal_id, version)?;
        let shared_revision = self.shared_document().revision;
        // Another proposal can still reference this draft's submission ticket.
        Ok(self
            .draft_reviews
            .withdraw(index, revision, shared_revision))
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
                    entry.reviewed_candidate(&entry.latest, shared, |a, b| {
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
                |a, b| self.check_draft_review_text(connection, a, b),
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
        version: Option<u64>,
    ) -> Outcome<Value> {
        let connection = self.draft_proposal_connection()?;
        if !self.has_capability(connection, "review") {
            return Err(denied());
        }
        self.check(revision)?;
        let shared = self.shared_document();
        let index = self
            .draft_reviews
            .lookup(proposal_id, &self.temporary_id, shared)?;
        let entry = &self.draft_reviews.pending[index];
        let candidate = entry.candidate_for_resolution(
            shared,
            version,
            accept,
            |a, b| self.check_draft_review_text(connection, a, b),
            |actor, a, b| self.check_draft_text(actor, a, b, true),
        )?;
        let version = entry.version();
        let versions = entry.versions(&self.actor_id, shared, |a, b| {
            self.check_draft_review_text(connection, a, b)
        });
        let publication = if let Some(candidate) = candidate {
            let actor = entry.actor.clone();
            let ticket = entry.latest.ticket;
            self.publish_reviewed_draft(&actor, &candidate)
                .map(|()| self.note_approval(actor, ticket))
        } else {
            Ok(())
        };
        self.draft_reviews.finish(proposal_id, publication)?;
        Ok(json!({
            "revision":self.doc.revision, "shared_revision":self.shared_document().revision,
            "proposal_id":proposal_id, "version":version, "versions":versions,
            "accepted":accept, "changed":accept
        }))
    }
}

//! Persist the review text, never the authority to apply it. Only proposals
//! issued by this live session can be accepted, even after a file is restored.
use super::{Document, Outcome, Session, conflict, format, invalid, io_error, templates};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::Path};

#[path = "proposals/store.rs"]
mod store;
use store::Inbox;

#[cfg(test)]
#[path = "proposals/tests.rs"]
mod tests;

const MAX_PROPOSALS: usize = 32;
const MAX_EDITS: usize = 128;
const MAX_EDIT_BYTES: usize = 128 * 1024;
const MAX_DIFF_BYTES: usize = 256 * 1024;

// A receipt is the digest of one complete, immutable JSON line, including
// the nonce. Evict removed records so replaying a rejected file cannot work.
pub(super) type Receipts = BTreeSet<String>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    owner: String,
    nonce: String,
    project_id: String,
    revision: u64,
    original: String,
    candidate: String,
    // Stable author ID, never a display name or a credential.
    actor: String,
    title: String,
    edits: Vec<Value>,
    diff: String,
}

fn digest(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn check_request(title: &str, actor: &str, edits: &[Value]) -> Outcome<()> {
    if title.trim().is_empty() || title.len() > 256 || title.chars().any(char::is_control) {
        return Err(invalid(
            "Use a single-line proposal title of 1 to 256 UTF-8 bytes.",
        ));
    }
    if actor.is_empty() || actor.len() > 128 || actor.chars().any(char::is_control) {
        return Err(invalid("Invalid proposal actor."));
    }
    if !(1..=MAX_EDITS).contains(&edits.len())
        || serde_json::to_vec(edits).map_err(invalid_record)?.len() > MAX_EDIT_BYTES
    {
        return Err(invalid("Use 1 to 128 edits totaling at most 128 KiB."));
    }
    Ok(())
}

fn invalid_record(_: serde_json::Error) -> (&'static str, String) {
    invalid("Invalid proposal data.")
}

// One complete hunk, in linear time. Never truncate a review or silently
// omit changes between the first and last modified lines.
pub(super) fn difference(before: &str, after: &str) -> Outcome<String> {
    let (mut offset, mut first) = (0, 1);
    for (a, b) in before
        .split_inclusive('\n')
        .zip(after.split_inclusive('\n'))
    {
        if a != b {
            break;
        }
        offset += a.len();
        first += 1;
    }
    let (mut old, mut new) = (&before[offset..], &after[offset..]);
    let suffix: usize = old
        .split_inclusive('\n')
        .rev()
        .zip(new.split_inclusive('\n').rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len())
        .sum();
    old = &old[..old.len() - suffix];
    new = &new[..new.len() - suffix];
    let removed = old.lines().count();
    let added = new.lines().count();
    let start = |count| if count == 0 { first - 1 } else { first };
    let mut diff = format!(
        "@@ -{},{removed} +{},{added} @@\n",
        start(removed),
        start(added)
    );
    for (prefix, text) in [('-', old), ('+', new)] {
        for line in text.split_inclusive('\n') {
            diff.push(prefix);
            diff.push_str(line);
            if !line.ends_with('\n') {
                diff.push_str("\n\\ No newline at end of file\n");
            }
            if diff.len() > MAX_DIFF_BYTES {
                return Err(invalid("Proposal diff exceeds 256 KiB. Split the edits."));
            }
        }
    }
    Ok(diff)
}

// A clean view can have its own revision after discarding a draft. Compare
// the actual text and include resource-only edits in the dirty check.
fn check_view(view: &Document, dirty: bool, shared: &Document) -> Outcome<()> {
    if dirty || view.source != shared.source {
        return Err((
            "conflict",
            "Transaction proposals require a clean view of the latest shared project. Use submit_draft to propose your private edits.".into(),
        ));
    }
    if view.error.is_some()
        || shared.error.is_some()
        || view.project.as_ref().ok_or_else(conflict)?.id
            != shared.project.as_ref().ok_or_else(conflict)?.id
    {
        return Err(conflict());
    }
    Ok(())
}

fn package_candidate(shared: &Document, source: String) -> Outcome<Document> {
    let base = shared.project.as_ref().ok_or_else(conflict)?;
    if shared.error.is_some() || source == shared.source {
        return Err(conflict());
    }
    let project = format::parse_with_id(&source, &base.id).map_err(invalid)?;
    if project.id != base.id || (base.id_persisted && !project.id_persisted) {
        return Err(conflict());
    }
    Ok(Document {
        file: shared.file.clone(),
        revision: shared.revision,
        source,
        project: Some(project),
        error: None,
    })
}

impl Proposal {
    fn current(&self, receipts: &Receipts, id: &str, base: &Document, source: &str) -> bool {
        receipts.contains(id)
            && base.error.is_none()
            && self.revision == base.revision
            && self.original == source
            && base
                .project
                .as_ref()
                .is_some_and(|p| self.project_id == p.id)
    }

    fn check_replay(&self, base: &Document, text: &str) -> Outcome<()> {
        if digest(text) != self.candidate || difference(&base.source, text)? != self.diff {
            return Err(conflict());
        }
        Ok(())
    }

    fn summary(&self, session: &Session, id: &str, source: &str) -> Value {
        let current = self.current(
            &session.proposal_receipts,
            id,
            session.proposal_base(),
            source,
        );
        // Stale or revoked submissions can still be dismissed within review scope.
        let can_reject = session.managed.is_none()
            || session
                .connection
                .is_some_and(|id| session.check_review_scope(id, &self.edits).is_ok());
        let can_accept = can_reject
            && current
            && session.check_proposal_view().is_ok()
            && session
                .check_proposal_scope(&self.actor, &self.edits)
                .is_ok();
        let mut summary = json!({
            "proposal_id":id, "revision":self.revision, "project_id":self.project_id,
            "actor":self.actor, "title":self.title, "count":self.edits.len(), "edits":self.edits,
            "preview":true, "changed":true, "diff":self.diff, "stale":!current,
            "can_accept":can_accept
        });
        if session.managed.is_some() {
            summary["can_reject"] = json!(can_reject);
        }
        if session.proposal_package().is_some() {
            summary["revision"] = json!(session.doc.revision);
            summary["shared_revision"] = json!(self.revision);
        }
        summary
    }
}

impl Session {
    fn proposal_package(&self) -> Option<&Path> {
        self.managed.as_ref().and(self.package_path.as_deref())
    }

    fn proposal_base(&self) -> &Document {
        if self.proposal_package().is_some() {
            self.shared_document()
        } else {
            &self.doc
        }
    }

    fn check_proposal_view(&self) -> Outcome<()> {
        if self.proposal_package().is_some() {
            check_view(&self.doc, self.package_dirty, self.shared_document())?;
        }
        Ok(())
    }

    fn checked_package_candidate(&self, actor: &str, text: String) -> Outcome<Document> {
        let shared = self.shared_document();
        let candidate = package_candidate(shared, text)?;
        self.check_draft_text(actor, shared, &candidate, true)?;
        Ok(candidate)
    }

    fn proposal_preview(&mut self, revision: u64, edits: &[Value]) -> Outcome<String> {
        let mut preview = self.transaction(revision, edits.to_vec(), true)?;
        if preview["changed"] != true {
            return Err(invalid("The proposal would not change the project."));
        }
        match preview["source"].take() {
            Value::String(text) => Ok(text),
            _ => Err(invalid("Expected a project text preview.")),
        }
    }

    pub(super) fn propose_transaction(
        &mut self,
        revision: u64,
        edits: Vec<Value>,
        title: &str,
        actor: &str,
    ) -> Outcome<Value> {
        self.check(revision)?;
        check_request(title, actor, &edits)?;
        if self.managed.is_some()
            && self.connection.and_then(|id| self.participant_actor(id)) != Some(actor)
        {
            return Err((
                "denied",
                "The proposal author must match the bound participant.".into(),
            ));
        }
        self.check_proposal_view()?;
        self.check_proposal_scope(actor, &edits)?;
        let mut inbox = Inbox::open(self)?;
        if inbox.entries.len() >= MAX_PROPOSALS {
            return Err(invalid(
                "Resolve pending proposals before adding more (limit 32).",
            ));
        }
        let candidate = self.proposal_preview(revision, &edits)?;
        let base = self.proposal_base();
        let proposal = Proposal {
            owner: inbox.owner.clone(),
            nonce: format!("{:032x}", rand::random::<u128>()),
            project_id: base.project.as_ref().ok_or_else(conflict)?.id.clone(),
            revision: base.revision,
            original: inbox.source.clone(),
            candidate: digest(&candidate),
            actor: actor.to_owned(),
            title: title.to_owned(),
            edits,
            diff: difference(&base.source, &candidate)?,
        };
        if self.proposal_package().is_some() {
            self.checked_package_candidate(actor, candidate)?;
        }
        let id = inbox.append(self, &proposal)?;
        self.proposal_receipts
            .retain(|old| inbox.entries.iter().any(|(id, _)| id == old));
        self.proposal_receipts.insert(id.clone());
        Ok(proposal.summary(self, &id, &inbox.source))
    }

    pub(super) fn list_proposals(&self) -> Outcome<Value> {
        let inbox = Inbox::open(self)?;
        let proposals: Vec<_> = inbox
            .entries
            .iter()
            .map(|(id, p)| p.summary(self, id, &inbox.source))
            .collect();
        Ok(json!({"revision":self.doc.revision, "proposals":proposals}))
    }

    pub(super) fn resolve_proposal(
        &mut self,
        revision: u64,
        proposal_id: &str,
        accept: bool,
    ) -> Outcome<Value> {
        let review_connection = if self.managed.is_some() {
            let connection = self
                .connection
                .filter(|&id| self.has_capability(id, "review"))
                .ok_or_else(|| ("denied", "Proposal review permission required.".to_owned()))?;
            Some(connection)
        } else if self.trusted_desktop() {
            None
        } else {
            return Err((
                "forbidden",
                "Only the verified desktop can resolve proposals.".into(),
            ));
        };
        self.check(revision)?;
        if accept {
            self.check_proposal_view()?;
        }
        let mut inbox = Inbox::open(self)?;
        let index = inbox
            .entries
            .iter()
            .position(|(id, _)| id == proposal_id)
            .ok_or_else(|| ("conflict", "Unknown or already resolved proposal.".into()))?;
        let (_, proposal) = inbox.entries.remove(index);
        if let Some(connection) = review_connection {
            self.check_review_scope(connection, &proposal.edits)?;
        }
        let mut candidate = None;
        if accept {
            if !proposal.current(
                &self.proposal_receipts,
                proposal_id,
                self.proposal_base(),
                &inbox.source,
            ) {
                return Err(conflict());
            }
            self.check_proposal_scope(&proposal.actor, &proposal.edits)?;
            let text = self.proposal_preview(revision, &proposal.edits)?;
            proposal.check_replay(self.proposal_base(), &text)?;
            if self.proposal_package().is_some() {
                let reviewed = self.checked_package_candidate(&proposal.actor, text)?;
                self.check_draft_review_text(
                    review_connection.ok_or_else(conflict)?,
                    self.shared_document(),
                    &reviewed,
                )?;
                candidate = Some(reviewed);
            }
        }

        // Consume on disk first. An unwritable inbox must not produce an
        // ambiguous error after a successful project transaction.
        let old = inbox.remove(self, index)?;
        self.proposal_receipts.remove(proposal_id);
        if !accept {
            return Ok(json!({"revision":revision, "proposal_id":proposal_id,
                "accepted":false, "changed":false}));
        }
        let result = if let Some(candidate) = candidate {
            // Publish the verified text directly. Never apply the author's
            // transaction to the reviewer's private workspace or undo stack.
            self.publish_reviewed_draft(&proposal.actor, &candidate).map(|()| json!({
                "revision":self.doc.revision, "shared_revision":self.shared_document().revision,
                "changed":true, "preview":false, "count":proposal.edits.len(), "status":self.state
            }))
        } else {
            let reviewer = std::mem::replace(&mut self.actor_id, proposal.actor);
            let result = self.transaction(revision, proposal.edits, false);
            self.actor_id = reviewer;
            result
        };
        match result {
            Ok(mut reply) => {
                reply["proposal_id"] = json!(proposal_id);
                reply["accepted"] = json!(true);
                Ok(reply)
            }
            Err((code, reason)) => {
                // Do not overwrite a concurrent edit to the proposal file.
                if let Err((_, error)) = inbox.restore(old) {
                    return Err((
                        code,
                        format!("{reason} Could not restore the proposal. {error}"),
                    ));
                }
                self.proposal_receipts.insert(proposal_id.to_owned());
                Err((code, reason))
            }
        }
    }
}

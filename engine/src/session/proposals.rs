//! Persist the review text, never the authority to apply it. Only proposals
//! issued by this live session can be accepted, even after a file is restored.
use super::{Outcome, Session, conflict, invalid, io_error, templates};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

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
fn difference(before: &str, after: &str) -> Outcome<String> {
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

impl Proposal {
    fn current(&self, session: &Session, id: &str, source: &str) -> bool {
        session.proposal_receipts.contains(id)
            && self.revision == session.doc.revision
            && self.original == source
            && session
                .doc
                .project
                .as_ref()
                .is_some_and(|p| self.project_id == p.id)
    }

    fn summary(&self, session: &Session, id: &str, source: &str) -> Value {
        let current = self.current(session, id, source);
        // Stale or revoked submissions can still be dismissed within review scope.
        let can_reject = session.managed.is_none()
            || session
                .connection
                .is_some_and(|id| session.check_review_scope(id, &self.edits).is_ok());
        let can_accept = can_reject
            && current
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
        summary
    }
}

impl Session {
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
        self.check_proposal_scope(actor, &edits)?;
        let mut inbox = Inbox::open(self)?;
        if inbox.entries.len() >= MAX_PROPOSALS {
            return Err(invalid(
                "Resolve pending proposals before adding more (limit 32).",
            ));
        }
        let candidate = self.proposal_preview(revision, &edits)?;
        let proposal = Proposal {
            owner: inbox.owner.clone(),
            nonce: format!("{:032x}", rand::random::<u128>()),
            project_id: self.project()?.id.clone(),
            revision,
            original: inbox.source.clone(),
            candidate: digest(&candidate),
            actor: actor.to_owned(),
            title: title.to_owned(),
            edits,
            diff: difference(&self.doc.source, &candidate)?,
        };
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
        if accept {
            if !proposal.current(self, proposal_id, &inbox.source) {
                return Err(conflict());
            }
            self.check_proposal_scope(&proposal.actor, &proposal.edits)?;
            let text = self.proposal_preview(revision, &proposal.edits)?;
            if digest(&text) != proposal.candidate
                || difference(&self.doc.source, &text)? != proposal.diff
            {
                return Err(conflict());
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
        let reviewer = std::mem::replace(&mut self.actor_id, proposal.actor);
        let result = self.transaction(revision, proposal.edits, false);
        self.actor_id = reviewer;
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

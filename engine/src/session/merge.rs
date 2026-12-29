//! Opt-in replay of a reviewed transaction. A base identifies engine-owned
//! evidence only. Each request still goes through the caller's permission checks.
use super::{Outcome, Session, Value, invalid};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

#[path = "merge/dependencies.rs"]
mod dependencies;
#[path = "merge/objects.rs"]
mod objects;
use dependencies::Dependencies;

type Fingerprint = [u8; 32];
const MAX_BASES: usize = 64;

#[derive(Default)]
pub(super) struct Merges(VecDeque<(String, Preview)>);

struct Preview {
    revision: u64,
    context: Context,
    edits: Fingerprint,
    dependencies: Option<Dependencies>,
}

#[derive(PartialEq)]
struct Context {
    // Both values come from dispatch. Display names and credentials never enter a base.
    session_id: Option<String>,
    actor_id: String,
    // This changes on project switches, even between copies with the same persisted ID.
    open_id: String,
    project_id: String,
}

impl Context {
    fn current(session: &Session) -> Outcome<Self> {
        Ok(Self {
            session_id: session.managed_id().map(str::to_owned),
            actor_id: session.actor_id.clone(),
            open_id: session.temporary_id.clone(),
            project_id: session.project()?.id.clone(),
        })
    }
}

fn conflict(reason: &str) -> (&'static str, String) {
    (
        "conflict",
        format!(
            "{reason} Read the latest revision and run merge_transaction with preview=true again."
        ),
    )
}

fn fingerprint(edits: &[Value]) -> Outcome<Fingerprint> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, edits).map_err(|e| invalid(e.to_string()))?;
    Ok(hash.finalize().into())
}

impl Merges {
    fn remember(&mut self, preview: Preview) -> String {
        if self.0.len() == MAX_BASES {
            self.0.pop_front();
        }
        let base = format!("{:032x}", rand::random::<u128>());
        self.0.push_back((base.clone(), preview));
        base
    }

    fn committed(&mut self, base: &str) {
        self.0.retain(|(key, _)| key != base);
    }

    fn lookup(
        &self,
        base: &str,
        revision: u64,
        context: &Context,
        edits: &[Value],
    ) -> Outcome<&Preview> {
        let (_, pending) = self
            .0
            .iter()
            .find(|(key, _)| key == base)
            .ok_or_else(|| conflict("Unknown, expired or already committed merge base."))?;
        if pending.context != *context {
            return Err(conflict(
                "This preview belongs to another actor, session or project.",
            ));
        }
        if pending.revision != revision || pending.edits != fingerprint(edits)? {
            return Err(conflict("The revision or edits differ from the preview."));
        }
        Ok(pending)
    }
}

impl Session {
    pub(super) fn merge_transaction(
        &mut self,
        revision: u64,
        edits: Vec<Value>,
        base: Option<&str>,
        preview: bool,
    ) -> Outcome<Value> {
        if preview {
            if base.is_some() {
                return Err(invalid("Omit base when previewing a merge."));
            }
            // Only a successful strict preview can mint a base. Never accept
            // a client-supplied project, dependency list or replacement text.
            let mut reply = self.transaction(revision, edits.clone(), true)?;
            let context = Context::current(self)?;
            let pending = Preview {
                revision,
                dependencies: Dependencies::capture(
                    self.project()?,
                    &self.doc.source,
                    &edits,
                    &reply,
                    context.session_id.is_some(),
                ),
                context,
                edits: fingerprint(&edits)?,
            };
            reply["base"] = self.merges.remember(pending).into();
            return Ok(reply);
        }

        let base = base.ok_or_else(|| conflict("Supply the base returned by the preview."))?;
        let current = self.doc.revision;
        self.check(current)?;
        if self.doc.error.is_some() {
            return Err(conflict("Repair the project source before merging."));
        }
        let pending = self
            .merges
            .lookup(base, revision, &Context::current(self)?, &edits)?;
        if current != revision {
            let expected = pending.dependencies.as_ref().ok_or_else(|| {
                conflict("This batch has no stable object dependencies and requires its original revision.")
            })?;
            expected.check(self.project()?, &self.doc.source, &edits)?;
        }
        if (current != revision || pending.context.session_id.is_some())
            && let Some(names) = pending.dependencies.as_ref().and_then(|d| d.new_patterns)
        {
            // Resource reservations can change without a document revision.
            // Compare only IDs allocated by this batch, in allocation order.
            let staged = self
                .transaction(current, edits.clone(), true)
                .map_err(replay_error)?;
            let source = staged["source"]
                .as_str()
                .ok_or_else(|| conflict("Missing staged source."))?;
            if dependencies::pattern_names(&self.doc.source, source) != Some(names) {
                return Err(conflict("The allocated pattern IDs changed."));
            }
        }

        // The normal transaction is the only writer and owns the final disk
        // comparison, validation, resource preservation and undo entry.
        let reply = self.transaction(current, edits, false).map_err(|error| {
            if current == revision {
                error
            } else {
                replay_error(error)
            }
        })?;
        self.merges.committed(base);
        Ok(reply)
    }
}

fn replay_error(error: (&'static str, String)) -> (&'static str, String) {
    match error {
        ("invalid", reason) => conflict(&format!("The batch no longer validates. {reason}")),
        other => other,
    }
}

#[cfg(test)]
#[path = "merge/tests.rs"]
mod tests;

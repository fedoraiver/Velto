//! Opt-in replay of a reviewed transaction. A base identifies engine-owned
//! evidence only. Each request still goes through the caller's permission checks.
use super::{Outcome, Session, Value, invalid};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;

#[path = "merge/dependencies.rs"]
mod dependencies;
use dependencies::Dependencies;

type Fingerprint = [u8; 32];
const MAX_BASES: usize = 64;

#[derive(Default)]
pub(super) struct Merges(VecDeque<(String, Preview)>);

struct Preview {
    revision: u64,
    // This changes on project switches, even between copies with the same persisted ID.
    open_id: String,
    project_id: String,
    edits: Fingerprint,
    dependencies: Option<Dependencies>,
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
        open_id: &str,
        project_id: &str,
        edits: &[Value],
    ) -> Outcome<&Preview> {
        let (_, pending) = self
            .0
            .iter()
            .find(|(key, _)| key == base)
            .ok_or_else(|| conflict("Unknown, expired or already committed merge base."))?;
        if pending.open_id != open_id || pending.project_id != project_id {
            return Err(conflict("This preview belongs to another project."));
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
            let project = self.project()?;
            let pending = Preview {
                revision,
                open_id: self.temporary_id.clone(),
                project_id: project.id.clone(),
                edits: fingerprint(&edits)?,
                dependencies: Dependencies::capture(project, &self.doc.source, &edits, &reply),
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
        let project = self.project()?;
        let pending =
            self.merges
                .lookup(base, revision, &self.temporary_id, &project.id, &edits)?;
        if current != revision {
            let expected = pending
                .dependencies
                .as_ref()
                .ok_or_else(|| conflict("This batch requires its original revision."))?;
            expected.check(project, &self.doc.source, &edits)?;
            if let Some(names) = expected.new_patterns {
                // A detached pattern also depends on IDs reserved outside the
                // project text. Ask the real allocator again without saving.
                let staged = self
                    .transaction(current, edits.clone(), true)
                    .map_err(replay_error)?;
                if dependencies::pattern_names(&staged) != Some(names) {
                    return Err(conflict("The allocated pattern IDs changed."));
                }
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

use super::{Outcome, Session, edit};
use crate::model::mix_snapshots::Edit;

#[cfg(test)]
#[path = "mix_snapshots/tests.rs"]
mod tests;

impl Session {
    pub(super) fn edit_mix_snapshot(&mut self, request: Edit) -> Outcome<()> {
        self.arrange(request.revision, |project, source| {
            edit::mix_snapshots::apply(project, source, &request)
        })
    }
}

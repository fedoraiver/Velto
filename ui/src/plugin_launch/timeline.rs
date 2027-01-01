//! Intent is the earliest confirmed gesture available to this queue. It
//! excludes OS input dispatch, and a successful send only proves enqueue.
use super::*;

pub(super) fn intent(enabled: bool, stage: Stage) -> Trace {
    if !enabled || cfg!(test) {
        return Trace::default();
    }
    let trace = Trace::desktop();
    trace.mark(stage);
    trace
}

pub(super) fn retry(previous: Trace, stage: Stage) -> Trace {
    let trace = intent(previous.enabled(), stage);
    trace.mark(Stage::Retry);
    trace
}

impl Launches {
    pub(super) fn placement_queued(&self, ticket: u64) {
        if let Some(edit) = self.edits.get(&ticket) {
            edit.trace.mark(Stage::PlacementQueued);
        }
    }
}

impl Job {
    pub(super) fn queued(&mut self, ticket: u64) {
        match self.step {
            Step::Inspect => self.trace.mark(Stage::InspectQueued),
            Step::Start => {
                self.traced_start = true;
                self.trace.mark(Stage::StartQueued);
            }
            Step::Show { .. } => self.trace.value(Stage::ShowQueued, ticket),
            _ => self.trace.mark(Stage::StatusQueued),
        }
    }
}

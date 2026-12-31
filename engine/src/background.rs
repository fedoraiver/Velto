//! Admission for the session's existing background workers. Only the first two
//! entries can run. A waiting class keeps its place even if a busy class asks
//! for another turn before the next control poll.
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

// Leave room for another class while a long export is in progress, but never
// run discovery, backup and export together. Each has a single producer.
const LIMIT: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Work {
    Discovery,
    Backup,
    Export,
}

#[derive(Default)]
struct Shared {
    order: Mutex<Vec<Work>>,
    changed: Condvar,
}

#[derive(Clone, Default)]
pub(crate) struct Scheduler(Arc<Shared>);

/// Dropping a queued ticket withdraws it. A worker owns its ticket until exit,
/// even if its join handle is detached or the worker unwinds.
#[must_use]
pub(crate) struct Ticket {
    scheduler: Scheduler,
    work: Work,
}

impl Scheduler {
    fn order(&self) -> MutexGuard<'_, Vec<Work>> {
        self.0.order.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn request(&self, work: Work) -> Option<Ticket> {
        let mut order = self.order();
        // One entry per class bounds this list at three, regardless of the
        // number of outputs in a batch or the number of control polls.
        if order.contains(&work) {
            return None;
        }
        order.push(work);
        Some(Ticket {
            scheduler: self.clone(),
            work,
        })
    }

    /// The control thread only polls. Keep the ticket with the queue until
    /// admitted, or drop it when the last request is cancelled or invalidated.
    pub(crate) fn try_start(&self, work: Work, waiting: &mut Option<Ticket>) -> Option<Ticket> {
        if waiting.is_none() {
            *waiting = self.request(work);
        }
        let ticket = waiting.as_ref()?;
        debug_assert_eq!(ticket.work, work);
        debug_assert!(Arc::ptr_eq(&ticket.scheduler.0, &self.0));
        if ticket.ready() { waiting.take() } else { None }
    }

    /// Only the already spawned discovery worker may wait, after consent.
    /// The predicate reads the scan's atomic cancellation flag under the lock.
    pub(crate) fn wait_for_discovery(&self, cancelled: impl Fn() -> bool) -> Option<Ticket> {
        let ticket = self.request(Work::Discovery)?;
        let mut order = self.order();
        while !cancelled() {
            if ticket.admitted(&order) {
                return Some(ticket);
            }
            order = self
                .0
                .changed
                .wait(order)
                .unwrap_or_else(|e| e.into_inner());
        }
        drop(order);
        None
    }

    pub(crate) fn discovery_cancelled(&self) {
        // Synchronize with the flag check so a cancellation just before the
        // worker sleeps cannot lose its wakeup.
        let _order = self.order();
        self.0.changed.notify_one();
    }
}

impl Ticket {
    pub(crate) fn ready(&self) -> bool {
        self.admitted(&self.scheduler.order())
    }

    fn admitted(&self, order: &[Work]) -> bool {
        order.iter().take(LIMIT).any(|work| *work == self.work)
    }

    /// A failed spawn drops the closure and releases its place immediately.
    pub(crate) fn guard<T>(self, task: impl FnOnce() -> T) -> impl FnOnce() -> T {
        move || {
            let _ticket = self;
            task()
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.scheduler.order().retain(|work| *work != self.work);
        self.scheduler.0.changed.notify_one();
    }
}

#[cfg(test)]
mod tests;

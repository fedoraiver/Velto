//! Serialize the final managed-exit decision with request admission. An idle
//! socket is not a participant. A complete request, including a new bind, is
//! protected from before deserialization until its reply leaves the socket.
use std::sync::{RwLock, RwLockReadGuard};

#[derive(Default)]
pub(super) struct Admission {
    closed: RwLock<bool>,
}

impl Admission {
    pub(super) fn request(&self) -> Option<RwLockReadGuard<'_, bool>> {
        let guard = self.closed.read().ok()?;
        (!*guard).then_some(guard)
    }

    /// Only the control thread decides whether to release hosts and exit.
    /// It must never wait for a sender that needs it to drain the command queue.
    pub(super) fn close_if_idle(&self, ready: impl FnOnce() -> bool) -> bool {
        let Ok(mut closed) = self.closed.try_write() else {
            return false;
        };
        if !*closed {
            *closed = ready();
        }
        *closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_bind_and_outstanding_replies_prevent_host_release() {
        let admission = Admission::default();
        let bind = admission.request().unwrap();
        let reply = admission.request().unwrap();
        assert!(!admission.close_if_idle(|| panic!("bind is queued")));
        drop(bind);
        assert!(!admission.close_if_idle(|| panic!("reply is pending")));
        drop(reply);
        assert!(!admission.close_if_idle(|| false));
        assert!(admission.request().is_some());
        assert!(admission.close_if_idle(|| true));
        assert!(admission.request().is_none());
    }

    #[test]
    fn reconnect_waits_for_the_outcome_of_the_final_check() {
        for exit in [false, true] {
            let admission = Admission::default();
            std::thread::scope(|scope| {
                let (tx, rx) = std::sync::mpsc::channel();
                let admission = &admission;
                let mut pending = None;
                assert_eq!(
                    admission.close_if_idle(|| {
                        pending = Some(scope.spawn(move || {
                            tx.send(()).unwrap();
                            admission.request().is_some()
                        }));
                        rx.recv().unwrap();
                        exit
                    }),
                    exit
                );
                assert_eq!(pending.unwrap().join().unwrap(), !exit);
            });
        }
    }
}

//! A lane moves one preallocated value between its owner and a persistent worker.
//! Only export waits for a reply. The control thread joins the worker on drop.
use ringbuf::{
    HeapCons, HeapProd, HeapRb,
    traits::{Consumer, Producer, Split},
};
use std::{
    any::Any,
    io,
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};

enum Request<T> {
    Run(T),
    Notify,
    Stop,
}

// Keep a failed value out of the completed queue and reclaim it at join.
type Failure<T> = (T, Box<dyn Any + Send>);

/// The owner can take jobs from the end while the helper works from the start.
/// Only the request and result queues transfer ownership of the batch.
pub(super) struct Prefix(AtomicUsize);

impl Prefix {
    pub(super) fn for_each<T>(&self, jobs: &mut [T], mut run: impl FnMut(&mut T)) {
        for (index, job) in jobs.iter_mut().enumerate() {
            if index >= self.0.load(Ordering::Relaxed) {
                break;
            }
            run(job);
        }
    }
}

pub(super) struct Lane<T: Send + 'static> {
    local: Option<T>,
    prefix: Arc<Prefix>,
    requests: HeapProd<Request<T>>,
    completed: HeapCons<T>,
    notified: mpsc::Receiver<()>,
    worker: Option<JoinHandle<Option<Failure<T>>>>,
}

impl<T: Send + 'static> Lane<T> {
    pub(super) fn new(
        value: T,
        mut work: impl FnMut(&mut T, &Prefix) + Send + 'static,
    ) -> io::Result<Self> {
        // At most one Run can be outstanding. A waiting export or shutdown
        // can queue one more request, never both at the same time.
        let (requests, mut incoming) = HeapRb::new(2).split();
        let (mut outgoing, completed) = HeapRb::new(1).split();
        let (notify, notified) = mpsc::sync_channel(1);
        let prefix = Arc::new(Prefix(AtomicUsize::new(usize::MAX)));
        let limit = prefix.clone();
        let worker = thread::Builder::new()
            .name("velto-graph".into())
            .spawn(move || {
                loop {
                    match incoming.try_pop() {
                        Some(Request::Run(mut value)) => {
                            // Never reuse the closure or publish its partial result after a panic.
                            if let Err(payload) =
                                panic::catch_unwind(AssertUnwindSafe(|| work(&mut value, &limit)))
                            {
                                return Some((value, payload));
                            }
                            assert!(outgoing.try_push(value).is_ok());
                        }
                        Some(Request::Notify) => {
                            if notify.send(()).is_err() {
                                return None;
                            }
                        }
                        Some(Request::Stop) => return None,
                        None => thread::park(),
                    }
                }
            })?;
        Ok(Self {
            local: Some(value),
            prefix,
            requests,
            completed,
            notified,
            worker: Some(worker),
        })
    }

    pub(super) fn ready(&mut self) -> Option<&mut T> {
        if self.local.is_none() {
            self.local = self.completed.try_pop();
        }
        self.local.as_mut()
    }

    pub(super) fn submit(&mut self) -> bool {
        let Some(value) = self.local.take() else {
            return false;
        };
        // Reset only after the previous batch is back. The request publishes
        // this reset before the worker can observe a new stage or fragment.
        self.prefix.0.store(usize::MAX, Ordering::Relaxed);
        self.send(Request::Run(value));
        self.local.is_none()
    }

    /// Preview only, immediately after a successful submission. Every missed
    /// poll hands one more job to the caller. A stale limit can only make the
    /// helper do extra private work, which the caller never adopts.
    pub(super) fn reclaim(
        &mut self,
        jobs: usize,
        mut local: impl FnMut(usize),
    ) -> Option<(&mut T, usize)> {
        for index in (0..jobs).rev() {
            if self.ready().is_some() {
                return self.local.as_mut().map(|batch| (batch, index + 1));
            }
            self.prefix.0.store(index, Ordering::Relaxed);
            local(index);
        }
        None
    }

    fn send(&mut self, request: Request<T>) {
        let worker = self.worker.as_ref().expect("graph worker already joined");
        match self.requests.try_push(request) {
            Ok(()) => worker.thread().unpark(),
            // Even a rejected submission must not free the value in the callback.
            Err(Request::Run(value)) => self.local = Some(value),
            Err(_) => unreachable!("missing reserved graph control slot"),
        }
    }

    // Acknowledge publication in FIFO order without taking the queued result.
    #[cfg(test)]
    pub(super) fn confirm_publication(&mut self, timeout: std::time::Duration) {
        self.send(Request::Notify);
        self.notified.recv_timeout(timeout).unwrap();
    }

    /// Export only. FIFO order covers completion between the poll and Notify.
    /// A failed worker disconnects the channel even if Notify is still queued.
    pub(super) fn wait(&mut self) -> &mut T {
        if self.ready().is_none() {
            self.send(Request::Notify);
            if self.notified.recv().is_err() {
                if let Err(payload) = self.join() {
                    panic::resume_unwind(payload);
                }
                panic!("graph worker exited before completing its request");
            }
        }
        self.ready().expect("missing graph result")
    }

    fn join(&mut self) -> thread::Result<()> {
        let worker = self.worker.take().expect("graph worker already joined");
        match worker.join()? {
            None => Ok(()),
            Some((_, payload)) => Err(payload),
        }
    }
}

impl<T: Send + 'static> Drop for Lane<T> {
    fn drop(&mut self) {
        if self.worker.is_some() {
            self.send(Request::Stop);
            // The panic hook has reported a failed helper. A preview already
            // ran its missing work locally. Retiring that plan must never
            // unwind the control thread. Export propagates failures in wait.
            let _ = self.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const TIMEOUT: Duration = Duration::from_secs(5);

    #[test]
    fn preview_reclaims_the_tail_and_resets_the_limit_for_the_next_loan() {
        // Pause inside the first or last job. The helper may already have
        // processed the entire suffix when the owner takes it back.
        for pause_at in [0, 5] {
            let (started, running) = mpsc::channel();
            let (release, gate) = mpsc::channel();
            let mut first = true;
            let mut lane = Lane::new([0; 6], move |jobs, prefix| {
                let mut index = 0;
                prefix.for_each(jobs, |job| {
                    *job += 1;
                    if first && index == pause_at {
                        started.send(()).unwrap();
                        gate.recv_timeout(TIMEOUT).unwrap();
                    }
                    index += 1;
                });
                first = false;
            })
            .unwrap();
            assert!(lane.submit());
            running.recv_timeout(TIMEOUT).unwrap();
            // The test owns the acknowledgement so publication can be placed
            // precisely between two polls, without sleeping or racing a timer.
            let published = std::mem::replace(&mut lane.notified, mpsc::channel().1);
            lane.send(Request::Notify);
            let mut taken = Vec::new();
            let (jobs, count) = lane
                .reclaim(6, |index| {
                    taken.push(index);
                    if index == 4 {
                        release.send(()).unwrap();
                        published.recv_timeout(TIMEOUT).unwrap();
                    }
                })
                .unwrap();
            assert_eq!(taken, [5, 4]);
            assert_eq!(count, 4);
            let expected = if pause_at == 0 {
                [1, 1, 1, 1, 0, 0]
            } else {
                [1; 6]
            };
            assert_eq!(*jobs, expected);
            lane.notified = published;
            assert!(lane.submit());
            assert_eq!(*lane.wait(), expected.map(|n| n + 1));
        }
    }

    #[test]
    fn a_busy_lane_does_not_block_polling_or_other_lanes() {
        let (started, running) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut slow = Lane::new(0, move |value, _| {
            started.send(()).unwrap();
            gate.recv_timeout(TIMEOUT).unwrap();
            *value += 1;
        })
        .unwrap();
        let mut other = Lane::new(10, |value, _| *value += 1).unwrap();
        slow.submit();
        running.recv_timeout(TIMEOUT).unwrap();
        assert!(slow.ready().is_none());
        assert!(!slow.submit());
        assert!(other.submit());
        assert_eq!(*other.wait(), 11);
        assert!(slow.ready().is_none());
        release.send(()).unwrap();
        assert_eq!(*slow.wait(), 1);
    }

    #[test]
    fn repeated_handoffs_reuse_the_value_and_worker() {
        let value = Box::new(0);
        let original = std::ptr::from_ref(value.as_ref());
        let mut worker = None;
        let mut lane = Lane::new(value, move |value, _| {
            let current = thread::current().id();
            assert_eq!(*worker.get_or_insert(current), current);
            **value += 1;
        })
        .unwrap();
        for round in 1..=32 {
            assert_eq!(**lane.ready().unwrap(), round - 1);
            lane.submit();
            let result = if round % 2 == 0 {
                lane.wait()
            } else {
                lane.confirm_publication(TIMEOUT);
                lane.ready().unwrap()
            };
            assert_eq!(std::ptr::from_ref(result.as_ref()), original);
            assert_eq!(**result, round);
        }
    }

    #[test]
    fn worker_failure_reaches_export_but_preview_retirement_is_safe() {
        for wait in [true, false] {
            let (alive, exit) = mpsc::channel::<()>();
            let owner = thread::spawn(move || {
                let _alive = alive;
                let mut lane = Lane::new(0, |_, _| panic!("metadata failure")).unwrap();
                lane.submit();
                if wait {
                    lane.wait();
                    panic!("wait returned a failed value");
                }
                assert_eq!(
                    lane.notified.recv_timeout(TIMEOUT),
                    Err(mpsc::RecvTimeoutError::Disconnected)
                );
                assert!(lane.ready().is_none());
                assert!(!lane.submit());
                drop(lane);
            });
            assert_eq!(
                exit.recv_timeout(TIMEOUT),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            if wait {
                let payload = owner.join().unwrap_err();
                assert_eq!(payload.downcast_ref::<&str>(), Some(&"metadata failure"));
            } else {
                owner.join().unwrap();
            }
        }
    }

    #[test]
    fn shutdown_drains_submitted_work_and_reclaims_the_value_on_the_owner() {
        struct Record {
            finished: bool,
            dropped: mpsc::Sender<(bool, thread::ThreadId)>,
        }
        impl Drop for Record {
            fn drop(&mut self) {
                self.dropped
                    .send((self.finished, thread::current().id()))
                    .unwrap();
            }
        }

        let (dropped, events) = mpsc::channel();
        let mut lane = Lane::new(
            Record {
                finished: false,
                dropped,
            },
            |record, _| record.finished = true,
        )
        .unwrap();
        lane.submit();
        drop(lane);
        assert_eq!(events.try_recv().unwrap(), (true, thread::current().id()));
        assert_eq!(events.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
}

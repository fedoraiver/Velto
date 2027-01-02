//! Keep the original process handle until exit. Neither termination nor a
//! wait on a misbehaving native process belongs on the session thread.
use std::{
    collections::VecDeque,
    io,
    process::Child,
    sync::{Condvar, LazyLock, Mutex},
    thread,
    time::{Duration, Instant},
};

struct Job {
    child: Child,
    killed: bool,
    next: Instant,
    finished: Box<dyn FnOnce() + Send>,
}

static QUEUE: Mutex<VecDeque<Job>> = Mutex::new(VecDeque::new());
static WAKE: Condvar = Condvar::new();
static STARTED: LazyLock<io::Result<()>> = LazyLock::new(|| {
    // A second consumer can still make progress if an OS termination call
    // itself stalls. Neither holds the queue lock during process operations.
    for _ in 0..2 {
        thread::Builder::new()
            .name("plugin-reaper".into())
            .spawn(run)?;
    }
    Ok(())
});

// Check before spawning, so even a failed bootstrap can hand off its child.
pub(super) fn ready() -> io::Result<()> {
    STARTED
        .as_ref()
        .map(|_| ())
        .map_err(|e| io::Error::new(e.kind(), e.to_string()))
}

pub(super) fn retire(child: Child, finished: impl FnOnce() + Send + 'static) {
    QUEUE.lock().unwrap().push_front(Job {
        child,
        killed: false,
        next: Instant::now(),
        finished: Box::new(finished),
    });
    WAKE.notify_one();
}

fn take() -> Job {
    let mut queue = QUEUE.lock().unwrap();
    loop {
        let Some(job) = queue.front() else {
            queue = WAKE.wait(queue).unwrap();
            continue;
        };
        let delay = job.next.saturating_duration_since(Instant::now());
        if delay.is_zero() {
            return queue.pop_front().unwrap();
        }
        queue = WAKE.wait_timeout(queue, delay).unwrap().0;
    }
}

fn run() {
    loop {
        let mut job = take();
        if matches!(job.child.try_wait(), Ok(Some(_))) {
            drop(job.child);
            (job.finished)();
            continue;
        }
        if !job.killed {
            job.killed = job.child.kill().is_ok();
        }
        // A successful kill only requested termination. Retry errors and
        // poll outstanding exits without parking behind any one child.
        let mut queue = QUEUE.lock().unwrap();
        job.next = Instant::now() + Duration::from_millis(20);
        queue.push_back(job);
        WAKE.notify_one();
    }
}

//! One speculative CreateProcess per engine. Only the pending approval owns
//! the receive right. The child blocks on the normal first frame in serve();
//! no request, state store, audio mapping or grant enters the background task.
use std::{
    io::{self, PipeReader, PipeWriter},
    os::windows::io::AsRawHandle,
    process::{Child, Command},
    ptr::null_mut,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use velto_protocol::editor_timeline::{Stage, Trace};
use windows_sys::Win32::System::Pipes::PeekNamedPipe;

static OCCUPIED: AtomicBool = AtomicBool::new(false);
const LIFETIME: Duration = Duration::from_secs(3);
// The desktop decision can arrive while CreateProcess is still in progress.
// Never let a speculative launch consume the plug-in load timeout.
const HANDOFF: Duration = Duration::from_millis(4);

struct Process {
    child: Child,
    input: PipeWriter,
    output: PipeReader,
}

fn spawn() -> io::Result<Process> {
    let mut cmd = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    cmd.arg("--plugin-host");
    #[cfg(test)]
    cmd.args([
        "--exact",
        "plugins::host::ipc::fixture",
        "--ignored",
        "--nocapture",
    ]);
    let trace = Trace::current();
    if !trace.enabled() {
        cmd.env_remove("VELTO_EDITOR_TIMELINE_DIR");
    }
    let (requests, input) = io::pipe()?;
    let (output, replies) = io::pipe()?;
    let span = trace.span(Stage::ProcessSpawn);
    let child = crate::plugins::native_ipc::spawn(&mut cmd, &requests, &replies);
    span.finish(child.is_ok());
    Ok(Process {
        child: child?,
        input,
        output,
    })
}

struct Reservation {
    occupied: &'static AtomicBool,
    expires: Instant,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.occupied.store(false, Ordering::Release);
    }
}

// Child::drop does not terminate the process. Retain ownership through both
// validation and mapping creation, including on the cold path.
pub(super) struct Empty {
    process: Option<Process>,
    reservation: Option<Reservation>,
}

impl Empty {
    pub(super) fn cold() -> Result<Self, String> {
        Ok(Self {
            process: Some(spawn().map_err(|e| e.to_string())?),
            reservation: None,
        })
    }

    fn available(&mut self) -> bool {
        if self
            .reservation
            .as_ref()
            .is_some_and(|r| Instant::now() >= r.expires)
        {
            return false;
        }
        let process = self.process.as_mut().unwrap();
        if !matches!(process.child.try_wait(), Ok(None)) {
            return false;
        }
        let mut bytes = 0;
        // SAFETY: this is the only owner of the unread control pipe. Peek
        // leaves the fixture marker and the normal handshake untouched.
        let connected = unsafe {
            PeekNamedPipe(
                process.output.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                &mut bytes,
                null_mut(),
            )
        };
        connected != 0 && (cfg!(test) || bytes == 0)
    }

    pub(super) fn into_parts(mut self) -> (Child, PipeWriter, PipeReader) {
        let process = self.process.take().unwrap();
        (process.child, process.input, process.output)
    }
}

impl Drop for Empty {
    fn drop(&mut self) {
        if let Some(process) = self.process.take() {
            drop(process.input);
            let reservation = self.reservation.take();
            crate::plugins::reaper::retire(process.child, move || drop(reservation));
        }
    }
}

// No registry or process lookup by project/instance. Dropping Approval
// disconnects the owner, even when another request has identical fields.
pub(in super::super) struct Pending {
    slot: Arc<Mutex<Option<Empty>>>,
    ready: mpsc::Receiver<()>,
    _owner: mpsc::SyncSender<()>,
}

impl Pending {
    pub(in super::super) fn begin(generation: u64) -> Option<Self> {
        let trace = if cfg!(test) {
            Trace::default()
        } else {
            Trace::engine(generation)
        };
        Self::start(&OCCUPIED, LIFETIME, move || trace.scope(spawn))
    }

    fn start(
        occupied: &'static AtomicBool,
        lifetime: Duration,
        create: impl FnOnce() -> io::Result<Process> + Send + 'static,
    ) -> Option<Self> {
        occupied
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()?;
        let reservation = Reservation {
            occupied,
            expires: Instant::now() + lifetime,
        };
        let (publish, ready) = mpsc::sync_channel(1);
        let (owner, cancelled) = mpsc::sync_channel(0);
        let pending = Self {
            slot: Arc::default(),
            ready,
            _owner: owner,
        };
        let slot = pending.slot.clone();
        thread::Builder::new()
            .name("plugin-prewarm".into())
            .spawn(move || {
                if Instant::now() >= reservation.expires
                    || matches!(cancelled.try_recv(), Err(mpsc::TryRecvError::Disconnected))
                {
                    return;
                }
                let Ok(process) = create() else { return };
                let expires = reservation.expires;
                let mut empty = Empty {
                    process: Some(process),
                    reservation: Some(reservation),
                };
                if !empty.available() {
                    return;
                }
                // A ready hit needs no round trip to this thread. Only
                // ownership transfer races expiry; never wait under the lock.
                *slot.lock().unwrap() = Some(empty);
                if publish.send(()).is_ok() {
                    let _ =
                        cancelled.recv_timeout(expires.saturating_duration_since(Instant::now()));
                }
                let retired = slot.lock().unwrap().take();
                drop(retired);
            })
            .ok()?;
        Some(pending)
    }

    fn take(self, budget: Duration) -> Option<Empty> {
        self.ready.recv_timeout(budget).ok()?;
        self.slot.try_lock().ok()?.take()
    }
}

// A stale or revoked request must fail even when no spare was available.
// Only infrastructure failures before Start may fall back to cold creation.
pub(super) fn acquire(
    pending: Option<Pending>,
    revalidate: impl FnMut() -> Result<(), String>,
) -> Result<Empty, String> {
    checkout(
        pending.map(|p| move || p.take(HANDOFF)),
        revalidate,
        Empty::available,
        Empty::cold,
    )
}

fn checkout<T>(
    claim: Option<impl FnOnce() -> Option<T>>,
    mut revalidate: impl FnMut() -> Result<(), String>,
    available: impl FnOnce(&mut T) -> bool,
    cold: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    revalidate()?;
    if let Some(claim) = claim {
        let empty = claim();
        revalidate()?;
        if let Some(mut empty) = empty
            && available(&mut empty)
        {
            return Ok(empty);
        }
    }
    let cold = cold()?;
    revalidate()?;
    Ok(cold)
}

#[cfg(test)]
mod tests;

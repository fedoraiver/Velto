//! Optional, process-local editor launch measurements. Use one new, private
//! VELTO_EDITOR_TIMELINE_DIR per isolated desktop and engine pair. The path
//! comes only from the process environment. No client can enable collection.
//! The worker never writes telemetry on its control pipe or processor thread.
use serde::Serialize;
use std::{
    cell::Cell,
    fs::File,
    io::Write,
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{SyncSender, sync_channel},
    },
    time::{Duration, Instant},
};

const LIMIT: u64 = 512;
const WINDOW: Duration = Duration::from_secs(180);

// A closed vocabulary keeps error text, paths, stream handles, instance IDs,
// presets, pixels and the contents of every input event out of the trace.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    AddIntent,
    OpenIntent,
    Retry,
    PlacementQueued,
    JobQueued,
    InspectQueued,
    StartQueued,
    StartAccepted,
    StatusQueued,
    ShowQueued,
    HostReady,
    SavedHostReady,
    EditorReady,
    Handoff,
    Failed,
    Cancelled,
    HostCreate,
    MappingBytes,
    ProcessSpawn,
    StateLoad,
    StateBytes,
    StateReceive,
    StateVerify,
    BinaryVerify,
    FileLock,
    Fingerprint,
    CreateInstance,
    CreateWithState,
    VendorInit,
    PresetRestore,
    StateReadback,
    OpenGrant,
    ReuseGrant,
    OpenDispatch,
    VendorOpen,
    FrameCheck,
    Mount,
    StreamBytes,
    TextureSubmit,
    UploadBytes,
    SampleReadbackBytes,
    FirstFrame,
    InputQueued,
    LaterFrame,
    Truncated,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Desktop,
    Engine,
    Worker,
}

/// A disabled context can be carried through the asynchronous UI
/// queue. Only numeric, non-authorizing correlation keys are exported.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Trace {
    role: Option<Role>,
    generation: u64,
    request: u64,
    slot: usize,
}

#[derive(Serialize)]
struct Event {
    #[serde(flatten)]
    trace: Trace,
    stage: Stage,
    at_ns: u64,
    duration_ns: Option<u64>,
    value: u64,
    ok: bool,
}

struct Recorder {
    origin: Instant,
    count: AtomicU64,
    tx: SyncSender<Event>,
}

static RECORDER: OnceLock<Option<Recorder>> = OnceLock::new();

impl Recorder {
    fn start() -> Option<Self> {
        let dir = PathBuf::from(std::env::var_os("VELTO_EDITOR_TIMELINE_DIR")?);
        if !dir.is_absolute() {
            return None;
        }
        let path = dir.join(format!("editor-timeline-{}.jsonl", std::process::id()));
        let (tx, rx) = sync_channel::<Event>(LIMIT as usize + 1);
        let origin = Instant::now();
        std::thread::Builder::new()
            .name("editor-timeline".into())
            .spawn(move || {
                let Ok(mut file) = File::create_new(path) else {
                    return;
                };
                // Keep disk I/O and JSON encoding off the measured threads.
                // An interrupted process can leave a partial observation.
                while let Ok(event) = rx.recv_timeout(WINDOW.saturating_sub(origin.elapsed())) {
                    let Ok(mut line) = serde_json::to_vec(&event) else {
                        break;
                    };
                    line.push(b'\n');
                    if file.write_all(&line).is_err() || matches!(event.stage, Stage::Truncated) {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            origin,
            count: AtomicU64::new(0),
            tx,
        })
    }

    fn send(&self, mut event: Event) {
        let index = self.count.fetch_add(1, Ordering::Relaxed);
        if index > LIMIT {
            return;
        }
        if index == LIMIT {
            event.stage = Stage::Truncated;
        }
        let _ = self.tx.try_send(event);
    }
}

thread_local! {
    static CURRENT: Cell<Trace> = Cell::default();
}

impl Trace {
    fn new(role: Role, generation: u64) -> Self {
        let Some(recorder) = RECORDER.get_or_init(Recorder::start) else {
            return Self::default();
        };
        if recorder.origin.elapsed() >= WINDOW || recorder.count.load(Ordering::Relaxed) > LIMIT {
            return Self::default();
        }
        Self {
            role: Some(role),
            generation,
            ..Self::default()
        }
    }

    pub fn desktop() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let trace = Self::new(Role::Desktop, 0);
        if trace.enabled() {
            trace.request(NEXT.fetch_add(1, Ordering::Relaxed))
        } else {
            trace
        }
    }

    pub fn engine(generation: u64) -> Self {
        Self::new(Role::Engine, generation)
    }

    pub fn worker(generation: u64) -> Self {
        Self::new(Role::Worker, generation)
    }

    pub fn enabled(self) -> bool {
        self.role.is_some()
    }

    pub fn request(self, request: u64) -> Self {
        Self { request, ..self }
    }

    pub fn slot(self, slot: usize) -> Self {
        Self { slot, ..self }
    }

    pub fn current() -> Self {
        CURRENT.get()
    }

    /// Limit low-level probes (including file verification) to the selected
    /// control work. A helper thread must enter its own explicit scope.
    pub fn scope<T>(self, f: impl FnOnce() -> T) -> T {
        struct Reset(Trace);
        impl Drop for Reset {
            fn drop(&mut self) {
                CURRENT.set(self.0);
            }
        }
        let _reset = Reset(CURRENT.replace(self));
        f()
    }

    pub fn mark(self, stage: Stage) {
        self.value(stage, 0);
    }

    pub fn value(self, stage: Stage, value: u64) {
        self.record(stage, value, None, true);
    }

    fn record(self, stage: Stage, value: u64, start: Option<Instant>, ok: bool) {
        if !self.enabled() {
            return;
        }
        if let Some(Some(recorder)) = RECORDER.get() {
            let now = Instant::now();
            let offset = now.duration_since(recorder.origin);
            if offset < WINDOW {
                recorder.send(Event {
                    trace: self,
                    stage,
                    at_ns: offset.as_nanos() as u64,
                    duration_ns: start.map(|t| now.duration_since(t).as_nanos() as u64),
                    value,
                    ok,
                });
            }
        }
    }

    pub fn span(self, stage: Stage) -> Span {
        Span {
            trace: self,
            stage,
            start: self.enabled().then(Instant::now),
        }
    }
}

pub fn span(stage: Stage) -> Span {
    Trace::current().span(stage)
}

#[must_use]
pub struct Span {
    trace: Trace,
    stage: Stage,
    start: Option<Instant>,
}

impl Span {
    pub fn finish(mut self, ok: bool) {
        self.trace.record(self.stage, 0, self.start.take(), ok);
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if self.start.is_some() {
            self.trace.record(self.stage, 0, self.start, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_timeline_caps_output_and_has_a_closed_numeric_schema() {
        let (tx, rx) = sync_channel(3);
        let recorder = Recorder {
            origin: Instant::now(),
            count: AtomicU64::new(LIMIT - 1),
            tx,
        };
        for _ in 0..3 {
            recorder.send(Event {
                trace: Trace {
                    role: Some(Role::Desktop),
                    request: 2,
                    ..Trace::default()
                },
                stage: Stage::InputQueued,
                at_ns: 90,
                duration_ns: None,
                value: 0,
                ok: true,
            });
        }
        let first = serde_json::to_value(rx.try_recv().unwrap()).unwrap();
        assert_eq!(
            first,
            serde_json::json!({
                "role":"desktop","generation":0,"request":2,"slot":0,
                "stage":"input_queued","at_ns":90,"duration_ns":null,"value":0,"ok":true
            })
        );
        assert!(matches!(rx.try_recv().unwrap().stage, Stage::Truncated));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn editor_timeline_scopes_are_local_and_restore_the_previous_request() {
        assert!(!Trace::current().enabled());
        let trace = Trace {
            role: Some(Role::Worker),
            generation: 7,
            ..Trace::default()
        };
        trace.request(8).scope(|| {
            assert_eq!(Trace::current().request, 8);
            trace.slot(3).scope(|| assert_eq!(Trace::current().slot, 3));
            assert_eq!(Trace::current().slot, 0);
            assert_eq!(Trace::current().request, 8);
        });
        assert!(!Trace::current().enabled());
    }
}

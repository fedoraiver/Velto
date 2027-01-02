//! One scan, one deadline. Only a new, authorized request can retry a timeout.
use super::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};
use velto_protocol::plugins::{
    DeclaredIo, PREVIOUS_VST2_LIMITS, PluginRole, PluginScan, ScanOutcome, ScanStage,
};

pub(super) const TIMEOUT: &str = "Plug-in scanner timed out";
pub(super) const EXIT: &str = "Plug-in scanner exited unexpectedly";
const LAYOUT: &str =
    "VST2 requires a nonnegative input channel count and at least one output channel.";
const PRIOR_PIN_LIMIT: &str = "VST2 supports 0 to 16 input channels and 1 to 34 output channels.";
// Historical evidence remains a failure until an explicitly requested scan.
const PREVIOUS_LAYOUT: &str = "VST2 needs zero or one stereo input and 1 to 16 stereo outputs";
const PREVIOUS_SYNTH: &str = "VST2 instruments with audio inputs are unsupported";

pub(super) fn deadline(module: &PluginModule) -> Duration {
    if module
        .scan
        .is_some_and(|s| s.outcome == ScanOutcome::Timeout)
    {
        Duration::from_secs(60)
    } else {
        Duration::from_secs(30)
    }
}

/// Keep the raw signed declaration until after checking the bounds.
pub(super) fn layout_error(io: DeclaredIo) -> Option<&'static str> {
    io.vst2_buses().is_none().then_some(LAYOUT)
}

#[derive(Serialize, Deserialize)]
pub(super) enum Progress {
    Stage(ScanStage),
    Declaration(DeclaredIo, PluginClass),
}

pub(super) enum ProbeExit {
    Normal,
    Timeout,
    Crash(String),
    Failed(String),
}

impl ProbeExit {
    pub(super) fn exited(
        status: std::process::ExitStatus,
        elapsed: Duration,
        limit: Duration,
    ) -> Self {
        // Polling can observe a successful exit for the first time after the deadline.
        if !status.success() {
            Self::Crash(status.to_string())
        } else if elapsed >= limit {
            Self::Timeout
        } else {
            Self::Normal
        }
    }
}

pub(super) const MAX_REPLY: u64 = 4 * 1024 * 1024;

/// Consume only bounded, framed metadata. Arbitrary native output may include
/// private paths or unrelated error text and is never put in the catalog.
pub(super) fn decode(
    format: PluginFormat,
    bytes: &[u8],
    exit: ProbeExit,
    elapsed: Duration,
    limit: Duration,
) -> Report {
    let mut stage = ScanStage::Starting;
    let mut declared_io = None;
    let mut identity = None;
    let mut reply = None;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        if let Some(frame) = line.strip_prefix(b"VELTO_PROGRESS ")
            && let Some(frame) = frame.strip_suffix(b"\n")
            && frame.len() <= 4096
            && let Ok(event) = serde_json::from_slice::<Progress>(frame)
        {
            match event {
                // Only the parent can observe a final reply and successful exit.
                Progress::Stage(ScanStage::Exiting | ScanStage::Complete) => (),
                Progress::Stage(s) => stage = s,
                Progress::Declaration(io, class)
                    if format == PluginFormat::Vst2 && valid(format, &class) =>
                {
                    declared_io = Some(io);
                    identity = Some(class);
                    stage = ScanStage::CheckingLayout;
                }
                _ => (),
            }
        } else if let Some(result) = line.strip_prefix(b"VELTO_PLUGIN ") {
            reply = result.strip_suffix(b"\n");
            // A terminated line after VST2 teardown locates a stalled exit.
            // Only a timely normal exit below permits interpreting its contents.
            if format == PluginFormat::Vst2 && stage == ScanStage::Finalizing && reply.is_some() {
                stage = ScanStage::Exiting;
            }
        }
    }
    const INVALID: &str = "Invalid Plug-in scanner response";
    let (outcome, result) = match exit {
        ProbeExit::Timeout => (ScanOutcome::Timeout, Err(TIMEOUT.into())),
        ProbeExit::Crash(status) => (ScanOutcome::Crash, Err(format!("{EXIT} ({status})"))),
        ProbeExit::Failed(error) => (ScanOutcome::Failed, Err(error)),
        ProbeExit::Normal => {
            let result = reply
                .filter(|_| bytes.len() as u64 <= MAX_REPLY)
                .and_then(|line| serde_json::from_slice::<Result<Scan, String>>(line).ok())
                .filter(|result| {
                    result.is_err()
                        || format != PluginFormat::Vst2
                        || (declared_io.is_some() && stage == ScanStage::Exiting)
                })
                .unwrap_or_else(|| Err(INVALID.into()));
            let outcome = match &result {
                Ok(_) => {
                    identity = None;
                    ScanOutcome::Success
                }
                Err(e)
                    if identity.is_some()
                        && declared_io.and_then(layout_error) == Some(e.as_str()) =>
                {
                    ScanOutcome::UnsupportedLayout
                }
                Err(_) => ScanOutcome::Failed,
            };
            (outcome, result)
        }
    };
    let mut report = Report {
        result,
        identity,
        scan: Some(PluginScan {
            outcome,
            stage: Some(stage),
            elapsed_ms: Some(elapsed.as_millis() as u64),
            limit_ms: Some(limit.as_millis() as u64),
            declared_io,
        }),
    };
    if !report.valid(format) {
        report.fail(INVALID);
    } else if outcome == ScanOutcome::Success
        && let Some(scan) = &mut report.scan
    {
        scan.stage = Some(ScanStage::Complete);
    }
    report
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Report {
    // A diagnostic identity must never be an Ok result, even for older readers.
    pub result: Result<Scan, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan: Option<PluginScan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<PluginClass>,
}

impl From<Result<Scan, String>> for Report {
    fn from(result: Result<Scan, String>) -> Self {
        Self {
            result,
            scan: None,
            identity: None,
        }
    }
}

impl Report {
    pub(super) fn diagnostic(&self, format: PluginFormat) -> PluginScan {
        // The old cache recorded only a Result. Do not invent timings or a
        // last stage, and never schedule a retry based on a substring.
        self.scan.unwrap_or_else(|| PluginScan {
            outcome: match self.result.as_ref().map_err(String::as_str) {
                Ok(_) => ScanOutcome::Success,
                Err(TIMEOUT) => ScanOutcome::Timeout,
                Err(
                    LAYOUT | PRIOR_PIN_LIMIT | PREVIOUS_VST2_LIMITS | PREVIOUS_LAYOUT
                    | PREVIOUS_SYNTH,
                ) if format == PluginFormat::Vst2 => ScanOutcome::UnsupportedLayout,
                Err(e) if e.starts_with(&format!("{EXIT} (")) && e.ends_with(')') => {
                    ScanOutcome::Crash
                }
                Err(_) => ScanOutcome::Failed,
            },
            stage: None,
            elapsed_ms: None,
            limit_ms: None,
            declared_io: None,
        })
    }

    pub(super) fn valid(&self, format: PluginFormat) -> bool {
        let diagnostic = self.diagnostic(format);
        let io = diagnostic.declared_io;
        if (io.is_some() || self.identity.is_some()) && format != PluginFormat::Vst2 {
            return false;
        }
        if let Some(class) = &self.identity
            && (!valid(format, class) || io.is_none())
        {
            return false;
        }
        match &self.result {
            Ok(scan) => {
                diagnostic.outcome == ScanOutcome::Success
                    && self.identity.is_none()
                    && scan.classes.len() <= MAX_CLASSES
                    && scan.classes.iter().all(|c| valid(format, c))
                    && io.is_none_or(|io| {
                        let [class] = scan.classes.as_slice() else {
                            return false;
                        };
                        layout_error(io).is_none()
                            && (class.role == PluginRole::Instrument
                                || (io.inputs > 0 && class.role == PluginRole::Effect))
                    })
            }
            Err(error) => {
                error.len() <= 1024
                    && diagnostic.outcome != ScanOutcome::Success
                    && (diagnostic.outcome != ScanOutcome::Timeout || error == TIMEOUT)
                    && (diagnostic.outcome != ScanOutcome::UnsupportedLayout
                        || (format == PluginFormat::Vst2
                            && matches!(
                                error.as_str(),
                                LAYOUT
                                    | PRIOR_PIN_LIMIT
                                    | PREVIOUS_VST2_LIMITS
                                    | PREVIOUS_LAYOUT
                                    | PREVIOUS_SYNTH
                            )))
            }
        }
    }

    pub(super) fn fail(&mut self, message: &str) {
        self.result = Err(message.to_owned());
        self.identity = None;
        if let Some(scan) = &mut self.scan {
            scan.outcome = ScanOutcome::Failed;
        }
    }
}

/// The worker and the caller race only once, before any cache or catalog write.
#[derive(Clone, Default)]
pub(super) struct Cancellation(Arc<AtomicU8>);

impl Cancellation {
    const RUNNING: u8 = 0;
    const CANCELLED: u8 = 1;
    const COMMITTING: u8 = 2;

    pub(super) fn requested(&self) -> bool {
        self.0.load(Ordering::Acquire) == Self::CANCELLED
    }

    pub(super) fn request(&self) -> bool {
        self.0
            .compare_exchange(
                Self::RUNNING,
                Self::CANCELLED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    pub(super) fn commit(&self) -> bool {
        self.0
            .compare_exchange(
                Self::RUNNING,
                Self::COMMITTING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }
}

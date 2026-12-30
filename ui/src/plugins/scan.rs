//! Only a click in Settings creates a batch. Each native request and each
//! read of its result has a separate local ticket, never sent to the engine.
use super::{Manager, PluginCatalog, PluginModule, PluginSource};
use crate::tr;
use egui::{Button, Label, ProgressBar, Ui};
use serde_json::{Value, json};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use velto_protocol::plugins::{PluginScan, ScanOutcome, ScanStage};

#[cfg(test)]
mod tests;

// Launches also use PluginStatus for list_plugins, counting up from one.
// Keep scan tickets distinct even across manager resets and reconnects.
const SCAN_FLAG: u64 = 1 << 63;
static NEXT_TICKET: AtomicU64 = AtomicU64::new(SCAN_FLAG);

pub(crate) fn is_scan_ticket(ticket: u64) -> bool {
    ticket & SCAN_FLAG != 0
}

pub(super) fn scannable(m: &PluginModule) -> bool {
    !m.id.is_empty() && m.fingerprint.as_ref().is_some_and(|hash| !hash.is_empty())
}

pub(super) fn pending(m: &PluginModule) -> bool {
    scannable(m)
        && matches!(m.source, PluginSource::File | PluginSource::ModuleInfo)
        && m.classes.is_empty()
        && m.duplicates.is_empty()
}

pub(super) fn timed_out(m: &PluginModule) -> bool {
    scannable(m)
        && matches!(m.source, PluginSource::Factory | PluginSource::Cache)
        && m.error.is_some()
        && m.scan
            .is_some_and(|scan| scan.outcome == ScanOutcome::Timeout)
}

pub(super) fn summary(scan: PluginScan, zh: bool) -> String {
    let t = |s| tr(zh, s);
    let outcome = t(match scan.outcome {
        ScanOutcome::Success => "Scan succeeded",
        ScanOutcome::Timeout => "Scan timed out",
        ScanOutcome::Crash => "Scanner crashed or exited unexpectedly",
        ScanOutcome::UnsupportedLayout => "Unsupported layout",
        ScanOutcome::Failed => "Scan failed",
    });
    let stage = t(match scan.stage {
        Some(ScanStage::Starting) => "Starting scanner",
        Some(ScanStage::Verifying) => "Checking binary",
        Some(ScanStage::Loading) => "Loading module",
        Some(ScanStage::Initializing) => "Initializing module",
        Some(ScanStage::Factory) => "Getting factory",
        Some(ScanStage::Enumerating) => "Reading classes",
        Some(ScanStage::CheckingLayout) => "Checking layout",
        Some(ScanStage::Unloading) => "Unloading module",
        Some(ScanStage::Complete) => "Complete",
        None => "Unknown",
    });
    let mut elapsed = scan
        .elapsed_ms
        .map_or_else(|| t("Unknown"), |ms| format!("{ms} ms"));
    if let Some(limit) = scan.limit_ms {
        elapsed.push_str(&format!(" / {limit} ms"));
    }
    let io = scan.declared_io.map_or_else(
        || t("Unknown"),
        |io| format!("{} / {}", io.inputs, io.outputs),
    );
    format!(
        "{outcome}  ·  {} {stage}  ·  {} {elapsed}  ·  {} {io}",
        t("Stage"),
        t("Elapsed"),
        t("Declared channels (in / out)")
    )
}

pub(super) fn no_processors(m: &PluginModule) -> bool {
    matches!(m.source, PluginSource::Cache | PluginSource::Factory)
        && m.classes.is_empty()
        && m.duplicates.is_empty()
        && m.error.is_none()
}

pub(super) fn problem(m: &PluginModule) -> bool {
    m.error.is_some() || !scannable(m) || no_processors(m)
}

const PROBLEMS: [(ScanOutcome, &str); 4] = [
    (ScanOutcome::Timeout, "Scan timeouts"),
    (ScanOutcome::Crash, "Unexpected scanner exits"),
    (ScanOutcome::UnsupportedLayout, "Unsupported layouts"),
    (ScanOutcome::Failed, "Scan failures"),
];

pub(super) fn overview(ui: &mut Ui, modules: &[PluginModule], zh: bool) {
    let mut counts = [0usize; 4];
    for scan in modules.iter().filter_map(|m| m.scan) {
        if let Some(index) = PROBLEMS.iter().position(|(kind, _)| *kind == scan.outcome) {
            counts[index] += 1;
        }
    }
    if counts.iter().any(|&n| n > 0) {
        ui.horizontal_wrapped(|ui| {
            for ((_, label), count) in PROBLEMS.into_iter().zip(counts) {
                if count > 0 {
                    ui.weak(format!("{} ({count})", tr(zh, label)));
                }
            }
        });
    }
}

fn same_module(a: &PluginModule, b: &PluginModule) -> bool {
    a.id == b.id && a.format == b.format && a.fingerprint == b.fingerprint && a.path == b.path
}

#[derive(Default)]
enum Phase {
    #[default]
    Done,
    Ready,
    Waiting(u64, &'static str),
    Poll(Instant),
    Stopped(String),
}

#[derive(Default)]
pub(super) struct Batch {
    targets: Vec<PluginModule>,
    finished: usize,
    failures: Vec<(usize, String)>,
    cancelled: bool,
    scan_id: Option<String>,
    aborted: bool,
    retry_timeouts: bool,
    phase: Phase,
}

const CHANGED: &str = "The plug-in list changed. Review the pending modules again.";
const INVALID: &str = "Invalid plug-in catalog response.";
const EMPTY: &str = "No processors found";

impl Batch {
    pub(super) fn active(&self) -> bool {
        matches!(
            self.phase,
            Phase::Ready | Phase::Waiting(..) | Phase::Poll(_)
        )
    }

    pub(super) fn button(
        &mut self,
        ui: &mut Ui,
        targets: &[&PluginModule],
        enabled: bool,
        desktop: bool,
        zh: bool,
    ) {
        if targets.is_empty() {
            return;
        }
        if !desktop {
            ui.weak(tr(
                zh,
                "Batch scanning requires the desktop launched by the engine.",
            ));
            return;
        }
        // Never authorize a list changed between pointer press and release.
        let retry_timeouts = timed_out(targets[0]);
        let id = targets
            .iter()
            .fold(ui.id().with(("batch-scan", retry_timeouts)), |id, m| {
                id.with((&m.id, &m.fingerprint, m.format, &m.path))
            });
        ui.push_id(id, |ui| {
            let label = format!(
                "{} ({})",
                tr(
                    zh,
                    if retry_timeouts {
                        "Retry visible timeouts"
                    } else {
                        "Scan visible pending modules"
                    }
                ),
                targets.len()
            );
            if ui.add_enabled(enabled, Button::new(label)).clicked() {
                *self = Self {
                    targets: targets.iter().copied().cloned().collect(),
                    retry_timeouts,
                    phase: Phase::Ready,
                    ..Default::default()
                };
            }
        });
    }

    fn cancel(&mut self) {
        self.cancelled = true;
        // An in-flight request must supply its own scan ID before we can
        // cancel it. Never target a job observed through a catalog poll.
        if matches!(self.phase, Phase::Ready) {
            self.phase = Phase::Done;
        }
    }

    fn result(&mut self, catalog: &PluginCatalog) {
        if !catalog.busy && self.aborted {
            self.phase = Phase::Done;
            return;
        }
        if let Some(error) = &catalog.error {
            self.phase = Phase::Stopped(error.clone());
            return;
        }
        if catalog.busy {
            self.phase = Phase::Poll(Instant::now() + Duration::from_millis(200));
            return;
        }
        let target = &self.targets[self.finished];
        let Some(module) = catalog.modules.iter().find(|m| {
            same_module(target, m) && m.source == PluginSource::Factory && catalog.discovered
        }) else {
            self.phase = Phase::Stopped(CHANGED.into());
            return;
        };
        self.targets[self.finished].scan = module.scan;
        if let Some(error) = &module.error {
            self.failures.push((self.finished, error.clone()));
        } else if no_processors(module) {
            self.failures.push((self.finished, EMPTY.into()));
        }
        self.finished += 1;
        self.scan_id = None;
        self.phase = if self.cancelled || self.finished == self.targets.len() {
            Phase::Done
        } else {
            Phase::Ready
        };
    }

    pub(super) fn progress(&mut self, ui: &mut Ui, zh: bool) {
        let total = self.targets.len();
        if total == 0 {
            return;
        }
        let t = |s| tr(zh, s);
        let state = match self.phase {
            Phase::Stopped(_) => "Scan stopped",
            Phase::Done if self.cancelled => "Scan cancelled",
            Phase::Done => "Scan complete",
            _ if self.cancelled => "Cancelling scan…",
            _ => "Scanning modules",
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(t(state));
            ui.add(
                ProgressBar::new(self.finished as f32 / total as f32)
                    .desired_width(120.)
                    .text(format!("{} / {total}", self.finished)),
            );
            if self.active() && !self.cancelled && ui.button(t("Cancel scan")).clicked() {
                self.cancel();
            }
        });
        if let Some(target) = self.targets.get(self.finished)
            && !matches!(self.phase, Phase::Done)
        {
            let name = target
                .path
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&target.path);
            ui.add(
                Label::new(format!(
                    "{}  ·  {}  ·  {name}",
                    self.finished + 1,
                    target.format.key().to_ascii_uppercase()
                ))
                .truncate(),
            )
            .on_hover_text(crate::widgets::display_path(&target.path));
        }
        if let Phase::Stopped(reason) = &self.phase {
            ui.colored_label(ui.visuals().warn_fg_color, t(reason));
        }
        for (kind, label) in PROBLEMS {
            let rows = self.failures.iter().filter(|(index, _)| {
                self.targets[*index]
                    .scan
                    .map_or(ScanOutcome::Failed, |s| match s.outcome {
                        ScanOutcome::Success => ScanOutcome::Failed,
                        other => other,
                    })
                    == kind
            });
            let count = rows.clone().count();
            if count == 0 {
                continue;
            }
            egui::CollapsingHeader::new(format!("{} ({count})", t(label)))
                .id_salt(("batch-scan-failures", label))
                .show(ui, |ui| {
                    for (index, error) in rows {
                        let target = &self.targets[*index];
                        ui.label(crate::widgets::display_path(&target.path));
                        if let Some(scan) = target.scan {
                            ui.weak(summary(scan, zh));
                        }
                        ui.colored_label(ui.visuals().warn_fg_color, t(error));
                    }
                });
        }
    }
}

impl Manager {
    pub(crate) fn take_scan_request(&mut self) -> Option<(u64, Value)> {
        let batch = &mut self.batch;
        let (op, request) = match batch.phase {
            Phase::Ready => {
                let target = &batch.targets[batch.finished];
                if self.catalog.busy
                    || !self.catalog.discovered
                    || self.saving_paths
                    || !self.folders.available()
                    || self.folders.stale
                    || !self.catalog.modules.iter().any(|m| {
                        same_module(target, m)
                            && if batch.retry_timeouts {
                                timed_out(m)
                            } else {
                                pending(m)
                            }
                    })
                {
                    batch.phase = Phase::Stopped(CHANGED.into());
                    return None;
                }
                (
                    "scan_plugin",
                    json!({"op":"scan_plugin", "id":target.id, "fingerprint":target.fingerprint}),
                )
            }
            Phase::Poll(_) if batch.cancelled && batch.scan_id.is_some() => (
                "cancel_plugin_scan",
                json!({"op":"cancel_plugin_scan","scan_id":batch.scan_id.take()}),
            ),
            Phase::Poll(due) if Instant::now() >= due => {
                ("list_plugins", json!({"op":"list_plugins"}))
            }
            _ => return None,
        };
        let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
        batch.phase = Phase::Waiting(ticket, op);
        Some((ticket, request))
    }

    pub(crate) fn scan_send_failed(&mut self, ticket: u64, error: String) {
        if matches!(self.batch.phase, Phase::Waiting(id, _) if id == ticket) {
            self.batch.phase = Phase::Stopped(error);
            self.next_poll = Some(Instant::now());
        }
    }

    pub(crate) fn scan_reply(&mut self, ticket: u64, op: &str, reply: &Value) {
        if !matches!(self.batch.phase, Phase::Waiting(id, expected) if id == ticket && expected == op)
        {
            return;
        }
        // A busy rejection belongs to another job. Only successful commands
        // may advance this batch to a ticketed poll.
        if reply["ok"] != true {
            self.scan_send_failed(ticket, reply["error"].as_str().unwrap_or(INVALID).into());
            return;
        }
        if op == "cancel_plugin_scan" {
            self.batch.aborted = reply["result"]["cancelled"] == true;
            self.batch.phase = Phase::Poll(Instant::now());
            return;
        }
        if op == "scan_plugin" {
            self.batch.scan_id = reply["result"]["scan_id"].as_str().map(str::to_owned);
        }
        self.receive(op, reply);
        self.batch.result(&self.catalog);
    }
}

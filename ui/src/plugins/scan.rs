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

pub(super) fn no_processors(m: &PluginModule) -> bool {
    matches!(m.source, PluginSource::Cache | PluginSource::Factory)
        && m.classes.is_empty()
        && m.duplicates.is_empty()
        && m.error.is_none()
}

pub(super) fn problem(m: &PluginModule) -> bool {
    m.error.is_some() || !scannable(m) || no_processors(m)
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
        let id = targets.iter().fold(ui.id().with("batch-scan"), |id, m| {
            id.with((&m.id, &m.fingerprint, m.format, &m.path))
        });
        ui.push_id(id, |ui| {
            let label = format!(
                "{} ({})",
                tr(zh, "Scan visible pending modules"),
                targets.len()
            );
            if ui.add_enabled(enabled, Button::new(label)).clicked() {
                *self = Self {
                    targets: targets.iter().copied().cloned().collect(),
                    phase: Phase::Ready,
                    ..Default::default()
                };
            }
        });
    }

    fn cancel(&mut self) {
        self.cancelled = true;
        // The engine has no abort operation. Drain an accepted job, but
        // never dispatch another native request after cancellation.
        if matches!(self.phase, Phase::Ready) {
            self.phase = Phase::Done;
        }
    }

    fn result(&mut self, catalog: &PluginCatalog) {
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
        if let Some(error) = &module.error {
            self.failures.push((self.finished, error.clone()));
        } else if no_processors(module) {
            self.failures.push((self.finished, EMPTY.into()));
        }
        self.finished += 1;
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
            _ if self.cancelled => "Finishing current scan…",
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
            .on_hover_text(&target.path);
        }
        if let Phase::Stopped(reason) = &self.phase {
            ui.colored_label(ui.visuals().warn_fg_color, t(reason));
        }
        if !self.failures.is_empty() {
            egui::CollapsingHeader::new(format!(
                "{} ({})",
                t("Scan failures"),
                self.failures.len()
            ))
            .id_salt("batch-scan-failures")
            .show(ui, |ui| {
                for (index, error) in &self.failures {
                    ui.label(&self.targets[*index].path);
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
                    || !self
                        .catalog
                        .modules
                        .iter()
                        .any(|m| same_module(target, m) && pending(m))
                {
                    batch.phase = Phase::Stopped(CHANGED.into());
                    return None;
                }
                (
                    "scan_plugin",
                    json!({"op":"scan_plugin", "id":target.id, "fingerprint":target.fingerprint}),
                )
            }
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
        self.receive(op, reply);
        self.batch.result(&self.catalog);
    }
}

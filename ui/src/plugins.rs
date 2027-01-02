//! Window-local controls. The engine verifies the desktop and each scan target.
mod chain_presets;
mod devices;
pub(crate) mod diagnostic;
pub(crate) mod editor_keys;
mod folders;
mod hosts;
mod native;
pub(crate) mod parameters;
pub(crate) mod parts;
pub(crate) mod placement;
pub(crate) use placement::{format_priority, format_priority_changed};
mod scan;
pub(crate) const AU_SCAN: &str = "In Settings → Plug-ins, discover the Audio Unit and choose Scan. A successful scan is required before startup.";
use crate::tr;
use egui::{Button, CollapsingHeader, TextEdit, Ui};
pub(crate) use folders::folder_error;
pub(crate) use scan::is_scan_ticket;
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use velto_protocol::plugins::{PluginCatalog, PluginModule, PluginSource};

#[derive(Default, PartialEq)]
enum Startup {
    #[default]
    Initial,
    WaitingForList,
    Restore,
    #[cfg(all(windows, target_arch = "x86_64"))]
    Restoring,
    Done,
}

fn needs_startup(result: &Value) -> bool {
    result["can_discover"] == true
        && result["busy"] == false
        && result["discovered"] == false
        && result["error"].is_null()
        && result["modules"].as_array().is_some_and(Vec::is_empty)
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn device_startup(reply: &Value) -> Option<Value> {
    if !needs_startup(&reply["result"]) {
        return None;
    }
    let mut folders = folders::Folders::default();
    folders.receive("list_plugins", reply);
    folders.startup_discovery()
}

#[derive(Default)]
pub struct Manager {
    catalog: Arc<PluginCatalog>,
    startup: Startup,
    folders: folders::Folders,
    pub(crate) saving_paths: bool,
    devices: devices::Devices,
    chain_presets: chain_presets::Panel,
    formats: placement::Formats,
    check_formats: bool,
    wrapper_hosts: hosts::WrapperHosts,
    pub(crate) parameters: parameters::Editor,
    query: String,
    problems: bool,
    pending_only: bool,
    batch: scan::Batch,
    manual_scan: Option<String>,
    next_poll: Option<Instant>,
}

impl Manager {
    #[cfg(test)]
    pub(crate) fn publish_catalog(&self, ctx: &egui::Context, online: bool) {
        self.publish_for_desktop(ctx, online, &crate::Desktop::default());
    }

    pub(crate) fn publish_for_desktop(
        &self,
        ctx: &egui::Context,
        online: bool,
        desktop: &crate::Desktop,
    ) {
        placement::publish_with_options(
            ctx,
            online.then_some(&self.catalog),
            desktop.extra.get("plugin_products"),
            &self.formats,
            placement::format_order(desktop),
        );
    }

    pub(crate) fn product_settings(&self, ui: &mut Ui, desktop: &mut crate::Desktop, zh: bool) {
        placement::settings(ui, desktop, &self.catalog, zh);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(crate) fn device_should_poll(&mut self) -> bool {
        // Let only one queue send startup. During a folder edit, read once
        // more without restoring against a version the desktop may replace.
        std::mem::replace(&mut self.startup, Startup::Done) == Startup::Restoring
            || self.saving_paths
            || self.folders.stale
            || self.folders.changed()
    }

    fn catalog_request(&mut self, tools: &[Value]) -> Option<Value> {
        if self.batch.active() {
            return None;
        }
        if self.startup == Startup::Restore {
            self.startup = Startup::Done;
            if !self.saving_paths && tools.iter().any(|t| t["name"] == "discover_plugins") {
                let request = self.folders.startup_discovery()?;
                #[cfg(all(windows, target_arch = "x86_64"))]
                {
                    self.startup = Startup::Restoring;
                }
                return Some(request);
            }
        }
        if (self.startup == Startup::Initial
            || self.next_poll.is_some_and(|at| at <= Instant::now()))
            && tools.iter().any(|t| t["name"] == "list_plugins")
        {
            if self.startup == Startup::Initial {
                self.startup = Startup::WaitingForList;
            }
            self.next_poll = self
                .catalog
                .busy
                .then(|| Instant::now() + Duration::from_secs(2));
            // Once cached rows are visible, poll only for completion. The
            // terminal reply is always complete, even after a reconnect.
            if cfg!(all(windows, target_arch = "x86_64"))
                && self.catalog.busy
                && self.catalog.modules.is_empty()
            {
                return Some(json!({"op":"list_plugins","include_preview":true}));
            }
            return Some(json!({"op":"list_plugins"}));
        }
        None
    }

    pub fn receive(&mut self, op: &str, reply: &Value) {
        if self.chain_presets.receive(op, reply) {
            return;
        }
        if op == "cancel_plugin_scan" {
            if reply["ok"] == true {
                self.manual_scan = None;
            }
            self.next_poll = Some(Instant::now());
            return;
        }
        if matches!(op, "list_plugin_hosts" | "control_plugin_host") {
            if op == "list_plugin_hosts"
                && (reply["ok"] != true || !reply["result"]["formats"].is_object())
            {
                self.formats.failed();
            }
            self.observe_wrapper_hosts(reply);
            self.host_status(op, reply);
            return;
        }
        if op == "control_plugin_editor" {
            self.devices.changed();
            return;
        }
        if op == "list_plugin_devices" {
            self.observe_wrapper_editors(reply);
            self.devices.receive(reply);
            return;
        }
        if !matches!(
            op,
            "list_plugins" | "discover_plugins" | "scan_plugin" | "set_plugin_paths"
        ) {
            return;
        }
        if op == "set_plugin_paths" {
            self.saving_paths = false;
        }
        self.folders.receive(op, reply);
        // Only the initial desktop list can initiate discovery. Polls, explicit
        // refreshes and failed scans must never restart it.
        let first = std::mem::replace(&mut self.startup, Startup::Done) == Startup::WaitingForList;
        if reply["ok"] == true {
            if let Ok(mut catalog) =
                serde_json::from_value::<PluginCatalog>(reply["result"].clone())
            {
                catalog.modules.retain(|module| module.format.can_add());
                if first && op == "list_plugins" && needs_startup(&reply["result"]) {
                    self.startup = Startup::Restore;
                }
                if catalog.busy && op != "set_plugin_paths" {
                    if op == "scan_plugin" && !self.batch.active() {
                        self.manual_scan = reply["result"]["scan_id"].as_str().map(str::to_owned);
                    }
                    // A background check may publish restored entries before
                    // it finishes. Keep them read-only and continue polling.
                    if cfg!(all(windows, target_arch = "x86_64"))
                        && op == "list_plugins"
                        && self.catalog.modules.is_empty()
                        && !catalog.modules.is_empty()
                    {
                        self.catalog = Arc::new(catalog);
                    } else if !self.catalog.busy || self.catalog.error.is_some() {
                        let current = Arc::make_mut(&mut self.catalog);
                        current.busy = true;
                        current.error = None;
                    }
                } else {
                    self.check_formats = catalog.discovered
                        && catalog.error.is_none()
                        && catalog
                            .modules
                            .iter()
                            .any(|m| !m.classes.is_empty() && m.error.is_none());
                    if self.check_formats {
                        self.formats.pending();
                    }
                    self.manual_scan = None;
                    self.catalog = Arc::new(catalog);
                    self.devices = Default::default();
                    self.parameters = Default::default();
                }
            } else {
                self.catalog = Arc::new(PluginCatalog {
                    error: Some("Invalid plug-in catalog response.".into()),
                    ..Default::default()
                });
            }
        } else {
            let catalog = Arc::make_mut(&mut self.catalog);
            catalog.error = reply["error"].as_str().map(str::to_owned);
            catalog.busy = reply["code"] == "busy";
        }
        self.next_poll = self
            .catalog
            .busy
            .then(|| Instant::now() + Duration::from_millis(400));
    }

    pub fn draw(&mut self, ui: &mut Ui, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let scanning = self.batch.active();
        let busy = self.catalog.busy || self.saving_paths || scanning;
        let mut request = self.folders.draw(ui, busy, zh);
        ui.horizontal_wrapped(|ui| {
            ui.strong(if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
                "VST2 + VST3 + CLAP + AUv2 + AUv3  /  macOS arm64"
            } else if cfg!(all(windows, target_arch = "x86_64")) {
                "VST2 + VST3 + CLAP  /  Windows x64"
            } else {
                "VST2 + VST3 + CLAP"
            });
            if ui
                .add_enabled(
                    !busy && !self.folders.scan_blocked(),
                    Button::new(t("Discover plug-ins")),
                )
                .clicked()
            {
                request = self.folders.discover();
            }
            if ui
                .add_enabled(!scanning, Button::new(t("Refresh list")))
                .clicked()
            {
                request = Some(json!({"op":"list_plugins"}));
            }
        });
        if busy && !scanning {
            ui.horizontal_wrapped(|ui| {
                if let Some(id) = &self.manual_scan
                    && ui
                        .push_id(id, |ui| ui.button(t("Cancel scan")))
                        .inner
                        .clicked()
                {
                    request = Some(json!({"op":"cancel_plugin_scan","scan_id":id}));
                }
                ui.spinner();
                ui.label(t("Waiting for plug-in results"));
            });
        }
        if !self.folders.available() {
            ui.weak(t("Discovery searches VST2, VST3, and CLAP paths. Folders specified at launch replace the defaults."));
        }
        ui.weak(t(if cfg!(target_os = "macos") {
            "Connected clients can see file paths and registration metadata. Default discovery includes AUv2 and AUv3 unless launch folders are specified. Scanning executes code with your macOS privileges in a separate process. Only scan plug-ins you trust."
        } else {
            "Connected clients can see results and file paths. Discovery only reads files. Scanning runs each selected module in a separate process with your Windows privileges. Only scan modules you trust."
        }));
        if let Some(error) = &self.catalog.error {
            ui.colored_label(ui.visuals().warn_fg_color, folder_error(error));
        }
        let modules = &self.catalog.modules;
        let index =
            placement::index(ui.ctx()).filter(|index| Arc::ptr_eq(&index.catalog, &self.catalog));
        let scan_enabled = self.catalog.discovered && !busy && !self.folders.scan_blocked();
        self.batch.progress(ui, zh);
        if self.catalog.discovered {
            let count: usize = modules.iter().map(|m| m.classes.len()).sum();
            let issues = modules.iter().filter(|m| scan::problem(m)).count();
            let pending = modules.iter().filter(|m| scan::pending(m)).count();
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.query)
                        .desired_width(175.)
                        .hint_text(t("Find name, path or class ID")),
                );
                ui.label(format!("{} {count}", t("Identified processors")));
                if ui
                    .toggle_value(
                        &mut self.pending_only,
                        format!("{} ({pending})", t("Pending scan")),
                    )
                    .clicked()
                {
                    self.problems = false;
                }
                if ui
                    .toggle_value(&mut self.problems, format!("{} ({issues})", t("Problems")))
                    .clicked()
                {
                    self.pending_only = false;
                }
            });
            scan::overview(ui, modules, zh);
            if modules.is_empty() {
                if cfg!(all(windows, target_arch = "x86_64"))
                    && !busy
                    && !self.folders.scan_blocked()
                    && self.catalog.error.is_none()
                {
                    ui.label(t("Choose Discover plug-ins to search the enabled folders."));
                } else {
                    ui.label(t("No plug-in modules found"));
                }
            }
        }
        let filter = self.query.trim().to_lowercase();
        let matches = |s: &str| s.to_lowercase().contains(&filter);
        let visible = modules.iter().enumerate().filter(|(_, m)| {
            (!self.problems || scan::problem(m))
                && (!self.pending_only || scan::pending(m))
                && (filter.is_empty()
                    || matches(&m.path)
                    || m.classes
                        .iter()
                        .any(|c| matches(&c.name) || matches(&c.vendor) || matches(&c.cid))
                    || m.duplicates.iter().any(|id| matches(id)))
        });
        if self.catalog.discovered && !scanning {
            let targets = visible
                .clone()
                .filter_map(|(_, m)| scan::pending(m).then_some(m))
                .collect::<Vec<_>>();
            self.batch
                .button(ui, &targets, scan_enabled, self.folders.available(), zh);
            let timeouts = visible
                .clone()
                .filter_map(|(_, m)| scan::timed_out(m).then_some(m))
                .collect::<Vec<_>>();
            if !timeouts.is_empty() {
                ui.weak(t(
                    "Each scan allows 30 seconds. Retrying a timeout allows 60 seconds per module.",
                ));
                if self.folders.available() {
                    self.batch.button(ui, &timeouts, scan_enabled, true, zh);
                }
            }
        }
        for (i, m) in visible {
            ui.separator();
            if row(ui, m, index.as_deref(), i, scan_enabled, zh) {
                request = Some(json!({"op":"scan_plugin","id":m.id,"fingerprint":m.fingerprint}));
            }
        }
        request
    }
}

fn row(
    ui: &mut Ui,
    m: &PluginModule,
    index: Option<&placement::Index>,
    i: usize,
    scan_enabled: bool,
    zh: bool,
) -> bool {
    let t = |s: &str| tr(zh, s);
    let title = m
        .classes
        .first()
        .filter(|_| m.format.is_audio_unit())
        .map(|c| c.name.as_str())
        .unwrap_or_else(|| m.path.rsplit(['\\', '/']).next().unwrap_or_default());
    let label = match m.source {
        PluginSource::File => "File",
        PluginSource::ModuleInfo => "Metadata",
        PluginSource::Factory => "Factory",
        PluginSource::Cache => "Cached result",
    };
    let mut scan = false;
    // A refresh between press and release must not authorize a replacement.
    let id = (&m.id, &m.fingerprint, m.format, &m.path, scan::action(m));
    ui.push_id(id, |ui| {
        ui.horizontal_wrapped(|ui| {
            if scan::scannable(m) {
                scan = ui
                    .add_enabled(scan_enabled, Button::new(t(scan::action(m))))
                    .clicked();
            } else {
                ui.weak(t("Cannot scan"));
            }
            ui.strong(title)
                .on_hover_text(crate::widgets::display_path(&m.path));
            ui.weak(m.format.key().to_ascii_uppercase());
            ui.weak(t(label));
            if scan::pending(m) {
                ui.strong(t("Pending scan"));
            } else if scan::no_processors(m) {
                ui.weak(t("No processors found"));
            }
        });
        if m.format.is_audio_unit() {
            ui.weak(t("The AudioComponents identifier is a macOS registration. SHA-256 covers the version, description and name only. It cannot verify executable code. Scanning runs code."));
        }
        scan::assessment(ui, m, index, i, zh);
        let names = m
            .classes
            .iter()
            .take(2)
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let heading = if m.classes.len() > 2 {
            format!("{names}  +{}", m.classes.len() - 2)
        } else if names.is_empty() {
            t("Details")
        } else {
            names
        };
        CollapsingHeader::new(heading)
            .id_salt("details")
            .show(ui, |ui| {
                ui.label(crate::widgets::display_path(&m.path));
                if let Some(hash) = &m.fingerprint {
                    ui.monospace(format!("SHA-256  {hash}"));
                }
                for (j, c) in m.classes.iter().enumerate() {
                    ui.label(format!("{}  ·  {}", c.name, c.vendor));
                    ui.monospace(&c.cid);
                    if m.classes.len() > 1
                        && let Some(index) = index
                    {
                        scan::preflight(ui, index.version((i, j)), zh);
                    }
                }
                for id in &m.duplicates {
                    ui.weak(format!("{}  ·  {id}", t("Duplicate class")));
                }
            });
    });
    scan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Studio, editor::live_tests::click};
    use egui::Context;

    #[test]
    fn plug_in_controls_send_only_public_requests() {
        let ctx = Context::default();
        let mut studio = Studio {
            doc: Some(Box::new(Document {
                file: "mock.velto".into(),
                revision: 1,
                project: None,
                source: String::new(),
                error: None,
            })),
            ..Default::default()
        };
        studio.settings.open = true;
        assert!(click(&ctx, &mut studio, 0, "Plug-ins").is_none());
        assert_eq!(
            click(&ctx, &mut studio, 0, "Discover plug-ins"),
            Some(json!({"op":"discover_plugins"}))
        );
        studio.settings.plugins.receive(
            "list_plugins",
            &json!({"ok":true,"result":{
                "busy":false,"discovered":true,"error":null,"modules":[{
                    "id":"module","format":"vst3","fingerprint":"digest","source":"file","path":"Fixture.vst3",
                    "classes":[],"duplicates":[],"error":null
                }]
            }}),
        );
        assert_eq!(
            click(&ctx, &mut studio, 0, "Scan"),
            Some(json!({"op":"scan_plugin","id":"module","fingerprint":"digest"}))
        );
        assert_eq!(
            click(&ctx, &mut studio, 0, "Refresh list"),
            Some(json!({"op":"list_plugins"}))
        );
    }
}

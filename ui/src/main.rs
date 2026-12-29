#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod arrangement;
mod audio_recording;
mod beat_grid;
mod build_info;
mod collaboration;
mod cursor;
mod curves;
mod custom_panels;
mod detached;
mod devices;
mod editor;
mod exports;
mod extensions;
#[cfg(test)]
mod gui_benchmark;
mod icon;
mod keyboard;
mod lane_divider;
mod layout;
mod media;
mod midi_learn;
mod midi_ports;
mod mouse;
mod music_controls;
mod notifications;
mod package_controls;
mod panels;
mod patchbay;
mod playhead;
mod plugin_launch;
mod plugins;
mod preferences;
mod remote;
mod resources;
mod sessions;
mod steps;
mod tap_tempo;
mod theme;
mod time_map;
mod widgets;
mod workbench;

use actions::Action;
use arrangement::Canvas;
use editor::{Draft, Palette};
use egui::*;
use layout::{Interaction, Op, Panel, Side};
use notifications::Origin;
use preferences::{Desktop, Preferences};
use remote::{Event, Remote};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::LazyLock,
    time::{Duration, Instant},
};
use velto_protocol::{DEFAULT_PORT, Document, Status};

fn tr(zh: bool, key: &str) -> String {
    static ZH: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
        let mut table = HashMap::new();
        for text in [
            include_str!("../../assets/locales/zh-CN.json"),
            include_str!("../../assets/locales/sessions.zh-CN.json"),
            include_str!("../../assets/locales/collaboration.zh-CN.json"),
            include_str!("../../assets/locales/managed-new.zh-CN.json"),
            include_str!("../../assets/locales/package-controls.zh-CN.json"),
            include_str!("../../assets/locales/theme.zh-CN.json"),
            include_str!("../../assets/locales/editor.zh-CN.json"),
            include_str!("../../assets/locales/canvas.zh-CN.json"),
            include_str!("../../assets/locales/key-map.zh-CN.json"),
            include_str!("../../assets/locales/curves.zh-CN.json"),
            include_str!("../../assets/locales/steps.zh-CN.json"),
            include_str!("../../assets/locales/extensions.zh-CN.json"),
            include_str!("../../assets/locales/keyboard.zh-CN.json"),
            include_str!("../../assets/locales/presets.zh-CN.json"),
            include_str!("../../assets/locales/exports.zh-CN.json"),
            include_str!("../../assets/locales/panels.zh-CN.json"),
            include_str!("../../assets/locales/music-controls.zh-CN.json"),
            include_str!("../../assets/locales/time-map.zh-CN.json"),
            include_str!("../../assets/locales/media.zh-CN.json"),
            include_str!("../../assets/locales/resources.zh-CN.json"),
            include_str!("../../assets/locales/midi-ports.zh-CN.json"),
            include_str!("../../assets/locales/plugins.zh-CN.json"),
            include_str!("../../assets/locales/plugin-placement.zh-CN.json"),
            include_str!("../../assets/locales/devices.zh-CN.json"),
            include_str!("../../assets/locales/midi-recording.zh-CN.json"),
            include_str!("../../assets/locales/midi-learn.zh-CN.json"),
            include_str!("../../assets/locales/mouse.zh-CN.json"),
            include_str!("../../assets/locales/notifications.zh-CN.json"),
            include_str!("../../assets/locales/routing.zh-CN.json"),
        ] {
            table.extend(
                serde_json::from_str::<HashMap<String, String>>(text)
                    .expect("Invalid locale resource"),
            );
        }
        table
    });
    if zh && let Some(s) = ZH.get(key) {
        s.clone()
    } else {
        key.to_owned()
    }
}

fn style(ctx: &Context) {
    theme::install_fonts(ctx);
    theme::Theme::default().apply(ctx);
}

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let port = match args.next().as_deref() {
        None => DEFAULT_PORT,
        Some("--build-info") if args.len() == 0 => {
            println!("{}", velto_protocol::build_info());
            return Ok(());
        }
        Some("--port") => args
            .next()
            .and_then(|s| s.parse().ok())
            .filter(|p| *p > 0)
            .unwrap_or_else(|| {
                eprintln!("Expected a port between 1 and 65535");
                std::process::exit(1)
            }),
        _ => {
            println!("velto-ui [--port 47351] | velto-ui --build-info");
            return Ok(());
        }
    };
    let options = eframe::NativeOptions {
        viewport: icon::viewport()
            .with_title(build_info::title(false, None))
            .with_inner_size([1360., 850.])
            .with_min_inner_size([780., 540.]),
        ..Default::default()
    };
    let private = args.next().as_deref() == Some("--editor-bindings");
    detached::run_native(
        "Velto",
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            icon::install_taskbar_icon(cc);
            style(&cc.egui_ctx);
            let mut studio = Studio::default();
            #[cfg(windows)]
            studio
                .settings
                .packages
                .desktop_started(&cc.egui_ctx, private);
            studio.extensions.keyboard.connect(port, private);
            Ok(Box::new(Application {
                studio,
                editor_bindings: private.then(plugins::editor_keys::DesktopPipe::connect),
                remote: Remote::start_with_desktop(port, private),
                last_save: Instant::now(),
            }))
        }),
    )
}
struct Application {
    studio: Studio,
    editor_bindings: Option<plugins::editor_keys::DesktopPipe>,
    remote: Remote,
    last_save: Instant,
}
impl eframe::App for Application {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let s = &mut self.studio;
        s.receive(&self.remote);
        if let Some(title) = s.pending_title.take() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Title(title));
        }
        if s.applied != Some(s.desktop.theme.base) {
            s.desktop.theme.apply(ui.ctx());
            ui.reset_style();
            s.applied = Some(s.desktop.theme.base);
        }
        let request = CentralPanel::default()
            .frame(Frame::new().fill(s.desktop.theme.bg))
            .show(ui, |ui| s.draw(ui, self.remote.port))
            .inner;
        if let Some(pipe) = &self.editor_bindings {
            pipe.poll(ui.ctx(), s);
        }
        // Keep the focused window in the engine's bounded sync list.
        const MAX_SYNC_VIEWS: usize = 10;
        if s.views.len() > MAX_SYNC_VIEWS
            && let Some(i) = s.views.iter().position(|v| v["windowFocus"] == true)
            && i >= MAX_SYNC_VIEWS
        {
            s.views.swap(MAX_SYNC_VIEWS - 1, i);
        }
        self.remote
            .publish(&s.views[..s.views.len().min(MAX_SYNC_VIEWS)]);
        if s.offline.is_none() {
            if let Some(cmd) = request {
                let preparing = cmd["op"] == "prepare_media";
                let collection = workbench::Collection::handles(&cmd);
                let operation = cmd["op"].as_str().unwrap_or_default().to_owned();
                let saving_paths = cmd["op"] == "set_plugin_paths";
                if let Err(e) = s.send_ui_command(&self.remote, cmd) {
                    s.settings
                        .session_response(&operation, &json!({"ok":false,"error":e}));
                    s.resources.cancel_review();
                    s.fail_from(e, Some(s.notifications.command_origin));
                } else if preparing {
                    s.preparation.busy = true;
                } else if collection {
                    s.collection.pending = true;
                } else if saving_paths {
                    s.settings.plugins.saving_paths = true;
                }
            }
            s.poll_plugin_launches(&self.remote);
            if let Some(cmd) = s.preparation.take_request()
                && let Err(e) = self.remote.media_query(cmd)
            {
                s.preparation.receive(&json!({"ok":false,"error":e}));
            }
            s.midi_frame(ui.ctx(), &self.remote);
            if let Some((ticket, cmd)) = s.settings.plugins.take_scan_request()
                && let Err(error) = self.remote.plugin_status(cmd, Some(ticket))
            {
                s.settings.plugins.scan_send_failed(ticket, error);
            }
            s.settings.ports.poll(
                Instant::now(),
                s.doc.as_ref().and_then(|doc| doc.project.as_ref()),
                s.in_flight.is_some(),
                |cmd| self.remote.midi_port(cmd),
            );
            if let Some(cmd) = s.settings.plugins.take_status_request(&s.palette.tools)
                && let Err(error) = self.remote.plugin_status(cmd, None)
            {
                s.fail(error);
            }
            let parameters = &mut s.settings.plugins.parameters;
            if let Some((ticket, cmd)) = parameters.take_request()
                && let Err(error) = self.remote.plugin_parameters(ticket, cmd)
            {
                parameters.fail(error);
            }
            if let Some((ticket, cmd)) = s.curves.take_transfer_request()
                && let Err(e) = self.remote.curve_request(cmd, ticket)
            {
                s.curves.abort_transfer();
                s.fail(e);
            }
            if let Some((ticket, cmd)) = s.clip_editor.take_preview()
                && let Err(e) = self.remote.media_preview(ticket, cmd)
            {
                s.clip_editor.fail(e);
            }
            if let Some((ticket, cmd)) = s.resources.take_request()
                && let Err(e) = self.remote.resources(ticket, cmd)
            {
                s.resources.fail(e);
            }
            s.canvas.waveforms.request(&self.remote);
            if s.can_save()
                && !ui.input(|i| i.pointer.any_down())
                && self.last_save.elapsed() > Duration::from_millis(350)
            {
                let desired = s.desktop.clone();
                match self.remote.save_desktop(&desired, &s.settings_version) {
                    Ok(()) => s.in_flight = Some(desired),
                    Err(e) => s.fail(e),
                }
                self.last_save = Instant::now();
            }
        }
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if s.state.playing { 16 } else { 60 }));
    }
}
#[derive(Default)]
struct Studio {
    controller: midi_learn::Controller,
    panel_editor: custom_panels::Editor,
    extensions: extensions::Extensions,
    tap: tap_tempo::Preview,
    note_clipboard: Option<velto_protocol::note_clipboard::NoteClipboard>,
    time_map: Option<time_map::Editor>,
    media: media::Browser,
    preparation: media::Preparation,
    clip_editor: media::Editor,
    resources: resources::Manager,
    plugin_launches: plugin_launch::Launches,
    focus: Option<Panel>,
    views: Vec<Value>,
    settings: Preferences,
    desktop: Desktop,
    saved: Option<Desktop>,
    desktop_id: Option<u64>,
    settings_version: String,
    in_flight: Option<Desktop>,
    applied: Option<theme::Theme>,
    doc: Option<Box<Document>>,
    state: Status,
    playhead: playhead::Playhead,
    draft: Draft,
    palette: Palette,
    canvas: Canvas,
    curves: curves::Editor,
    dock: Interaction,
    dock_preferences: Option<Box<Desktop>>,
    detached: detached::Windows,
    offline: Option<String>,
    pending_title: Option<String>,
    notifications: notifications::Notifications,
    notice: String,
    error: bool,
    file_action: Option<Action>,
    file_path: String,
    collection: workbench::Collection,
    exports: exports::Dialog,
    template_ids: Option<Vec<String>>,
    backups: Option<Vec<velto_protocol::BackupInfo>>,
    file_id: String,
    file_revision: u64,
}
impl Studio {
    fn fail(&mut self, s: String) {
        self.fail_from(s, None);
    }
    fn fail_from(&mut self, s: String, origin: Option<Origin>) {
        self.notifications.post(&s, true, origin);
        self.notice = s;
        self.error = true;
    }
    fn can_save(&self) -> bool {
        self.settings.error.is_none()
            && !self.settings.ports.saving()
            && self.in_flight.is_none()
            && self.saved.as_ref().is_some_and(|d| *d != self.desktop)
    }
    fn receive(&mut self, remote: &Remote) {
        while let Some(event) = remote.receive() {
            match event {
                Event::Preferences {
                    tools,
                    build,
                    settings_version,
                    zh,
                    file,
                    error,
                    desktop,
                    backups,
                    backup_error,
                    recent,
                } => {
                    self.pending_title = Some(build_info::title(zh, Some(&build)));
                    if let Some(tools) = tools {
                        self.preparation = media::Preparation::from_catalog(&tools);
                        self.palette.tools = tools;
                    }
                    self.settings.zh = zh;
                    self.settings_version = settings_version;
                    self.settings.file = file;
                    self.settings.recent = recent;
                    self.settings.error = error;
                    self.settings.backup_error = backup_error;
                    self.settings.load_backups(backups);
                    self.desktop_id = Some(velto_protocol::keyboard::editor::settings_id(&desktop));
                    match Desktop::load(desktop) {
                        Ok(d) => {
                            if self.saved.as_ref() != Some(&d) && self.in_flight.is_none() {
                                if self.saved.as_ref().is_some_and(|old| *old != self.desktop)
                                    && self.desktop != d
                                {
                                    self.fail(tr(zh, "Settings changed elsewhere. The latest settings were reloaded."));
                                }
                                if d.midi_bindings != self.desktop.midi_bindings {
                                    self.controller = Default::default();
                                    self.settings.learn = Default::default();
                                }
                                if d.keys != self.desktop.keys
                                    || d.layers != self.desktop.layers
                                    || d.keymaps != self.desktop.keymaps
                                {
                                    self.extensions.keyboard.reload();
                                    self.extensions.clear_pending();
                                    self.settings.keyboard = Default::default();
                                }
                                self.desktop = d.clone();
                                self.saved = Some(d);
                            }
                        }
                        Err(e) => {
                            self.extensions.keyboard.reload();
                            self.extensions.clear_pending();
                            self.settings.error = Some(e);
                            self.saved = None;
                        }
                    }
                }
                Event::Automation(meta) => self.automation(meta),
                Event::MidiPorts(ports) => self.settings.ports.update(ports),
                Event::MidiPortReply(reply) => self.settings.ports.port_reply(reply),
                Event::MidiRead(at, reply) => self.controller.receive(at, reply),
                Event::Offline(msg) => {
                    if self.offline.is_none() || self.pending_title.is_some() {
                        self.pending_title = Some(build_info::title(self.settings.zh, None));
                    }
                    self.canvas.waveforms = Default::default();
                    self.collection.disconnect();
                    self.settings.sync_session(None, &Value::Null);
                    self.playhead = Default::default();
                    self.settings.plugins = Default::default();
                    self.plugin_launches.clear();
                    self.settings.devices = Default::default();
                    self.media = Default::default();
                    self.preparation = Default::default();
                    self.clip_editor.cancel();
                    self.controller = Default::default();
                    self.settings.learn.cancel();
                    self.resources = Default::default();
                    self.tap = Default::default();
                    self.settings.ports = Default::default();
                    self.extensions.clear_pending();
                    self.extensions.keyboard.reload();
                    self.curves.cancel();
                    self.curves.abort_transfer();
                    self.offline = Some(msg);
                    self.in_flight = None;
                }
                Event::ProjectSession(id, package) => {
                    self.settings.sync_session(id.as_deref(), &package);
                    self.collection.managed = id.is_some();
                    self.collection.set_package(package);
                }
                Event::Snapshot(received, doc, status, generation) => {
                    self.offline = None;
                    self.state = *status;
                    if let Some(doc) = doc {
                        self.playhead = Default::default();
                        self.canvas.clear_previews();
                        if self.doc.as_ref().is_some_and(|old| {
                            old.file != doc.file
                                || old.project.as_ref().map(|p| &p.id)
                                    != doc.project.as_ref().map(|p| &p.id)
                        }) {
                            self.settings.plugins = Default::default();
                        }
                        if self.doc.as_ref().is_some_and(|d| d.file != doc.file) {
                            self.media = Default::default();
                            self.extensions.keyboard.reload();
                            self.extensions.clear_pending();
                            self.canvas = Canvas::default();
                            self.curves = curves::Editor::default();
                        }
                        self.clip_editor.cancel();
                        self.plugin_launches.snapshot(&doc);
                        self.draft.update(&doc);
                        self.doc = Some(doc);
                        self.error = false;
                        self.notice.clear();
                    }
                    self.canvas.waveforms.sync(self.doc.as_deref(), generation);
                    if let Some(project) = self.doc.as_ref().and_then(|d| d.project.as_ref()) {
                        self.playhead.observe(received, project, &self.state);
                    }
                }
                Event::DeskSaved(reply) => {
                    let sent = self.in_flight.take();
                    if reply["ok"] == true {
                        if let Some(version) = reply["result"]["settings_version"].as_str() {
                            self.settings_version = version.to_owned();
                        }
                        self.saved = sent;
                    } else {
                        self.resources.cancel_review();
                        self.saved = None;
                        self.fail(
                            reply["error"]
                                .as_str()
                                .unwrap_or("Preferences were not saved")
                                .to_owned(),
                        );
                        self.settings.error = Some(
                            reply["error"]
                                .as_str()
                                .unwrap_or("Preferences were not saved")
                                .into(),
                        );
                    }
                }
                Event::Resources(ticket, reply) => self.resources.receive(ticket, reply),
                Event::PluginParameters(ticket, reply) => {
                    self.settings.plugins.parameters.receive(ticket, reply)
                }
                Event::PluginStatus(None, op, reply) => self.settings.plugins.receive(&op, &reply),
                Event::PluginStatus(Some(ticket), op, reply) if plugins::is_scan_ticket(ticket) => {
                    self.settings.plugins.scan_reply(ticket, &op, &reply);
                }
                Event::PluginStatus(Some(ticket), op, reply) => {
                    self.plugin_launch_reply(ticket, &op, &reply);
                }
                Event::CurveTransfer(ticket, reply) => self.curves.transfer_response(ticket, reply),
                Event::MediaPreview(ticket, reply) => self.clip_editor.receive(ticket, reply),
                Event::MediaQuery(reply) => self.preparation.receive(&reply),
                Event::MediaPeaks(ticket, page) => self.canvas.waveforms.receive(ticket, page),
                Event::Response(op, reply, origin, placement) => {
                    if let Some(ticket) = placement {
                        self.plugin_launches
                            .edited(ticket, self.doc.as_deref(), &reply);
                    }
                    if op == "new_from_template" {
                        self.template_reply(&reply);
                    }
                    self.collection_reply(&op, &reply);
                    self.settings.session_response(&op, &reply);
                    if op == "prepare_media" {
                        self.preparation.completed(&reply);
                        if reply["ok"] == true {
                            self.canvas.waveforms = Default::default();
                        }
                    }
                    if op == "seek" && reply["ok"] == true {
                        self.playhead = Default::default();
                    }
                    if op == "edit_curves" && reply["ok"] != true {
                        self.curves.rejected(&reply);
                    }
                    if reply["ok"] != true
                        || matches!(
                            op.as_str(),
                            "preview_purge_unused_data" | "purge_unused_data"
                        )
                    {
                        self.resources.cancel_review();
                    }
                    self.settings.devices.receive(&op, &reply);
                    self.settings.ports.receive(&op, &reply);
                    if op == "check_media" && reply["ok"] == true {
                        self.media.receive(&reply["result"]);
                    }
                    if op == "edit_time_map" && reply["ok"] == true {
                        self.time_map = None;
                    }
                    self.settings.plugins.receive(&op, &reply);
                    if op == "list_templates" && self.file_action == Some(Action::NewFromTemplate) {
                        self.template_ids =
                            serde_json::from_value(reply["result"]["templates"].clone()).ok();
                        if self.template_ids.is_none() {
                            self.file_action = None;
                        }
                    }
                    if op == "list_backups" && self.file_action == Some(Action::RecoverBackup) {
                        self.backups =
                            serde_json::from_value(reply["result"]["backups"].clone()).ok();
                        if self.backups.is_none() {
                            self.file_action = None;
                        }
                    }
                    self.tap.receive(&reply["result"]);
                    if let Some(tasks) = reply["result"]["tasks"].as_array() {
                        self.extensions.tasks = tasks.clone();
                    }
                    self.error = reply["ok"] != true;
                    self.notice = if self.error {
                        devices::error_text(
                            self.settings.zh,
                            reply["error"].as_str().unwrap_or("Operation failed"),
                        )
                    } else if op == "execute_action"
                        && let Some(count) = self.receive_notes(&reply)
                    {
                        format!(
                            "{} · {count}",
                            tr(self.settings.zh, "Notes on Velto clipboard")
                        )
                    } else if reply["result"]["valid"] == true {
                        tr(self.settings.zh, "Valid project")
                    } else if op == "save_template" {
                        tr(self.settings.zh, "Template saved")
                    } else if let Some(message) = self.collection_notice(&op, &reply) {
                        message
                    } else if op == "recover_backup" {
                        format!(
                            "{}  {}",
                            tr(self.settings.zh, "Recovered copy saved"),
                            reply["result"]["path"].as_str().unwrap_or_default()
                        )
                    } else {
                        String::new()
                    };
                    self.notifications.post(&self.notice, self.error, origin);
                    self.palette.output = serde_json::to_string_pretty(&reply).unwrap_or_default();
                }
            }
        }
    }
    fn draw(&mut self, ui: &mut Ui, port: u16) -> Option<Value> {
        self.extensions.keyboard.poll();
        self.settings
            .plugins
            .publish_catalog(ui.ctx(), self.offline.is_none() && self.doc.is_some());
        let Some(doc) = self.doc.take() else {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.4);
                ui.heading(tr(self.settings.zh, "Waiting for engine"));
                ui.label(format!("127.0.0.1:{port}"));
                if let Some(e) = &self.offline {
                    ui.label(e);
                }
            });
            return None;
        };
        patchbay::publish_inputs(ui.ctx(), &doc, &self.settings.plugins);
        self.observe_messages(&doc);
        let main_origin = Origin::capture(ui.ctx());
        let mut action_origin = main_origin;
        let mut extension_origin = main_origin;
        self.views.clear();
        self.canvas.can_paste_notes = self.note_clipboard.is_some();
        self.settings.plugins.parameters.sync(&doc);
        self.curves.refresh(&doc, &self.state);
        self.canvas.context_actions = self.extensions.context_actions(&self.desktop);
        self.canvas.gestures = self.desktop.gestures;
        if self.canvas.piano_scale != self.desktop.piano_scale {
            self.canvas
                .piano_scale
                .clone_from(&self.desktop.piano_scale);
        }
        // Share one visual position across docked and detached canvases.
        self.canvas.display_beat = doc
            .project
            .as_ref()
            .filter(|_| !self.desktop.theme.reduced_motion)
            .and_then(|p| self.playhead.beat(Instant::now(), p));
        let zh = self.settings.zh;
        let t = self.desktop.theme.base;
        let bounds = ui.available_rect_before_wrap();
        let mut work = bounds;
        work.min.y += (t.font_id(theme::TextRole::Parameter).size + 14.).max(34.);
        work.max.y -= 24.;
        let mut header = bounds;
        header.max.y = work.top();
        let mut footer = bounds;
        footer.min.y = work.bottom();
        ui.painter().rect_filled(header, 0, t.panel);
        ui.painter().rect_filled(footer, 0, t.panel);
        let mut out = None;
        let mut source_panel = None;
        let jobs = self.desktop.workspace.draw(
            ui,
            work,
            &self.desktop.theme,
            zh,
            &self.desktop.panels,
            &mut self.dock,
        );
        let previewing = self.dock.previewing();
        if let Some((p, r)) = &self.dock.tab
            && r.clicked()
        {
            self.focus = Some(*p);
        } else if !previewing
            && let Some(point) = ui.input(|i| {
                i.pointer
                    .any_pressed()
                    .then(|| i.pointer.interact_pos())
                    .flatten()
            })
            && let Some((panel, _)) = jobs.iter().find(|(_, r)| r.contains(point))
        {
            self.focus = Some(*panel);
        }
        let focus = self
            .focus
            .filter(|p| previewing || jobs.iter().any(|(panel, _)| panel == p))
            .or_else(|| {
                jobs.iter()
                    .find(|(p, _)| *p == Panel::Arrangement)
                    .map(|j| j.0)
            })
            .or_else(|| jobs.first().map(|j| j.0))
            .unwrap_or(Panel::Arrangement);
        let shortcut = self.shortcut(ui.ctx(), &doc, focus, "main");
        if let Some((p, r)) = self.dock.tab.take() {
            let keys = self.extensions.hints.panel(p);
            if !keys.is_empty() {
                widgets::hint(r, keys);
            }
        }
        let mut action = self.header(
            &mut layout::child(
                ui,
                header.shrink2(vec2(9., 0.)),
                Id::new("header"),
                Layout::left_to_right(Align::Center),
            ),
            &doc,
        );
        action = shortcut.or(action);
        // Draw the actual panel contents once, with input and any writes to
        // panel preferences isolated for the duration of this preview pass.
        if previewing {
            let scratch = self
                .dock_preferences
                .get_or_insert_with(|| Box::new(self.desktop.clone()));
            std::mem::swap(&mut self.desktop, scratch.as_mut());
        } else {
            self.dock_preferences = None;
        }
        let preview_window = self.dock.preview_window();
        for (panel, rect) in jobs {
            if rect.width() < 32. || rect.height() < 18. {
                continue;
            }
            let mut space = layout::child(
                ui,
                rect,
                Id::new(("panel", panel)),
                Layout::top_down(Align::Min),
            );
            if previewing {
                space.disable();
                space.set_opacity(1.);
                let _ = self.panel(&mut space, panel, &doc, &mut None);
            } else if let Some(cmd) = self.panel(&mut space, panel, &doc, &mut action) {
                source_panel = Some(panel);
                out = Some((cmd, main_origin));
            }
        }
        if let Some(scratch) = &mut self.dock_preferences {
            std::mem::swap(&mut self.desktop, scratch.as_mut());
        }
        if let Some(cmd) = plugins::placement::dialog(ui.ctx(), &doc, zh) {
            out = Some((cmd, main_origin));
        }
        self.stamp_pending(ui.ctx(), "main");
        self.dock.overlay(ui, &t);
        let main_hints = std::mem::take(&mut self.extensions.hints);
        self.detached.retain(&self.desktop.workspace.windows);
        // Immediate children paint with the main window. When it is throttled,
        // one visible child can drive the refresh for the whole studio.
        let mut needs_timer = ui.input(|i| i.viewport().visible() == Some(false));
        for window in self.desktop.workspace.windows.clone() {
            let p = window.panel;
            let window_theme = self.desktop.theme.for_panel(p);
            let level = if window.pinned {
                WindowLevel::AlwaysOnTop
            } else {
                WindowLevel::Normal
            };
            let build = icon::viewport()
                .with_title(format!("Velto  /  {}", p.title(zh, &self.desktop.panels)))
                .with_min_inner_size([245., if p == Panel::Transport { 86. } else { 168. }])
                .with_window_level(level);
            let build = self.detached.prepare(ui.ctx(), &window, build);
            let mut dock_drop = None;
            ui.ctx()
                .show_viewport_immediate(p.viewport(), build, |child, class| {
                    let window = format!("detached:{}", p.id());
                    let origin = Origin::capture(child.ctx());
                    if class != ViewportClass::EmbeddedWindow {
                        if child.ctx().input(|i| i.viewport().close_requested()) {
                            self.dock.op = Some(Op::Return(p));
                        } else if let Some(w) = self
                            .desktop
                            .workspace
                            .windows
                            .iter_mut()
                            .find(|w| w.panel == p)
                        {
                            self.detached.update(w, child.ctx());
                        }
                        if let Some(a) = self.shortcut(child.ctx(), &doc, p, &window) {
                            action_origin = origin;
                            action = Some(a);
                        }
                    }
                    CentralPanel::default()
                        .frame(Frame::new().fill(window_theme.bg))
                        .show(child, |ui| {
                            window_theme.apply_style(ui.style_mut());
                            ui.horizontal_wrapped(|ui| {
                                if class != ViewportClass::EmbeddedWindow
                                    && let Some(view) = self.views.last()
                                {
                                    self.extensions.keyboard.status(
                                        ui,
                                        &self.desktop,
                                        view,
                                        zh,
                                        &self.extensions.hints,
                                    );
                                }
                                if ui.input(|i| i.focused)
                                    && let Some(label) = self.extensions.pending_label(&window, zh)
                                {
                                    ui.label(label);
                                }
                                let handle = ui.add(
                                    widgets::Control::new(&window_theme, &tr(zh, "Dock"))
                                        .draggable(),
                                );
                                if handle.clicked() {
                                    self.dock.op = Some(Op::Return(p));
                                }
                                if layout::dragging_tab(&handle) {
                                    let point = ui.input(|i| {
                                        let screen = i.viewport().inner_rect?.min
                                            + i.pointer.interact_pos()?.to_vec2();
                                        Some(
                                            (screen
                                                - i.raw
                                                    .viewports
                                                    .get(&ViewportId::ROOT)?
                                                    .inner_rect?
                                                    .min)
                                                .to_pos2(),
                                        )
                                    });
                                    dock_drop = Some((point, handle.drag_stopped()));
                                }
                                widgets::menu(
                                    ui,
                                    widgets::Control::new(&window_theme, &tr(zh, "Layout"))
                                        .quiet()
                                        .icon(widgets::Icon::More),
                                    |ui| {
                                        for (side, label) in [
                                            (Side::Left, "Left"),
                                            (Side::Right, "Right"),
                                            (Side::Above, "Top"),
                                            (Side::Below, "Bottom"),
                                            (Side::Center, "As tab"),
                                        ] {
                                            if ui.button(tr(zh, label)).clicked() {
                                                self.dock.op = Some(Op::Move(
                                                    p,
                                                    if side == Side::Center {
                                                        Some(if p == Panel::Piano {
                                                            Panel::Arrangement
                                                        } else {
                                                            Panel::Piano
                                                        })
                                                    } else {
                                                        None
                                                    },
                                                    side,
                                                ));
                                                ui.close();
                                            }
                                        }
                                    },
                                );
                                if let Some(w) = self
                                    .desktop
                                    .workspace
                                    .windows
                                    .iter_mut()
                                    .find(|w| w.panel == p)
                                    && ui
                                        .add(
                                            widgets::Control::new(
                                                &window_theme,
                                                &tr(zh, "Always on top"),
                                            )
                                            .selected(w.pinned)
                                            .quiet(),
                                        )
                                        .clicked()
                                {
                                    w.pinned = !w.pinned;
                                    ui.ctx().send_viewport_cmd(ViewportCommand::WindowLevel(
                                        if w.pinned {
                                            WindowLevel::AlwaysOnTop
                                        } else {
                                            WindowLevel::Normal
                                        },
                                    ));
                                }
                            });
                            ui.separator();
                            let before = action;
                            if preview_window == Some(p) {
                                ui.label(tr(zh, "Previewing in main window"));
                            } else if let Some(cmd) = self.panel(ui, p, &doc, &mut action) {
                                source_panel = Some(p);
                                out = Some((cmd, origin));
                            }
                            if before != action {
                                action_origin = origin;
                            }
                        });
                    if class != ViewportClass::EmbeddedWindow {
                        if let Some(cmd) = plugins::placement::dialog(child.ctx(), &doc, zh) {
                            out = Some((cmd, origin));
                        }
                        self.notifications.paint(
                            child.ctx(),
                            origin,
                            &window_theme,
                            self.desktop.notification_seconds,
                            self.desktop.theme.cursor.clearance(),
                        );
                        cursor::finish(child.ctx(), &self.desktop.theme.cursor);
                    }
                    self.stamp_pending(child.ctx(), &window);
                    if let Some(cmd) = &self.extensions.pending
                        && cmd["window"] == window
                    {
                        extension_origin = origin;
                    }
                    if needs_timer
                        && class == ViewportClass::Immediate
                        && child.input(|i| i.viewport().visible() != Some(false))
                    {
                        needs_timer = false;
                        child.ctx().request_repaint_after(Duration::from_millis(
                            if self.state.playing { 20 } else { 80 },
                        ));
                    }
                });
            if let Some((pos, released)) = dock_drop {
                self.dock.drop_at(ui, &t, p, pos, released, false);
            } else {
                self.dock.cancel_window_drag(ui.ctx(), p);
            }
        }
        self.extensions.hints = main_hints;
        // Only panel responses and the shared placement dialog have run so far.
        self.plugin_launches
            .panel_request(source_panel, out.as_ref().map(|(cmd, _)| cmd));
        if let Some(op) = self.dock.op.take() {
            if let Op::Show(p) | Op::Return(p) | Op::Move(p, _, _) | Op::Maximize(p) = &op {
                self.focus = Some(*p);
            }
            self.desktop.workspace.apply(op);
        }
        if let Some(a) = action
            && let Some(cmd) = self.execute(a, &doc, ui.ctx())
        {
            out = Some((cmd, action_origin));
        }
        if let Some(cmd) = self.file_dialog(ui.ctx(), &doc) {
            out = Some((cmd, main_origin));
        }
        if let Some(cmd) = self.time_map_dialog(ui.ctx(), &doc) {
            out = Some((cmd, main_origin));
        }
        if self.settings.open
            && let Some(cmd) = self.settings.draw(
                ui.ctx(),
                &mut self.desktop,
                &mut self.extensions,
                &self.state,
                Some(&doc),
                self.offline.is_none(),
            )
        {
            out = Some((cmd, main_origin));
        }
        self.stamp_pending(ui.ctx(), "main");
        if let Some(run) = self.extension_request() {
            out = Some((run, extension_origin));
        }
        let piano = self.canvas.piano_input.take().filter(|_| {
            self.offline.is_none()
                && !self.settings.open
                && self.file_action.is_none()
                && !self.panel_editor.open
        });
        self.extensions
            .keyboard
            .piano_frame(&doc, &self.state, piano);
        self.extensions.keyboard.retain_windows(&self.desktop);
        self.manage_panels(ui.ctx(), doc.project.as_ref());
        let mut bar = layout::child(
            ui,
            footer.shrink2(vec2(10., 0.)),
            Id::new("status"),
            Layout::left_to_right(Align::Center),
        );
        if self.offline.is_none()
            && let Some(track) = &self.state.devices.armed_track
        {
            let label = if self.state.devices.monitoring {
                "Monitoring"
            } else {
                "Input armed"
            };
            bar.colored_label(
                self.desktop.theme.warning,
                format!("{} · {track}", tr(zh, label)),
            );
            if bar
                .small_button(devices::disarm_label(&self.state, zh))
                .clicked()
            {
                out = Some((devices::disarm(), main_origin));
            }
            if let Some(request) = audio_recording::controls(&mut bar, &doc, &self.state, zh) {
                out = Some((request, main_origin));
            }
        }
        self.open_plugin_from_panel(ui.ctx(), &doc);
        self.status_bar(&mut bar, &doc, port);
        self.notifications.paint(
            ui.ctx(),
            main_origin,
            &t,
            self.desktop.notification_seconds,
            self.desktop.theme.cursor.clearance(),
        );
        cursor::finish(ui.ctx(), &self.desktop.theme.cursor);
        self.curves.finish_frame();
        self.doc = Some(doc);
        out.map(|(cmd, origin)| {
            self.notifications.command_origin = origin;
            cmd
        })
    }
    fn panel(
        &mut self,
        ui: &mut Ui,
        p: Panel,
        doc: &Document,
        action: &mut Option<Action>,
    ) -> Option<Value> {
        let zh = self.settings.zh;
        let t = self.desktop.theme.for_panel(p);
        if t != self.desktop.theme.base {
            t.apply_style(ui.style_mut());
            ui.painter()
                .rect_filled(ui.available_rect_before_wrap(), 0, t.bg);
        }
        let s = &self.state;
        let sp = self.desktop.sensitivity;
        let request = match p {
            Panel::Arrangement | Panel::Piano => self.timeline_panel(ui, p, doc),
            Panel::Curves => self.curve_panel(ui, doc, None),
            Panel::Transport => self.transport(ui, doc, action),
            Panel::Custom(id) => self.custom_panel(ui, id, doc, action),
            _ => {
                Frame::new()
                    .inner_margin(t.padding + 2.)
                    .show(ui, |ui| match p {
                        Panel::Source => self.draft.draw(ui, doc, zh, &t),
                        Panel::Api => {
                            if self
                                .extensions
                                .registry
                                .iter()
                                .any(|a| a["kind"] != "builtin")
                            {
                                ui.menu_button(tr(zh, "Scripts"), |ui| {
                                    self.extensions.menu(ui, &self.desktop, zh)
                                });
                            }
                            self.palette.draw(ui, doc, s, zh, &t)
                        }
                        Panel::Inspector => {
                            let command = panels::inspector(
                                ui,
                                doc,
                                s,
                                zh,
                                &t,
                                &self.canvas,
                                &mut self.clip_editor,
                                &mut self.preparation,
                                sp,
                                &mut self.settings.plugins,
                                |ui| {
                                    self.curves.automation_links(
                                        ui,
                                        zh,
                                        &self.desktop,
                                        &self.extensions.hints,
                                        action,
                                    )
                                },
                            );
                            if self.desktop.gestures.audition_edits
                                && let Some(request) =
                                    command.as_ref().filter(|cmd| cmd["op"] == "edit_note")
                                && let Some((_, clip)) = arrangement::selected(doc, s)
                                && let Some(note) =
                                    clip.notes.iter().find(|n| request["note_id"] == n.id)
                            {
                                let mut input = keyboard::PianoInput::new(ui, p);
                                input.edit(note, request);
                                self.canvas.piano_input = Some(input);
                            }
                            command
                        }
                        Panel::Browser => panels::browser(
                            ui,
                            doc,
                            s,
                            zh,
                            &t,
                            &mut self.media,
                            &mut self.preparation,
                            self.offline.is_none(),
                        ),
                        Panel::Resources => {
                            if self.offline.is_none() {
                                self.resources.show(ui, doc, s, zh, &self.palette.tools);
                            } else {
                                ui.weak(tr(zh, "Waiting for engine"));
                            }
                            None
                        }
                        Panel::Mixer => {
                            if self.offline.is_some() {
                                ui.disable();
                            }
                            panels::mixer(ui, doc, s, zh, &t, sp, self.desktop.mixer)
                        }
                        Panel::Steps => {
                            if self.offline.is_some() {
                                ui.disable();
                            }
                            steps::draw(ui, doc, s, zh, &t)
                        }
                        _ => None,
                    })
                    .inner
            }
        };
        if p == Panel::Piano
            && let Some(edit) = self.canvas.note_action.take()
        {
            *action = Some(edit);
        }
        self.finish_mouse(ui.ctx(), doc, action, request)
    }
}

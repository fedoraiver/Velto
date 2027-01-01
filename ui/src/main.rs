#![cfg_attr(windows, windows_subsystem = "windows")]

mod actions;
mod ara;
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
mod draft_recovery;
mod editor;
mod exports;
mod extensions;
mod floating;
#[cfg(test)]
mod gui_benchmark;
mod icon;
mod keyboard;
mod lane_divider;
mod last_automation;
mod layout;
mod locale;
mod media;
mod midi_chain;
mod midi_learn;
mod midi_ports;
mod mouse;
mod music_controls;
mod notifications;
mod package_controls;
mod panels;
mod parameter_macros;
mod patchbay;
mod playhead;
mod plugin_launch;
mod plugins;
mod preferences;
mod preview;
mod remote;
mod resources;
mod retrospective;
mod score;
mod session_view;
mod sessions;
mod start_page;
mod steps;
mod tap_tempo;
mod theme;
mod time_map;
mod titlebar;
mod widgets;
mod window_frame;
mod workbench;
mod wrapper;
mod zoom;
mod zoom_bindings;

use actions::Action;
use arrangement::Canvas;
use editor::{Draft, Palette};
use egui::*;
use layout::{Interaction, Op, Panel};
use notifications::Origin;
use preferences::{Desktop, Preferences};
use remote::{Event, Remote};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::LazyLock,
    time::{Duration, Instant},
};
use velto_protocol::{Document, Status};

fn tr(zh: bool, key: &str) -> String {
    static ZH: LazyLock<locale::Table<'static>> = LazyLock::new(|| {
        locale::load([
            include_str!("../../assets/locales/zh-CN.json"),
            include_str!("../../assets/locales/sessions.zh-CN.json"),
            include_str!("../../assets/locales/start-page.zh-CN.json"),
            include_str!("../../assets/locales/collaboration.zh-CN.json"),
            include_str!("../../assets/locales/managed-new.zh-CN.json"),
            include_str!("../../assets/locales/package-controls.zh-CN.json"),
            include_str!("../../assets/locales/package-access.zh-CN.json"),
            include_str!("../../assets/locales/freeze.zh-CN.json"),
            include_str!("../../assets/locales/theme.zh-CN.json"),
            include_str!("../../assets/locales/editor.zh-CN.json"),
            include_str!("../../assets/locales/source-language.zh-CN.json"),
            include_str!("../../assets/locales/canvas.zh-CN.json"),
            include_str!("../../assets/locales/key-map.zh-CN.json"),
            include_str!("../../assets/locales/curves.zh-CN.json"),
            include_str!("../../assets/locales/steps.zh-CN.json"),
            include_str!("../../assets/locales/session-view.zh-CN.json"),
            include_str!("../../assets/locales/score.zh-CN.json"),
            include_str!("../../assets/locales/extensions.zh-CN.json"),
            include_str!("../../assets/locales/keyboard.zh-CN.json"),
            include_str!("../../assets/locales/presets.zh-CN.json"),
            include_str!("../../assets/locales/exports.zh-CN.json"),
            include_str!("../../assets/locales/panels.zh-CN.json"),
            include_str!("../../assets/locales/music-controls.zh-CN.json"),
            include_str!("../../assets/locales/levels.zh-CN.json"),
            include_str!("../../assets/locales/time-map.zh-CN.json"),
            include_str!("../../assets/locales/transport.zh-CN.json"),
            include_str!("../../assets/locales/media.zh-CN.json"),
            include_str!("../../assets/locales/separation.zh-CN.json"),
            include_str!("../../assets/locales/transients.zh-CN.json"),
            include_str!("../../assets/locales/resources.zh-CN.json"),
            include_str!("../../assets/locales/midi-ports.zh-CN.json"),
            include_str!("../../assets/locales/midi_chain.zh-CN.json"),
            include_str!("../../assets/locales/midi-console.zh-CN.json"),
            include_str!("../../assets/locales/retrospective.zh-CN.json"),
            include_str!("../../assets/locales/plugins.zh-CN.json"),
            include_str!("../../assets/locales/chain-presets.zh-CN.json"),
            include_str!("../../assets/locales/plugin-trust.zh-CN.json"),
            include_str!("../../assets/locales/ruler-band.zh-CN.json"),
            include_str!("../../assets/locales/sparse-routing.zh-CN.json"),
            include_str!("../../assets/locales/last-automation.zh-CN.json"),
            include_str!("../../assets/locales/ghost-notes.zh-CN.json"),
            include_str!("../../assets/locales/track-groups.zh-CN.json"),
            include_str!("../../assets/locales/track-versions.zh-CN.json"),
            include_str!("../../assets/locales/ara.zh-CN.json"),
            include_str!("../../assets/locales/track-automation.zh-CN.json"),
            include_str!("../../assets/locales/wrapper.zh-CN.json"),
            include_str!("../../assets/locales/wrapper-controls.zh-CN.json"),
            include_str!("../../assets/locales/titlebar.zh-CN.json"),
            include_str!("../../assets/locales/draft-close.zh-CN.json"),
            include_str!("../../assets/locales/settings-search.zh-CN.json"),
            include_str!("../../assets/locales/settings-navigation.zh-CN.json"),
            include_str!("../../assets/locales/draft-recovery.zh-CN.json"),
            include_str!("../../assets/locales/hover.zh-CN.json"),
            include_str!("../../assets/locales/wrapper-frame.zh-CN.json"),
            include_str!("../../assets/locales/wrapper-zoom.zh-CN.json"),
            include_str!("../../assets/locales/pw15.zh-CN.json"),
            include_str!("../../assets/locales/rt10.zh-CN.json"),
            include_str!("../../assets/locales/save-as-handoff.zh-CN.json"),
            include_str!("../../assets/locales/save-actions.zh-CN.json"),
            include_str!("../../assets/locales/zoom-bindings.zh-CN.json"),
            include_str!("../../assets/locales/rt13.zh-CN.json"),
            include_str!("../../assets/locales/plugin-placement.zh-CN.json"),
            include_str!("../../assets/locales/devices.zh-CN.json"),
            include_str!("../../assets/locales/midi-recording.zh-CN.json"),
            include_str!("../../assets/locales/midi-learn.zh-CN.json"),
            include_str!("../../assets/locales/mouse.zh-CN.json"),
            include_str!("../../assets/locales/notifications.zh-CN.json"),
            include_str!("../../assets/locales/history.zh-CN.json"),
            include_str!("../../assets/locales/mix-snapshots.zh-CN.json"),
            include_str!("../../assets/locales/parameter-macros.zh-CN.json"),
            include_str!("../../assets/locales/routing.zh-CN.json"),
            include_str!("../../assets/locales/vca.zh-CN.json"),
        ])
        .expect("Invalid locale resource")
    });
    if !zh {
        return key.to_owned();
    }
    if let Some(s) = ZH.get(key) {
        return s.to_string();
    }
    if let Some((action, reason)) = key.strip_suffix('.').and_then(|k| k.split_once(": "))
        && action.starts_with("VST3 editor ")
        && let (Some(label), Some(detail)) = (ZH.get(action), ZH.get(reason))
    {
        return format!("{label}，{detail}。");
    }
    key.to_owned()
}

#[cfg(test)]
fn style(ctx: &Context) {
    theme::install_fonts(ctx);
    theme::Theme::default().apply(ctx);
}

impl Studio {
    fn install_startup_style(&mut self, ctx: &Context, fonts: theme::StartupFonts) {
        fonts.install(ctx);
        self.desktop.theme.apply(ctx);
        // The first receive can replace this theme before the first draw.
        self.applied = Some(self.desktop.theme.base);
    }
}

fn main() -> eframe::Result {
    use start_page::Launch;
    let launch = Launch::parse(std::env::args_os().skip(1));
    #[cfg(target_os = "macos")]
    if matches!(launch, Launch::Start | Launch::Editor { .. }) {
        start_page::finder::install();
    }
    let (port, private) = match launch {
        Launch::Start => return start_page::run(),
        Launch::Editor { port, private } => (port, private),
        Launch::BuildInfo => {
            println!("{}", velto_protocol::build_info());
            return Ok(());
        }
        Launch::InvalidPort => {
            eprintln!("Expected a port between 1 and 65535");
            std::process::exit(1)
        }
        Launch::Usage => {
            println!(
                "velto-gui | velto-gui --port <port> [--editor-bindings] | velto-gui --build-info"
            );
            return Ok(());
        }
    };
    let fonts = theme::StartupFonts::start();
    let options = eframe::NativeOptions {
        viewport: icon::viewport()
            .with_title(titlebar::INITIAL_TITLE)
            .with_inner_size([1360., 850.])
            .with_min_inner_size([780., 540.]),
        ..Default::default()
    };
    eframe::run_native(
        "Velto",
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            icon::install_taskbar_icon(cc);
            #[cfg(all(windows, target_arch = "x86_64"))]
            wrapper::texture::install_gpu(cc);
            let window_frame = window_frame::install(cc);
            let mut studio = Studio {
                window_frame,
                ..Default::default()
            };
            studio.install_startup_style(&cc.egui_ctx, fonts);
            #[cfg(windows)]
            studio
                .settings
                .packages
                .desktop_started(&cc.egui_ctx, private);
            studio.extensions.keyboard.connect(port, private);
            Ok(Box::new(Application {
                #[cfg(target_os = "macos")]
                finder: Default::default(),
                studio,
                editor_bindings: private.then(plugins::editor_keys::DesktopPipe::connect),
                remote: Remote::start_with_desktop(port, private, Some(cc.egui_ctx.clone())),
                last_save: Instant::now(),
            }))
        }),
    )
}
struct Application {
    #[cfg(target_os = "macos")]
    finder: start_page::finder::Editor,
    studio: Studio,
    editor_bindings: Option<plugins::editor_keys::DesktopPipe>,
    remote: Remote,
    last_save: Instant,
}
impl eframe::App for Application {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let s = &mut self.studio;
        s.receive(ui.ctx(), &self.remote);
        #[cfg(target_os = "macos")]
        self.finder.poll(ui.ctx(), s);
        #[cfg(any(windows, target_os = "macos"))]
        if self.editor_bindings.is_some() {
            #[cfg(windows)]
            s.publish_project_window(_frame);
            #[cfg(target_os = "macos")]
            s.publish_project_window(ui.ctx());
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
        s.window_frame.update(ui);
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
        s.poll_draft_close(ui.ctx(), &self.remote, request.is_some());
        let display = preview::dispatch(ui.ctx(), request.as_ref().filter(|_| s.offline.is_none()));
        s.score.dispatched(request.as_ref(), display);
        s.automation_dispatched(
            ui.ctx(),
            request.as_ref().filter(|_| s.offline.is_none()),
            display,
        );
        if s.offline.is_none() {
            if let Some(cmd) = request {
                let preparing = cmd["op"] == "prepare_media";
                let collection = workbench::Collection::handles(&cmd).then(|| cmd.clone());
                let operation = cmd["op"].as_str().unwrap_or_default().to_owned();
                let saving_paths = cmd["op"] == "set_plugin_paths";
                if let Some(serial) = s.media.relink_request(&operation) {
                    if let Err(e) = self.remote.media_relink(serial, cmd) {
                        s.media.receive_relink(serial, &operation, &Value::Null);
                        s.fail_from(e, Some(s.notifications.command_origin));
                    }
                } else if matches!(
                    operation.as_str(),
                    "list_plugin_trust" | "revoke_plugin_trust"
                ) {
                    // Keep the private reply out of the command palette and history.
                    if let Err(e) = self.remote.plugin_status(cmd, None) {
                        s.settings.plugin_trust.receive(&operation, &Value::Null);
                        s.fail(e);
                    }
                } else if let Err(e) = s.send_ui_command(&self.remote, cmd, display) {
                    if let Some(ticket) = display {
                        s.score.receive(ticket, &operation, &Value::Null);
                        s.last_automation.rejected(ticket);
                        preview::reply(ui.ctx(), ticket, &Value::Null);
                    }
                    if operation == "resolve_workspace_recovery" {
                        s.recovery_reply(&json!({"ok":false,"error":e}));
                    }
                    s.settings
                        .session_response(&operation, &json!({"ok":false,"error":e}));
                    s.resources.cancel_review();
                    s.fail_from(e, Some(s.notifications.command_origin));
                } else if preparing {
                    s.preparation.busy = true;
                } else if let Some(sent) = collection {
                    s.collection.sent(&sent);
                } else if saving_paths {
                    s.settings.plugins.saving_paths = true;
                }
            }
            if let Some(doc) = s.doc.as_deref()
                && let Some((ticket, command)) = s.separation.draw(
                    ui.ctx(),
                    doc,
                    s.settings.zh,
                    titlebar::confirming_close(ui.ctx())
                        || s.detached.floating.blocked()
                        || s.settings.keyboard.recording(),
                )
                && let Err(error) = self.remote.separation(ticket, command)
            {
                s.separation
                    .receive(ticket, &json!({"ok":false,"error":error}));
            }
            s.poll_plugin_launches(&self.remote);
            s.wrapper_poll(ui.ctx(), &self.remote);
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
            if let Some((version, cmd)) = s.draft.language_request()
                && self.remote.source_language(version, cmd).is_err()
            {
                s.draft.language_retry();
            }
            if let Some((ticket, cmd)) = s.resources.take_request()
                && let Err(e) = self.remote.resources(ticket, cmd)
            {
                s.resources.fail(e);
            }
            s.canvas.waveforms.request(&self.remote);
            s.canvas.transients.request(&self.remote);
            if s.can_save()
                && !ui.input(|i| i.pointer.any_down())
                && (s.grid_history.awaiting_save()
                    || self.last_save.elapsed() > Duration::from_millis(350))
            {
                let desired = s.desktop.clone();
                match self.remote.save_desktop(&desired, &s.settings_version) {
                    Ok(()) => s.in_flight = Some(desired),
                    Err(e) if s.grid_history.awaiting_save() => {
                        let origin = s.reject_grid();
                        s.fail_from(e, origin);
                    }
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
    last_automation: last_automation::LastAutomation,
    window_frame: window_frame::Mode,
    controller: midi_learn::Controller,
    panel_editor: custom_panels::Editor,
    extensions: extensions::Extensions,
    tap: tap_tempo::Preview,
    note_clipboard: Option<velto_protocol::note_clipboard::NoteClipboard>,
    time_map: Option<time_map::Editor>,
    media: media::Browser,
    preparation: media::Preparation,
    clip_editor: media::Editor,
    separation: media::separation::Panel,
    resources: resources::Manager,
    plugin_launches: plugin_launch::Launches,
    wrapper: wrapper::Wrapper,
    ara: ara::Editors,
    focus: Option<Panel>,
    views: Vec<Value>,
    settings: Preferences,
    desktop: Desktop,
    grid_history: workbench::GridHistory,
    saved: Option<Desktop>,
    desktop_id: Option<u64>,
    settings_version: String,
    in_flight: Option<Desktop>,
    applied: Option<theme::Theme>,
    doc: Option<Box<Document>>,
    state: Status,
    playhead: playhead::Playhead,
    draft: Draft,
    draft_close: titlebar::close::DraftClose,
    recovery: draft_recovery::Dialog,
    palette: Palette,
    canvas: Canvas,
    score: score::Editor,
    curves: curves::Editor,
    dock: Interaction,
    dock_preferences: Option<Box<Desktop>>,
    detached: detached::Windows,
    offline: Option<String>,
    engine_build: Option<Value>,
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
    fn receive(&mut self, ctx: &Context, remote: &Remote) {
        self.receive_events_in(
            ctx,
            std::iter::from_fn(|| remote.receive()).inspect(|event| preview::observe(ctx, event)),
        );
    }
    #[cfg(test)]
    fn receive_events(&mut self, events: impl IntoIterator<Item = Event>) {
        self.receive_events_in(&Context::default(), events);
    }

    fn receive_events_in(&mut self, ctx: &Context, events: impl IntoIterator<Item = Event>) {
        for event in events {
            self.observe_automation_event(&event);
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
                    self.engine_build = Some(build);
                    if let Some(tools) = tools {
                        self.preparation = media::Preparation::from_catalog(&tools);
                        self.palette.tools = tools;
                    }
                    self.settings.zh = zh;
                    if self.settings.file != file || error.is_some() {
                        self.reject_grid();
                    }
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
                                self.grid_reload(&d);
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
                                if self.desktop.workspace != d.workspace {
                                    self.detached.restore_layout();
                                }
                                self.desktop = d.clone();
                                self.saved = Some(d);
                            }
                        }
                        Err(e) => {
                            self.reject_grid();
                            self.extensions.keyboard.reload();
                            self.extensions.clear_pending();
                            self.settings.error = Some(e);
                            self.saved = None;
                        }
                    }
                }
                Event::PluginEditorEvents(events) => self.plugin_editor_events(&events),
                Event::Automation(meta) => self.automation(ctx, meta),
                Event::EditorHistory(reply) => {
                    self.history_response("editor_history", &reply, None);
                }
                Event::RetrospectiveMidi(status) => {
                    self.settings.retrospective_midi = status;
                    if status.is_none() {
                        self.settings.recall_controls = Default::default();
                    }
                }
                Event::MidiPorts(ports) => {
                    devices::console::sync(ctx, ports.console.as_ref());
                    self.settings.ports.update(ports);
                }
                Event::MidiPortReply(reply) => self.settings.ports.port_reply(reply),
                Event::MidiRead(at, reply) => self.controller.receive(at, reply),
                Event::DraftClose(ticket, reply) => self.draft_close.reply(ticket, reply),
                Event::Offline(msg) => {
                    self.separation.clear();
                    self.settings.plugin_trust = Default::default();
                    self.score = Default::default();
                    self.detached.floating = Default::default();
                    self.recovery = Default::default();
                    self.draft_close.disconnect(&self.collection.package);
                    self.draft.language_retry();
                    self.reject_grid();
                    self.grid_history = Default::default();
                    self.engine_build = None;
                    self.canvas.waveforms = Default::default();
                    self.canvas.transients.sync(None, None);
                    self.collection.disconnect();
                    self.settings.sync_session(None, &Value::Null);
                    self.playhead = Default::default();
                    self.settings.plugins = Default::default();
                    self.plugin_launches.clear();
                    self.wrapper.clear();
                    self.ara = Default::default();
                    self.settings.devices = Default::default();
                    self.media = Default::default();
                    self.preparation = Default::default();
                    self.clip_editor.cancel();
                    self.controller = Default::default();
                    self.settings.learn.cancel();
                    self.resources = Default::default();
                    self.tap.project_changed(&mut self.extensions.pending);
                    devices::console::sync(ctx, None);
                    self.settings.ports = Default::default();
                    self.settings.retrospective_midi = None;
                    self.settings.recall_controls = Default::default();
                    self.extensions.clear_pending();
                    self.extensions.keyboard.reload();
                    self.curves.cancel();
                    self.curves.abort_transfer();
                    self.offline = Some(msg);
                    self.in_flight = None;
                }
                Event::ProjectSession(id, package) => {
                    self.grid_history.session(id.as_deref());
                    self.settings.sync_session(id.as_deref(), &package);
                    self.collection.set_package(package);
                }
                Event::Snapshot(received, doc, status, generation) => {
                    self.separation.sync(generation);
                    self.offline = None;
                    self.grid_history
                        .snapshot(self.doc.as_deref(), doc.as_deref(), &status);
                    self.state = *status;
                    if let Some(doc) = doc {
                        self.playhead = Default::default();
                        self.canvas.clear_previews();
                        // A replacement document can reuse both numeric guards after reconnect.
                        self.canvas.transients.sync(None, None);
                        if let Some(previous) = self.doc.as_deref() {
                            self.canvas.retain_mix_selection(previous, &doc);
                        }
                        if self.doc.as_ref().is_some_and(|old| {
                            old.file != doc.file
                                || old.project.as_ref().map(|p| &p.id)
                                    != doc.project.as_ref().map(|p| &p.id)
                        }) {
                            self.tap.project_changed(&mut self.extensions.pending);
                            self.detached.floating = Default::default();
                            self.settings.plugins = Default::default();
                            self.wrapper.clear();
                            self.ara = Default::default();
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
                    self.canvas.transients.sync(self.doc.as_deref(), generation);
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
                        self.confirm_grid();
                    } else {
                        self.resources.cancel_review();
                        let origin = self.reject_grid();
                        self.saved = None;
                        self.fail_from(
                            reply["error"]
                                .as_str()
                                .unwrap_or("Preferences were not saved")
                                .to_owned(),
                            origin,
                        );
                        self.settings.error = Some(
                            reply["error"]
                                .as_str()
                                .unwrap_or("Preferences were not saved")
                                .into(),
                        );
                    }
                }
                Event::SourceLanguage(version, reply) => self.draft.language_reply(version, reply),
                Event::Resources(ticket, reply) => self.resources.receive(ticket, reply),
                Event::PluginParameters(ticket, reply) => {
                    self.settings.plugins.parameters.receive(ticket, reply)
                }
                Event::PluginStatus(None, op, reply)
                    if matches!(op.as_str(), "list_plugin_trust" | "revoke_plugin_trust") =>
                {
                    self.settings.plugin_trust.receive(&op, &reply);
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
                Event::MediaRelink(serial, op, reply) => {
                    self.media.receive_relink(serial, &op, &reply)
                }
                Event::MediaRelinkSync(id) => self.media.sync_relink(id.as_deref()),
                Event::Separation(ticket, reply) => self.separation.receive(ticket, &reply),
                Event::Wrapper(ticket, reply) => self.wrapper_reply(ticket, &reply),
                Event::MediaQuery(reply) => self.preparation.receive(&reply),
                Event::MediaPeaks(ticket, page) => self.canvas.waveforms.receive(ticket, page),
                Event::MediaTransients(ticket, page) => {
                    self.canvas.transients.receive(ticket, page)
                }
                Event::Response(op, reply, origin, ticket) => {
                    if let Some(id) = ticket.as_ref().and_then(|t| t.preview) {
                        self.score.receive(id, &op, &reply);
                    }
                    if op == "resolve_workspace_recovery" {
                        self.recovery_reply(&reply);
                    }
                    self.grid_history.response(reply["ok"] == true);
                    if let Some(id) = ticket.and_then(|t| t.placement) {
                        self.plugin_launches.edited(id, self.doc.as_deref(), &reply);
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
                            self.canvas.transients.sync(None, None);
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
                    self.palette.output = serde_json::to_string_pretty(&reply).unwrap_or_default();
                    if self.history_response(&op, &reply, origin) {
                        continue;
                    }
                    self.error = reply["ok"] != true;
                    self.notice = if self.error && op == "set_plugin_paths" {
                        plugins::folder_error(reply["error"].as_str().unwrap_or("Operation failed"))
                            .into_owned()
                    } else if self.error {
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
                            widgets::UiPath::new(
                                reply["result"]["path"].as_str().unwrap_or_default()
                            )
                        )
                    } else {
                        String::new()
                    };
                    self.notifications.post(&self.notice, self.error, origin);
                }
            }
        }
    }
    fn draw(&mut self, ui: &mut Ui, port: u16) -> Option<Value> {
        if self.recovery_pending() {
            return self.recovery_dialog(ui.ctx());
        }
        self.extensions.keyboard.poll();
        self.settings.plugins.publish_for_desktop(
            ui.ctx(),
            self.offline.is_none() && self.doc.is_some(),
            &self.desktop,
        );
        let Some(doc) = self.doc.take() else {
            self.waiting_header(ui);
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
        self.begin_floating(ui.ctx());
        patchbay::publish_inputs(ui.ctx(), &doc, &self.settings.plugins);
        self.observe_messages(&doc);
        let main_origin = Origin::capture(ui.ctx());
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
            .filter(|_| self.desktop.theme.interface_animations)
            .and_then(|p| self.playhead.beat(Instant::now(), p));
        let zh = self.settings.zh;
        let t = self.desktop.theme.base;
        let bounds = ui.available_rect_before_wrap();
        let mut work = bounds;
        work.min.y += self.desktop.titlebar.height(&t);
        work.max.y -= 24.;
        let mut header = bounds;
        header.max.y = work.top();
        let mut footer = bounds;
        footer.min.y = work.bottom();
        ui.painter().rect_filled(footer, 0, t.panel);
        let mut out = self
            .wrappers(ui, &mut work, &doc)
            .map(|cmd| (cmd, main_origin));
        let mut source_panel = None;
        let mut jobs = self.desktop.workspace.draw(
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
        }
        let floating = self.detached.begin(
            ui,
            &self.desktop.workspace.windows,
            &jobs,
            &mut self.focus,
            previewing,
        );
        let main_panel = self
            .focus
            .filter(|p| {
                floating.is_none() && (previewing || jobs.iter().any(|(panel, _)| panel == p))
            })
            .or_else(|| {
                jobs.iter()
                    .find(|(p, _)| *p == Panel::Arrangement)
                    .map(|j| j.0)
            })
            .or_else(|| jobs.first().map(|j| j.0))
            .unwrap_or(Panel::Arrangement);
        // Resolve shortcuts, press time and mouse bindings once before any panel
        // consumes input. Each panel still sees its own logical view while drawing.
        let floating_name = floating.map(detached::name);
        let owner = floating_name.as_deref().unwrap_or("main");
        if let Some(previous) = self
            .views
            .iter()
            .find(|v| v["windowFocus"] == true)
            .and_then(|v| v["window"].as_str())
            .filter(|s| *s != owner)
        {
            self.extensions.blur(previous);
        }
        self.views.clear();
        let shortcut = self.shortcut(ui.ctx(), &doc, floating.unwrap_or(main_panel), owner);
        let mut floating_view = None;
        if floating.is_some() {
            floating_view = self.views.pop();
            self.background_view(ui.ctx(), &doc, main_panel, "main");
        }
        // A layout selection in the header can change the workspace mid-pass.
        // Never paint a panel again if its docked body is already scheduled.
        let windows: Vec<_> = self
            .desktop
            .workspace
            .windows
            .iter()
            .map(|w| w.panel)
            .collect();
        if let Some((p, r)) = self.dock.tab.take() {
            let keys = self.extensions.hints.panel(p);
            if !keys.is_empty() {
                widgets::hint(r, keys);
            }
        }
        let mut action = self.header(
            &mut layout::child(
                ui,
                header,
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
        self.prepare_session_view(ui, &mut jobs);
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
        self.stamp_pending(ui.ctx(), "main");
        self.dock.overlay(ui, &t);
        for panel in windows {
            let Some(index) = self
                .desktop
                .workspace
                .windows
                .iter()
                .position(|w| w.panel == panel)
            else {
                self.dock.cancel_window_drag(ui.ctx(), panel);
                continue;
            };
            let window = detached::name(panel);
            if let Some(view) = floating_view.take_if(|_| floating == Some(panel)) {
                self.views.push(view);
            } else {
                self.background_view(ui.ctx(), &doc, panel, &window);
            }
            if let Some(cmd) = self.floating_panel(
                ui.ctx(),
                work,
                index,
                preview_window == Some(panel),
                &doc,
                &mut action,
            ) {
                source_panel = Some(panel);
                out = Some((cmd, main_origin));
            }
            self.stamp_pending(ui.ctx(), &window);
        }
        self.detached.snapshot(&mut self.desktop.workspace.windows);
        if let Some(cmd) = plugins::placement::dialog(ui.ctx(), &doc, zh) {
            out = Some((cmd, main_origin));
        }
        // Only panel responses and the shared placement dialog have run so far.
        self.plugin_launches
            .panel_request(source_panel, out.as_ref().map(|(cmd, _)| cmd));
        if let Some(op) = self.dock.op.take() {
            if let Op::Show(p) | Op::Detach(p) = op {
                floating::Target::Detached(p).activate(ui.ctx());
            }
            if let Op::Hide(p) = op
                && self.desktop.workspace.windows.iter().any(|w| w.panel == p)
            {
                self.desktop.workspace.toggle(p);
                if self.focus == Some(p) {
                    self.focus = None;
                }
            } else {
                if let Op::Show(p)
                | Op::Detach(p)
                | Op::Return(p)
                | Op::Move(p, _, _)
                | Op::Maximize(p) = op
                {
                    self.focus = Some(p);
                }
                self.desktop.workspace.apply(op);
            }
            ui.ctx().request_repaint();
        }
        if let Some(a) = action
            && let Some(cmd) = self.execute(a, &doc, ui.ctx())
        {
            out = Some((cmd, main_origin));
        }
        if let Some(cmd) = self.file_dialog(ui.ctx(), &doc) {
            out = Some((cmd, main_origin));
        }
        if let Some(cmd) = self.score.show_dialog(ui.ctx(), &doc, zh) {
            out = Some((cmd, main_origin));
        }
        if let Some(cmd) = self.time_map_dialog(ui.ctx(), &doc) {
            out = Some((cmd, main_origin));
        }
        self.tap_tempo_dialog(ui.ctx(), &doc);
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
        if (out.is_none() || self.extensions.pending.is_some())
            && let Some(run) = self.extension_request()
        {
            out = Some((run, main_origin));
        }
        let piano = self.canvas.piano_input.take().filter(|_| {
            self.offline.is_none()
                && !self.settings.open
                && self.file_action.is_none()
                && !self.score.modal_open()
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
        if let Some(status) = &self.settings.retrospective_midi
            && let Some(request) =
                self.settings
                    .recall_controls
                    .bar(&mut bar, &doc, &self.state, status, zh)
        {
            out = Some((request, main_origin));
        }
        self.status_bar(&mut bar, &doc, port);
        self.finish_floating(ui.ctx(), &doc);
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
            Panel::SessionView => self.session_view_panel(ui, doc),
            Panel::Score => self.score_panel(ui, doc),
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
                                &mut self.collection,
                                self.draft.dirty || self.offline.is_some(),
                                sp,
                                &mut self.settings.plugins,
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
                            panels::mixer(
                                ui,
                                doc,
                                s,
                                music_controls::Controls {
                                    theme: &t,
                                    options: self.desktop.mixer,
                                    sensitivity: sp,
                                    zh,
                                },
                                &self.settings.plugins,
                                &mut self.desktop.mixer_layouts,
                                |ui| {
                                    self.curves.automation_links(
                                        ui,
                                        zh,
                                        &self.desktop.workspace,
                                        &self.extensions.hints,
                                        action,
                                    )
                                },
                            )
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

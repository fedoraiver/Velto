use super::*;
use actions::Action::*;
use arrangement::Tool;
use widgets::{Control, Icon};

pub(crate) mod collection;
mod common_edits;
mod grid_history;
mod note_clipboard;
mod project_open;
mod transport;

pub(crate) use collection::Collection;
use collection::Output;
pub(crate) use grid_history::GridHistory;

impl Studio {
    fn silence_blocker(
        &self,
        action: Action,
        doc: &Document,
        state: &Status,
    ) -> Option<&'static str> {
        if self.offline.is_some() || doc.project.is_none() {
            Some("Command unavailable")
        } else if action == StopTrackSounds && !actions::has_current_track(doc, state) {
            Some("Select a track")
        } else {
            None
        }
    }

    fn can_persist_project_id(&self, doc: &Document) -> bool {
        !self.draft.dirty
            && doc.error.is_none()
            && doc.project.as_ref().is_some_and(|p| !p.id_persisted)
    }

    fn save_blocker(&self, action: Action, doc: &Document) -> Option<&'static str> {
        let package = &self.collection.package;
        if self.draft.dirty {
            Some("Save or discard the source draft first.")
        } else if self.offline.is_some() || doc.error.is_some() || doc.project.is_none() {
            Some("Connect to the engine and fix any project errors first.")
        } else if !self.collection.has_package() {
            Some("Open a project package before saving.")
        } else if self.collection.pending {
            Some("Wait for the current file operation to finish.")
        } else if action == Save
            && (package["draft"]["can_save"] == false
                || (package["managed"] == true && package["draft"]["can_save"] != true))
        {
            Some("You do not have permission to save this workspace.")
        } else {
            None
        }
    }

    fn view_context(
        &self,
        ctx: &Context,
        doc: &Document,
        panel: Panel,
        window: &str,
        foreground: bool,
    ) -> Value {
        let name = panel.id();
        let mut view = actions::context(
            ctx,
            doc,
            &self.state,
            &name,
            window,
            &self.canvas,
            &self.desktop,
        );
        let mut canvas = if foreground && panel == Panel::Piano {
            self.canvas.context(doc, &self.state)
        } else {
            self.canvas.selection_context(doc, &self.state)
        };
        if canvas["panel"] != name || !ctx.input(|i| i.pointer.hover_pos().is_some()) {
            canvas["mouse"] = Value::Null;
        }
        for key in [
            "mouse",
            "zoom",
            "tool",
            "note_ids",
            "tracks",
            "clip_uids",
            "range",
        ] {
            view[key] = canvas[key].take();
        }
        view["notesSelected"] = json!(view["note_ids"].as_array().is_some_and(|v| !v.is_empty()));
        if let Some(clips) = view["clip_uids"].as_array() {
            view["clipSelected"] = json!(!clips.is_empty());
        }
        view["track"] = json!(self.state.track);
        view["clip"] = json!(self.state.clip);
        view["revision"] = json!(doc.revision);
        view["cursor"] = json!({"beat":self.state.beat});
        view["layout"] = json!(self.desktop.workspace);
        if name == Panel::Curves.id() {
            view["tool"] = json!(
                self.desktop
                    .curves
                    .describe_tool(self.curves.embedded_host(ctx))
            );
        }
        view
    }
    pub(super) fn background_view(
        &mut self,
        ctx: &Context,
        doc: &Document,
        panel: Panel,
        window: &str,
    ) {
        let mut view = self.view_context(ctx, doc, panel, window, false);
        view["windowFocus"] = json!(false);
        view["textInputFocus"] = json!(false);
        view["mouse"] = Value::Null;
        view["keyboard"] = self.extensions.keyboard.snapshot(&self.desktop, &view);
        self.views.push(view);
    }
    pub(super) fn shortcut(
        &mut self,
        ctx: &Context,
        doc: &Document,
        panel: Panel,
        window: &str,
    ) -> Option<Action> {
        use extensions::ShortcutScope;
        let dialog = self.settings.open
            || self.file_action.is_some()
            || self.panel_editor.open
            || self.score.modal_open();
        let blocked =
            titlebar::confirming_close(ctx) || self.offline.is_some() || self.score.modal_open();
        let protected = self.detached.floating.blocked() || self.settings.keyboard.recording();
        let keyboard_owned = self.extensions.keyboard.owns_input(window);
        let scope = if dialog {
            ShortcutScope::Dialog
        } else if protected || keyboard_owned {
            ShortcutScope::NoClose
        } else {
            ShortcutScope::Desktop
        };
        self.extensions.shortcut_scope(scope);
        let panel = self.curves.context_panel(ctx, panel);
        let workspace = &mut self.desktop.workspace;
        let piano_window = if workspace.windows.iter().any(|w| w.panel == Panel::Piano) {
            window == "detached:piano"
        } else {
            window == "main" && workspace.maximized.is_none_or(|p| p == Panel::Piano)
        };
        let active = piano_window
            && workspace.active(Panel::Piano)
            && !blocked
            && !dialog
            && !self.dock.previewing()
            && !ctx.egui_wants_keyboard_input();
        let panel = if self
            .canvas
            .prepare_piano_hover(ctx, doc, &self.state, active)
        {
            Panel::Piano
        } else {
            panel
        };
        let mut view = self.view_context(ctx, doc, panel, window, true);
        tap_tempo::remember_press(ctx, &view);
        mouse::prepare(
            ctx,
            &self.desktop,
            &self.extensions,
            &view,
            blocked || dialog,
        );
        if blocked || dialog {
            if self.settings.open && ctx.input(|i| i.focused && !i.viewport().close_requested()) {
                self.extensions.keyboard.suspend(window);
            } else {
                self.extensions.keyboard.cancel(window);
            }
        }
        let suspended = keyboard_owned && !self.extensions.keyboard.owns_input(window);
        let mut result = if self.detached.floating.repeated() {
            // Keep a chord started in the first pass, without dispatching it twice.
            None
        } else if blocked || (dialog && (protected || suspended)) {
            self.extensions.clear_pending();
            None
        } else if self.extensions.pending.is_some() {
            self.extensions.hints = actions::Hints::default();
            None
        } else {
            let result = self.extensions.shortcut(ctx, &self.desktop, &view);
            if let Some(cmd) = &mut self.extensions.pending {
                tap_tempo::stamp(ctx, &view, cmd, true);
            }
            result
        };
        if result == Some(CurveCancel) {
            self.curves.cancel();
            result = None;
        }
        if result == Some(TapTempo) {
            self.tap.open();
            let mut cmd = tap_tempo::tap();
            tap_tempo::stamp(ctx, &view, &mut cmd, true);
            self.extensions.pending = Some(cmd);
            result = None;
        }
        view["keyboard"] = self.extensions.keyboard.snapshot(&self.desktop, &view);
        self.views.push(view);
        result
    }
    pub(super) fn stamp_pending(&mut self, ctx: &Context, window: &str) {
        if let Some(id) = self.canvas.pending_action.take() {
            self.extensions.queue(&id);
        }
        if let Some(cmd) = &mut self.extensions.pending
            && cmd.get("window").is_none()
            && let Some(view) = self.views.iter().find(|v| v["window"] == window)
        {
            tap_tempo::stamp(ctx, view, cmd, false);
        }
    }
    pub(super) fn extension_request(&mut self) -> Option<Value> {
        let mut cmd = self
            .tap
            .next_reset(self.extensions.pending.as_ref())
            .or_else(|| self.extensions.pending.take())?;
        self.tap.track(&cmd);
        cmd["op"] = json!("execute_action");
        cmd["origin"] = json!("gui");
        Some(cmd)
    }
    pub(super) fn automation(&mut self, ctx: &Context, mut meta: Value) {
        if let Some(reg) = meta["actions"].as_array_mut() {
            self.extensions.registry = std::mem::take(reg);
        }
        if let Some(tasks) = meta["tasks"].as_array_mut() {
            self.extensions.tasks = std::mem::take(tasks);
        }
        if let Some(error) = meta["error"].as_str() {
            self.fail(error.to_string());
        }
        for event in meta["events"].as_array().into_iter().flatten() {
            let data = &event["data"];
            if event["topic"] == "ui" && self.workspace_event(ctx, data) {
                continue;
            }
            match data["id"].as_str() {
                Some("keyboard.activate_layer") if event["topic"] == "ui" => {
                    if let (Some(window), Some(layer)) =
                        (data["window"].as_str(), data["arguments"]["layer"].as_str())
                        && self
                            .doc
                            .as_ref()
                            .is_some_and(|doc| data["revision"] == doc.revision)
                        && self.views.iter().any(|v| v["window"] == window)
                    {
                        self.extensions.activate_layer(&self.desktop, window, layer);
                    }
                }
                Some("ui.piano_overlay") => self.canvas.set_piano_overlay(data),
                Some("ui.show_panel") => {
                    if let Some(p) = self.desktop.panels.all().find(|p| {
                        data["arguments"]["panel"] == p.id()
                            && !self.desktop.workspace.disabled.contains(p)
                    }) {
                        self.desktop.workspace.apply(Op::Show(p));
                        self.focus = Some(p);
                        self.detached
                            .floating
                            .activate(floating::Target::Detached(p));
                    }
                }
                Some("ui.set_tool") => match data["arguments"]["tool"].as_str() {
                    Some("select") => self.canvas.tool = Tool::Select,
                    Some("draw") => self.canvas.tool = Tool::Draw,
                    Some("erase") => self.canvas.tool = Tool::Erase,
                    _ => {}
                },
                _ => {
                    if data["state"] == "failed"
                        && let Some(t) = self
                            .extensions
                            .tasks
                            .iter()
                            .find(|t| t["job"] == data["job"])
                    {
                        self.fail(t["error"].as_str().unwrap_or("Operation failed").into());
                    }
                }
            }
        }
    }
    pub(super) fn execute(
        &mut self,
        action: Action,
        doc: &Document,
        ctx: &Context,
    ) -> Option<Value> {
        self.execute_at(action, doc, ctx, None)
    }
    pub(super) fn execute_at(
        &mut self,
        action: Action,
        doc: &Document,
        ctx: &Context,
        target: Option<&Status>,
    ) -> Option<Value> {
        if common_edits::handles(action) {
            return self.common_edit(ctx, action, doc, target);
        }
        let s = target.unwrap_or(&self.state);
        let rev = doc.revision;
        if action.id().starts_with("curve.") {
            if self.desktop.workspace.disabled.contains(&Panel::Curves) {
                return None;
            }
            return self
                .curves
                .command(ctx, action, doc, &mut self.desktop.curves);
        }
        if let Some(p) = actions::panel(action) {
            if self.desktop.workspace.disabled.contains(&p) {
                return None;
            }
            self.desktop.workspace.apply(Op::Show(p));
            self.focus = Some(p);
            self.detached
                .floating
                .activate(floating::Target::Detached(p));
            ctx.request_repaint();
            return None;
        }
        match action {
            Play => return Some(json!({"op":if s.playing{"pause"}else{"play"}})),
            Stop => return Some(json!({"op":"stop"})),
            StopSounds | StopTrackSounds => {
                if self.silence_blocker(action, doc, s).is_some() {
                    return None;
                }
                return Some(if action == StopTrackSounds {
                    json!({"op":"stop_sounds","track":s.track.as_deref()?})
                } else {
                    json!({"op":"stop_sounds"})
                });
            }
            Loop => return Some(json!({"op":"loop","enabled":!s.looping})),
            ResetLoopRange => {
                doc.project.as_ref()?;
                let command = actions::reset_loop_range();
                crate::music_controls::stage_loop(ctx, doc, &command);
                return Some(command);
            }
            ClearMuteSolo => return actions::clear_mute_solo(doc),
            Click => return Some(json!({"op":"set_transport","metronome":!s.metronome})),
            RecoverMidi | PrependMidi => {
                let operation = if action == RecoverMidi {
                    velto_protocol::retrospective::Action::Recover
                } else {
                    velto_protocol::retrospective::Action::Prepend
                };
                return crate::retrospective::request(
                    operation,
                    doc,
                    s,
                    self.settings.retrospective_midi.as_ref()?,
                );
            }
            Undo | Redo => {
                return self.replay_history(action, rev, Origin::capture(ctx));
            }
            PersistProjectId => {
                return self
                    .can_persist_project_id(doc)
                    .then(|| json!({"op":"persist_project_id","revision":rev}));
            }
            AddTrack => return Some(json!({"op":"edit_track","action":"add","revision":rev})),
            AddClip => {
                let project = doc.project.as_ref()?;
                let bypass = self
                    .desktop
                    .gestures
                    .bypass_snap(ctx.input(|i| i.modifiers));
                let (start, length) = self.canvas.clip_at_cursor(
                    project,
                    s.beat,
                    self.desktop.snap_mode.effective(bypass),
                    self.desktop.grid,
                );
                return Some(
                    json!({"op":"edit_clip","action":"add","revision":rev,"track":s.track.as_ref()?,"start":start,"length":length}),
                );
            }
            Save | SaveAs | Copy => {
                if let Some(reason) = self.save_blocker(action, doc) {
                    self.fail(tr(self.settings.zh, reason));
                } else if action == Save {
                    return Some(json!({"op":"save_package","revision":rev}));
                } else {
                    floating::Target::File(Collect).activate(ctx);
                    self.begin_collection(
                        doc,
                        if action == SaveAs {
                            Output::SaveAs
                        } else {
                            Output::Copy
                        },
                    );
                }
            }
            Collect => {
                floating::Target::File(Collect).activate(ctx);
                self.begin_collection(doc, Output::Folder);
            }
            New | Open | Export | ImportMidi | ExportMidi | SaveTemplate | NewFromTemplate
            | RecoverBackup => {
                floating::Target::File(action).activate(ctx);
                self.file_action = Some(action);
                self.file_path.clear();
                self.collection.open.clear_grants();
                self.file_revision = rev;
                self.file_id.clear();
                self.template_ids = None;
                self.backups = None;
                if action == RecoverBackup {
                    return Some(json!({"op":"list_backups"}));
                }
                if action == NewFromTemplate {
                    return Some(json!({"op":"list_templates"}));
                }
            }
            DeleteNotes => return self.canvas.delete_notes(doc, s),
            CopyNotes | CutNotes | PasteNotes => return self.note_request(action, doc),
            DeleteClip => return self.canvas.delete_clip(doc, s),
            SplitClip => return self.canvas.split_clip(doc, s),
            SplitNotes => return self.canvas.split_notes(doc, s, self.desktop.grid),
            Delete => return self.canvas.delete(doc, s),
            Duplicate => return self.canvas.duplicate(doc, s),
            Up | Down => {
                return self
                    .canvas
                    .transpose(doc, s, if action == Up { 1 } else { -1 });
            }
            Quantize => return self.canvas.quantize(doc, s, self.desktop.grid),
            SelectAll => self.canvas.select_all(doc, s),
            Select => self.canvas.tool = Tool::Select,
            Draw => self.canvas.tool = Tool::Draw,
            Erase => self.canvas.tool = Tool::Erase,
            Settings => {
                self.settings.open = true;
                floating::Target::Settings.activate(ctx);
            }
            _ => {}
        }
        None
    }
    pub(super) fn header(&mut self, ui: &mut Ui, doc: &Document) -> Option<Action> {
        self.poll_project_open();
        let path = self.collection.project_path(doc);
        let review_source = self.close_prompt(ui.ctx(), path, doc.revision);
        let caption = titlebar::Caption::new(
            doc,
            path,
            self.draft.dirty || self.collection.package["dirty"] == true,
        );
        let bar = self.titlebar(ui, Some(caption));
        let mut menus = layout::child(
            ui,
            bar.menus,
            Id::new("main_menus"),
            Layout::left_to_right(Align::Center),
        );
        let mut pending = review_source
            .then_some(Source)
            .or(bar.settings.then_some(Settings));
        if bar.compact {
            let title = tr(self.settings.zh, "Menu");
            widgets::menu(&mut menus, Control::new(&bar.theme, &title).quiet(), |ui| {
                pending = self
                    .main_menus(ui, doc, self.desktop.theme.base)
                    .or(pending);
            });
        } else {
            pending = self.main_menus(&mut menus, doc, bar.theme).or(pending);
        }
        pending
    }

    pub(super) fn has_script_menu(&self) -> bool {
        self.extensions
            .registry
            .iter()
            .any(|a| a["kind"] != "builtin")
    }

    fn main_menus(&mut self, ui: &mut Ui, doc: &Document, theme: theme::Theme) -> Option<Action> {
        let zh = self.settings.zh;
        let t = |k: &str| tr(zh, k);
        let mut pending = None;
        for (name, items) in [
            (
                "File",
                &[
                    New,
                    NewFromTemplate,
                    Open,
                    Save,
                    SaveAs,
                    Copy,
                    SaveTemplate,
                    Collect,
                    RecoverBackup,
                    ImportMidi,
                    ExportMidi,
                    Export,
                ][..],
            ),
            (
                "Edit",
                &[
                    Undo,
                    Redo,
                    CutNotes,
                    CopyNotes,
                    PasteNotes,
                    AddTrack,
                    AddClip,
                    AutomateLastParameter,
                    Duplicate,
                    Delete,
                    SplitClip,
                    SplitNotes,
                    SelectAll,
                    Deselect,
                    Quantize,
                    Up,
                    Down,
                    OctaveUp,
                    OctaveDown,
                    ToggleMute,
                    ToggleSolo,
                    ClearMuteSolo,
                ][..],
            ),
            ("View", &[][..]),
            (
                "Tools",
                &[
                    Select,
                    Draw,
                    Erase,
                    ToggleDraw,
                    ToggleSnap,
                    Fit,
                    ZoomSelection,
                    ZoomIn,
                    ZoomOut,
                    Play,
                    Stop,
                    StopSounds,
                    StopTrackSounds,
                    Loop,
                    Click,
                ][..],
            ),
        ] {
            if name == "View" {
                self.view_menu(ui, theme);
                continue;
            }
            widgets::menu(ui, Control::new(&theme, &t(name)).quiet(), |ui| {
                for &a in items {
                    let hint = self.extensions.hints.action(a);
                    let mut label = t(a.name());
                    let blocker = match a {
                        Save | SaveAs | Copy => self.save_blocker(a, doc),
                        StopSounds | StopTrackSounds => self.silence_blocker(a, doc, &self.state),
                        AutomateLastParameter => {
                            if let Some(target) = self.last_automation_label(ui.ctx(), doc) {
                                label.push_str(" · ");
                                label.push_str(&target);
                                None
                            } else {
                                Some(crate::last_automation::UNAVAILABLE)
                            }
                        }
                        _ => None,
                    };
                    let enabled = match a {
                        Undo | Redo => self.history_available(a),
                        CopyNotes | CutNotes | PasteNotes => self.note_view(a, doc).is_some(),
                        ClearMuteSolo => actions::clear_mute_solo(doc).is_some(),
                        _ => blocker.is_none(),
                    };
                    let mut item = ui.add_enabled(enabled, Button::new(label).shortcut_text(hint));
                    if let Some(reason) = blocker {
                        item = item.on_disabled_hover_text(t(reason));
                    } else if a == Save {
                        item = item.on_hover_text(t("Save all pending changes in this workspace, including other editors’ changes."));
                    }
                    if item.clicked() {
                        pending = Some(a);
                        ui.close();
                    }
                }
                if name == "File" {
                    let mut recent = self
                        .settings
                        .recent
                        .iter()
                        .filter(|path| sessions::is_package(path))
                        .peekable();
                    if recent.peek().is_some() {
                        ui.separator();
                        ui.label(t("Recent projects"));
                    }
                    for path in recent {
                        if ui.button(widgets::display_path(path)).clicked() {
                            floating::Target::File(Open).activate(ui.ctx());
                            self.file_action = Some(Open);
                            self.file_path = path.clone();
                            self.collection.open.clear_grants();
                            ui.close();
                        }
                    }
                }
            });
        }
        if self.has_script_menu() {
            widgets::menu(ui, Control::new(&theme, &t("Scripts")).quiet(), |ui| {
                self.extensions.menu(ui, &self.desktop, zh)
            });
        }
        widgets::menu(ui, Control::new(&theme, &t("Layout")).quiet(), |ui| {
            self.settings
                .layouts(ui, &mut self.desktop, &mut self.detached)
        });
        pending
    }

    fn view_menu(&mut self, ui: &mut Ui, theme: theme::Theme) {
        let zh = self.settings.zh;
        let t = |k: &str| tr(zh, k);
        widgets::menu(ui, Control::new(&theme, &t("View")).quiet(), |ui| {
            let theme = self.desktop.theme.base;
            if ui.button(t("Manage panels")).clicked() {
                self.panel_editor.open = true;
                floating::Target::Panels.activate(ui.ctx());
                ui.close();
            }
            ui.separator();
            widgets::scroll(ui.id().with("panels"), false)
                .max_height(400.)
                .show(ui, |ui| {
                    for p in self.desktop.panels.all() {
                        if self.desktop.workspace.disabled.contains(&p) {
                            continue;
                        }
                        let active = self.desktop.workspace.active(p);
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    Button::selectable(active, p.title(zh, &self.desktop.panels))
                                        .shortcut_text(self.extensions.hints.panel(p)),
                                )
                                .on_hover_text(p.id())
                                .clicked()
                            {
                                self.dock.op = Some(Op::Show(p));
                                ui.close();
                            }
                            if widgets::hint(
                                ui.add(
                                    Control::new(&theme, &t("Detach"))
                                        .quiet()
                                        .icon(Icon::Detach),
                                ),
                                t("Detach"),
                            )
                            .clicked()
                            {
                                self.dock.op = Some(Op::Detach(p));
                                ui.close();
                            }
                            if widgets::hint(
                                ui.add(Control::new(&theme, &t("Hide")).quiet().icon(Icon::Close)),
                                t("Hide"),
                            )
                            .clicked()
                            {
                                self.dock.op = Some(Op::Hide(p));
                                ui.close();
                            }
                        });
                    }
                });
        });
    }

    pub(crate) fn cancel_file_dialog(&mut self) {
        self.file_action = None;
        self.collection.staged = None;
    }

    pub(super) fn file_dialog(&mut self, ctx: &Context, doc: &Document) -> Option<Value> {
        self.collection.staged = None;
        let a = self.file_action?;
        if a == Export {
            return self.export_dialog(ctx, doc);
        }
        let (op, ext) = match a {
            Open | New => ("open_session", "veltopack"),
            NewFromTemplate => ("new_from_template", "veltopack"),
            SaveTemplate => ("save_template", ""),
            Collect => (self.collection.output.op(), ""),
            RecoverBackup => ("recover_backup", "veltopack"),
            ImportMidi => ("import_midi", "mid"),
            ExportMidi => ("export_midi", "mid"),
            _ => return None,
        };
        let zh = self.settings.zh;
        let t = |k: &str| tr(zh, k);
        let mut open = true;
        let mut request = None;
        let template = matches!(a, SaveTemplate | NewFromTemplate);
        let needs_id = template || a == RecoverBackup;
        let stale = needs_id && doc.revision != self.file_revision;
        let mut submitted = false;
        let title = if a == Collect {
            self.collection.output.title()
        } else {
            a.name()
        };
        let bounds = ctx.content_rect();
        let initial = Rect::from_center_size(bounds.center(), vec2(512., 420.).min(bounds.size()));
        floating::Target::File(a).show(
            ctx,
            egui::Window::new(t(title))
                .id(Id::new("files"))
                .default_rect(initial)
                .resizable(true)
                .vscroll(matches!(a, Collect | Open | New)),
            egui::Frame::window(&ctx.global_style()),
            &mut open,
            |ui| {
                if a == Collect {
                    request = self.collection_fields(ui, doc);
                    return;
                }
                if a == RecoverBackup {
                    ui.label(t(
                        "Recovery saves a new copy and keeps the current project open.",
                    ));
                    match &self.backups {
                        None => {
                            ui.spinner();
                        }
                        Some(entries) if entries.is_empty() => {
                            ui.label(t("No backups available."));
                        }
                        Some(entries) => {
                            let now = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as u64;
                            ScrollArea::vertical().max_height(180.).show(ui, |ui| {
                                for entry in entries {
                                    let minutes = now.saturating_sub(entry.created_ms) / 60_000;
                                    let name = entry
                                        .file
                                        .file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy();
                                    let label = format!(
                                        "{name}  ·  {minutes} {}  ·  #{}",
                                        t("min ago"),
                                        entry.revision
                                    );
                                    ui.selectable_value(&mut self.file_id, entry.id.clone(), label)
                                        .on_hover_text(widgets::display_path(
                                            &entry.file.to_string_lossy(),
                                        ));
                                }
                            });
                        }
                    }
                }
                if a == NewFromTemplate {
                    ui.label(t(
                        "Create the project in a separate window. This project stays open.",
                    ));
                    match &self.template_ids {
                        None => {
                            ui.spinner();
                        }
                        Some(ids) if ids.is_empty() => {
                            ui.label(t("No templates yet. Use File > Save as template first."));
                        }
                        Some(ids) => {
                            ScrollArea::vertical().max_height(150.).show(ui, |ui| {
                                for id in ids {
                                    ui.selectable_value(&mut self.file_id, id.clone(), id);
                                }
                            });
                        }
                    }
                }
                ui.label(t(if a == SaveTemplate {
                    "Template name"
                } else {
                    "Relative paths use the current project folder."
                }));
                ui.horizontal(|ui| {
                    if a == SaveTemplate {
                        widgets::text_field(ui, TextEdit::singleline(&mut self.file_id));
                        return;
                    }
                    let width = ui.available_width() - 88.;
                    if widgets::path_field(ui, &mut self.file_path, format!("name.{ext}"), width)
                        .changed()
                    {
                        self.collection.open.clear_grants();
                    }
                    #[cfg(any(windows, target_os = "macos"))]
                    if ui.button(t("Browse")).clicked() {
                        let mut dialog = rfd::FileDialog::new().add_filter(
                            ext,
                            if ext == "mid" {
                                &["mid", "midi"][..]
                            } else {
                                std::slice::from_ref(&ext)
                            },
                        );
                        let base = self.collection.project_path(doc);
                        if let Some(dir) = std::path::Path::new(base).parent() {
                            dialog = dialog.set_directory(dir);
                        }
                        if let Some(path) = if matches!(a, Open | ImportMidi) {
                            dialog.pick_file()
                        } else {
                            dialog.save_file()
                        } {
                            self.file_path = path.to_string_lossy().into_owned();
                            self.collection.open.clear_grants();
                        }
                    }
                });
                if matches!(a, Open | New) {
                    submitted = self.open_session_fields(ui, doc, a == New);
                    return;
                }
                let destination = if matches!(a, NewFromTemplate | RecoverBackup) {
                    match self.collection.package_destination(&self.file_path) {
                        Ok(path) => {
                            ui.strong(widgets::display_path(&path));
                            Some(path)
                        }
                        Err(reason) => {
                            if !self.file_path.trim().is_empty() {
                                ui.colored_label(self.desktop.theme.warning, t(reason));
                            }
                            None
                        }
                    }
                } else if !self.file_path.trim().is_empty() {
                    Some(self.collection.destination(&self.file_path))
                } else {
                    None
                };
                let dirty = self.draft.dirty && matches!(a, SaveTemplate | ImportMidi);
                if a == ImportMidi {
                    if let Some(track) = &self.state.track {
                        let beat = self.state.beat;
                        let label = format!(
                            "{} · {track} · {} {beat:.3}",
                            t("Add controls only"),
                            t("Beat")
                        );
                        if ui
                            .add_enabled(
                                !dirty && !self.file_path.trim().is_empty(),
                                Button::new(label),
                            )
                            .clicked()
                        {
                            request = Some(
                                json!({"op":"import_midi_controls","revision":doc.revision,
                                "path":self.collection.destination(&self.file_path),"track":track,"beat":beat}),
                            );
                            submitted = true;
                        }
                        ui.separator();
                    }
                    ui.colored_label(
                        self.desktop.theme.warning,
                        t("Import replaces the current arrangement. Undo restores it."),
                    );
                }
                if stale {
                    ui.colored_label(
                        self.desktop.theme.warning,
                        t("Project changed. Reopen this dialog."),
                    );
                } else if dirty {
                    ui.colored_label(
                        self.desktop.theme.warning,
                        t(if a == SaveTemplate {
                            "Save or discard the source draft first."
                        } else {
                            "Save or discard the source draft before switching."
                        }),
                    );
                }
                let ready = !dirty
                    && !stale
                    && (a == SaveTemplate || destination.is_some())
                    && (!needs_id || !self.file_id.trim().is_empty());
                let submit = match a {
                    ImportMidi => "Replace arrangement",
                    SaveTemplate => "Save template",
                    NewFromTemplate => "Create project",
                    RecoverBackup => "Save recovered copy",
                    _ => a.name(),
                };
                if ui.add_enabled(ready, Button::new(t(submit))).clicked() {
                    let mut value = json!({"op":op});
                    if a != SaveTemplate
                        && let Some(path) = destination
                    {
                        value["path"] = json!(path);
                    }
                    if needs_id {
                        value["id"] = json!(self.file_id.trim());
                    }
                    if a != ExportMidi {
                        value["revision"] = json!(doc.revision);
                    }
                    request = Some(value);
                    submitted = a != Collect;
                }
            },
        );
        if !open || submitted {
            self.cancel_file_dialog();
            if a == Collect {
                return None;
            }
        } else if a == Collect {
            self.collection.staged = request.clone();
        }
        request
    }
    pub(super) fn status_bar(&mut self, ui: &mut Ui, doc: &Document, port: u16) {
        let t = self.desktop.theme.base;
        let zh = self.settings.zh;
        if let Some(view) = self.views.first() {
            self.extensions
                .keyboard
                .status(ui, &self.desktop, view, zh, &self.extensions.hints);
        }
        self.extensions
            .keyboard
            .recording_ui(ui, doc, &self.state, &self.settings.ports, zh);
        self.notifications.history(ui, &t, zh);
        let message = if let Some(label) = self.extensions.pending_label("main", zh) {
            Some(label)
        } else if let Some(e) = &self.offline {
            Some(e.clone())
        } else if let Some(status) = &self.state.export
            && !status.done
            && status.error.is_none()
        {
            Some(format!(
                "{}  {:.0}%",
                tr(zh, "Export audio"),
                crate::exports::progress_percent(status.written, status.frames)
            ))
        } else {
            None
        };
        if let Some(message) = message {
            let width = (ui.available_width() - 270.).max(60.);
            let color = if self.offline.is_some() {
                t.warning
            } else {
                t.muted
            };
            ui.add_sized(
                [width, 20.],
                Label::new(RichText::new(&message).size(12.).color(color)).truncate(),
            )
            .on_hover_text(message);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.colored_label(t.muted, format!("127.0.0.1:{port}"));
            ui.separator();
            if let Some(a) = &self.state.track {
                ui.colored_label(
                    t.muted,
                    format!("{}  /  {}", a, self.state.clip.as_deref().unwrap_or("—")),
                );
            }
        });
    }
}

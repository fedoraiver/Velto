use super::*;
use actions::Action::*;
use arrangement::Tool;
use widgets::{Control, Icon};

pub(crate) mod collection;
mod common_edits;
mod note_clipboard;
mod project_open;
mod transport;

pub(crate) use collection::Collection;
use collection::Output;

impl Studio {
    fn can_persist_project_id(&self, doc: &Document) -> bool {
        !self.draft.dirty
            && doc.error.is_none()
            && doc.project.as_ref().is_some_and(|p| !p.id_persisted)
    }

    fn view_context(&self, ctx: &Context, doc: &Document, panel: Panel, window: &str) -> Value {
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
        let mut canvas = self.canvas.context(doc, &self.state);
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
            view["tool"] = json!(self.desktop.curves.describe_tool());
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
        let mut view = self.view_context(ctx, doc, panel, window);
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
        let panel = self.curves.context_panel(ctx, panel);
        let mut view = self.view_context(ctx, doc, panel, window);
        tap_tempo::remember_press(ctx, &view);
        let blocked = self.settings.open
            || self.file_action.is_some()
            || self.offline.is_some()
            || self.panel_editor.open;
        mouse::prepare(ctx, &self.desktop, &self.extensions, &view, blocked);
        let mut result = if blocked {
            self.extensions.clear_pending();
            if self.settings.open && ctx.input(|i| i.focused && !i.viewport().close_requested()) {
                self.extensions.keyboard.suspend(window);
            } else {
                self.extensions.keyboard.cancel(window);
            }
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
        let mut cmd = self.extensions.pending.take()?;
        cmd["op"] = json!("execute_action");
        cmd["origin"] = json!("gui");
        Some(cmd)
    }
    pub(super) fn automation(&mut self, mut meta: Value) {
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
            if event["topic"] == "ui" && self.workspace_event(data) {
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
            return self.common_edit(action, doc, target);
        }
        let s = target.unwrap_or(&self.state);
        let rev = doc.revision;
        if action.id().starts_with("curve.") {
            if self.desktop.workspace.disabled.contains(&Panel::Curves) {
                return None;
            }
            return self.curves.command(action, doc, &mut self.desktop.curves);
        }
        if let Some(p) = actions::panel(action) {
            if self.desktop.workspace.disabled.contains(&p) {
                return None;
            }
            self.desktop.workspace.apply(Op::Show(p));
            self.focus = Some(p);
            ctx.request_repaint();
            return None;
        }
        match action {
            Play => return Some(json!({"op":if s.playing{"pause"}else{"play"}})),
            Stop => return Some(json!({"op":"stop"})),
            Loop => return Some(json!({"op":"loop","enabled":!s.looping})),
            Click => return Some(json!({"op":"set_transport","metronome":!s.metronome})),
            Undo | Redo => {
                return Some(json!({"op":if action==Undo{"undo"}else{"redo"},"revision":rev}));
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
            Collect => self.begin_collection(rev, Output::Folder),
            New | Open | Copy | Export | ImportMidi | ExportMidi | SaveTemplate
            | NewFromTemplate | RecoverBackup => {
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
            Fit => self.canvas.fit(),
            ZoomIn => self.canvas.zoom(1.4),
            ZoomOut => self.canvas.zoom(1. / 1.4),
            Settings => self.settings.open = true,
            _ => {}
        }
        None
    }
    pub(super) fn header(&mut self, ui: &mut Ui, doc: &Document) -> Option<Action> {
        self.poll_project_open();
        let zh = self.settings.zh;
        let t = |k: &str| tr(zh, k);
        let theme = self.desktop.theme.base;
        let mut pending = None;
        let gap = ui.spacing().item_spacing.x;
        let width = |label: &str| Control::new(&theme, &t(label)).size(ui).x + gap;
        let menus = ["File", "Edit", "Tools", "View", "Scripts", "Layout"]
            .iter()
            .map(|name| width(name))
            .sum::<f32>();
        let settings = width("Settings") + gap + 12.;
        let compact = ui.available_width() < menus + settings + 125.;
        crate::icon::image(ui, 23.).on_hover_text("Velto");
        if compact {
            widgets::menu(ui, Control::new(&theme, &t("Menu")).quiet(), |ui| {
                pending = self.main_menus(ui, doc);
            });
        } else {
            ui.label(
                RichText::new("Velto")
                    .font(theme.font_id(theme::TextRole::Title))
                    .strong(),
            );
            pending = self.main_menus(ui, doc);
        }
        let title_width = ui.available_width() - settings - 2. * gap;
        if title_width > 20. {
            widgets::divider(ui, &theme);
            let title = doc.project.as_ref().map_or("Velto", |p| p.title.as_str());
            let modified = if self.draft.dirty || self.collection.package["dirty"] == true {
                " *"
            } else {
                ""
            };
            ui.add_sized(
                [title_width, ui.available_height()],
                Label::new(RichText::new(format!("{title}{modified}")).strong()).truncate(),
            )
            .on_hover_text(self.collection.project_path(doc));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let response = ui.add(Control::new(&theme, &t("Settings")));
            if widgets::hint(
                response,
                self.extensions
                    .hints
                    .tooltip(Settings.id(), t(Settings.name())),
            )
            .clicked()
            {
                pending = Some(Settings);
            }
            let (r, _) = ui.allocate_exact_size(vec2(10., 12.), Sense::hover());
            ui.painter().circle_filled(
                r.center(),
                3.,
                if self.offline.is_some() {
                    theme.warning
                } else {
                    theme.success
                },
            );
        });
        pending
    }

    fn main_menus(&mut self, ui: &mut Ui, doc: &Document) -> Option<Action> {
        let zh = self.settings.zh;
        let t = |k: &str| tr(zh, k);
        let theme = self.desktop.theme.base;
        let mut pending = None;
        for (name, items) in [
            (
                "File",
                &[
                    New,
                    NewFromTemplate,
                    Open,
                    Copy,
                    Collect,
                    RecoverBackup,
                    SaveTemplate,
                    PersistProjectId,
                    ImportMidi,
                    ExportMidi,
                    Export,
                ][..],
            ),
            (
                "Edit",
                &[
                    Undo, Redo, CutNotes, CopyNotes, PasteNotes, AddTrack, AddClip, Duplicate,
                    Delete, SplitClip, SplitNotes, SelectAll, Deselect, Quantize, Up, Down,
                    OctaveUp, OctaveDown, ToggleMute, ToggleSolo,
                ][..],
            ),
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
                    Loop,
                    Click,
                ][..],
            ),
        ] {
            widgets::menu(ui, Control::new(&theme, &t(name)).quiet(), |ui| {
                for &a in items {
                    let hint = self.extensions.hints.action(a);
                    let enabled = match a {
                        Undo => self.state.can_undo,
                        Redo => self.state.can_redo,
                        CopyNotes | CutNotes | PasteNotes => self.note_view(a, doc).is_some(),
                        PersistProjectId => self.can_persist_project_id(doc),
                        _ => true,
                    };
                    if ui
                        .add_enabled(enabled, Button::new(t(a.name())).shortcut_text(hint))
                        .clicked()
                    {
                        pending = Some(a);
                        ui.close();
                    }
                    if a == Collect {
                        for target in [Output::Package, Output::Current] {
                            if target == Output::Current && !self.collection.has_package() {
                                continue;
                            }
                            if ui.button(t(target.title())).clicked() {
                                self.begin_collection(doc.revision, target);
                                ui.close();
                            }
                        }
                    }
                }
                if name == "File" && !self.settings.recent.is_empty() {
                    ui.separator();
                    ui.label(t("Recent projects"));
                    for path in &self.settings.recent {
                        if ui.button(path).clicked() {
                            self.file_action = Some(Open);
                            self.file_path = path.clone();
                            self.collection.open.clear_grants();
                            ui.close();
                        }
                    }
                }
            });
        }
        widgets::menu(ui, Control::new(&theme, &t("View")).quiet(), |ui| {
            if ui.button(t("Manage panels")).clicked() {
                self.panel_editor.open = true;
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
        if self
            .extensions
            .registry
            .iter()
            .any(|a| a["kind"] != "builtin")
        {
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

    pub(super) fn file_dialog(&mut self, ctx: &Context, doc: &Document) -> Option<Value> {
        let a = self.file_action?;
        if a == Export {
            return self.export_dialog(ctx, doc);
        }
        let (op, ext) = match a {
            Open => ("open_project", "velto"),
            New => ("new_project", "velto"),
            NewFromTemplate => ("new_from_template", "velto"),
            SaveTemplate => ("save_template", ""),
            Copy if self.collection.has_package() => ("pack_project", "veltopack"),
            Copy => ("save_copy", "velto"),
            Collect => (self.collection.output.op(), ""),
            RecoverBackup => ("recover_backup", "velto"),
            ImportMidi => ("import_midi", "mid"),
            ExportMidi => ("export_midi", "mid"),
            _ => return None,
        };
        let zh = self.settings.zh;
        let t = |k: &str| tr(zh, k);
        let mut open = true;
        let mut request = None;
        let template = matches!(a, SaveTemplate | NewFromTemplate);
        let separate = self.collection.separate_window();
        let package_copy = a == Copy && self.collection.has_package();
        let needs_id = template || a == RecoverBackup;
        let stale = needs_id && doc.revision != self.file_revision;
        let mut submitted = false;
        let title = if a == Collect {
            self.collection.output.title()
        } else {
            a.name()
        };
        egui::Window::new(t(title))
            .id(Id::new("files"))
            .open(&mut open)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(true)
            .default_width(512.)
            .vscroll(matches!(a, Collect | Open) || (a == New && separate))
            .show(ctx, |ui| {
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
                                        .on_hover_text(entry.file.display().to_string());
                                }
                            });
                        }
                    }
                }
                if a == NewFromTemplate {
                    if separate {
                        ui.label(t("Create the project in a separate window. This project stays open."));
                    }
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
                    let hint = if matches!(a, Open | Copy) && !package_copy {
                        "name.velto / name.veltopack".to_owned()
                    } else {
                        format!("name.{ext}")
                    };
                    if widgets::text_field(
                        ui,
                        TextEdit::singleline(&mut self.file_path)
                            .hint_text(hint)
                            .desired_width(ui.available_width() - 88.),
                    )
                    .changed()
                    {
                        self.collection.open.clear_grants();
                    }
                    #[cfg(windows)]
                    if ui.button(t("Browse")).clicked() {
                        let mut dialog = rfd::FileDialog::new().add_filter(
                            ext,
                            if matches!(a, Open | Copy) && !package_copy {
                                &["velto", "veltopack"][..]
                            } else if ext == "mid" {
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
                if a == Copy && let Some(output) = self.collection.copy_output(&self.file_path) {
                    if output == Output::Package {
                        self.collection.begin(output);
                        self.file_action = Some(Collect);
                    } else {
                        ui.label(t("Save a .veltopack copy, or use Collect project to save a .velto file with its media in a new folder."));
                        if ui.button(t("Collect project")).clicked() {
                            self.begin_collection(doc.revision, output);
                        }
                    }
                    return;
                }
                if (a == Open && self.collection.uses_manager(&self.file_path))
                    || (a == New && separate)
                {
                    submitted = self.open_session_fields(ui, doc, a == New);
                    return;
                }
                let dirty = self.draft.dirty && (matches!(a, SaveTemplate | New | Open | ImportMidi)
                    || (a == NewFromTemplate && !separate));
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
                            request =
                                Some(json!({"op":"import_midi_controls","revision":doc.revision,
                                "path":self.collection.destination(&self.file_path),"track":track,"beat":beat}));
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
                    && (a == SaveTemplate || !self.file_path.trim().is_empty())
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
                    if a != SaveTemplate {
                        value["path"] = json!(self.collection.destination(&self.file_path));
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
            });
        if !open || submitted || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.file_action = None;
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
        let warning = self.offline.is_some();
        let message = if let Some(label) = self.extensions.pending_label("main", zh) {
            label
        } else if let Some(e) = &self.offline {
            e.clone()
        } else if let Some(status) = &self.state.export
            && !status.done
            && status.error.is_none()
        {
            format!(
                "{}  {:.0}%",
                tr(zh, "Export audio"),
                100. * status.written as f64 / status.frames.max(1) as f64
            )
        } else {
            doc.file
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        let width = (ui.available_width() - 270.).max(60.);
        ui.add_sized(
            [width, 20.],
            Label::new(RichText::new(&message).size(12.).color(if warning {
                t.warning
            } else {
                t.muted
            }))
            .truncate(),
        )
        .on_hover_text(if warning { &message } else { &doc.file });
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

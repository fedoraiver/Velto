use super::*;
use actions::Action::*;
use arrangement::Tool;

impl Studio {
    fn can_persist_project_id(&self, doc: &Document) -> bool {
        !self.draft.dirty
            && doc.error.is_none()
            && doc.project.as_ref().is_some_and(|p| !p.id_persisted)
    }

    pub(super) fn shortcut(
        &mut self,
        ctx: &Context,
        doc: &Document,
        panel: Panel,
        window: &str,
    ) -> Option<Action> {
        let name = self.curves.context_panel(ctx, panel).id();
        let mut view = actions::context(
            ctx,
            doc,
            &self.state,
            &name,
            window,
            &self.canvas,
            self.desktop.grid,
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
        view["snap"] = json!(self.desktop.grid > 0.);
        if name == Panel::Curves.id() {
            view["tool"] = json!(self.desktop.curves.describe_tool());
            view["snap"] = json!(self.desktop.curves.snapping());
        }
        tap_tempo::remember_press(ctx, &view);
        let mut result = if self.settings.open
            || self.file_action.is_some()
            || self.offline.is_some()
            || self.panel_editor.open
        {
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
        let s = &self.state;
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
            if self.desktop.workspace.windows.iter().any(|w| w.panel == p) {
                ctx.send_viewport_cmd_to(p.viewport(), ViewportCommand::Focus);
            }
            self.desktop.workspace.apply(Op::Show(p));
            self.focus = Some(p);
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
                let start = s.beat.min(project.bar_start(project.bars));
                return Some(
                    json!({"op":"edit_clip","action":"add","revision":rev,"track":s.track.as_ref()?,"start":start}),
                );
            }
            New | Open | Copy | Export | ImportMidi | ExportMidi | SaveTemplate
            | NewFromTemplate | RecoverBackup => {
                self.file_action = Some(action);
                self.file_path.clear();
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
            DeleteClip => return self.canvas.delete_clip(doc, s),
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
        let zh = self.settings.zh;
        let t = |k: &str| tr(zh, k);
        let theme = self.desktop.theme;
        let mut pending = None;
        ui.label(RichText::new("Velto").size(17.).strong());
        ui.add_space(6.);
        for (name, items) in [
            (
                "File",
                &[
                    New,
                    NewFromTemplate,
                    Open,
                    Copy,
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
                    Undo, Redo, AddTrack, AddClip, Duplicate, Delete, SelectAll, Quantize, Up, Down,
                ][..],
            ),
            (
                "Tools",
                &[
                    Select, Draw, Erase, Fit, ZoomIn, ZoomOut, Play, Stop, Loop, Click,
                ][..],
            ),
        ] {
            ui.menu_button(t(name), |ui| {
                for &a in items {
                    let hint = self.extensions.hints.action(a);
                    let enabled = match a {
                        Undo => self.state.can_undo,
                        Redo => self.state.can_redo,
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
                }
                if name == "File" && !self.settings.recent.is_empty() {
                    ui.separator();
                    ui.label(t("Recent projects"));
                    for path in &self.settings.recent {
                        if ui.button(path).clicked() {
                            self.file_action = Some(Open);
                            self.file_path = path.clone();
                            ui.close();
                        }
                    }
                }
            });
        }
        ui.menu_button(t("View"), |ui| {
            if ui.button(t("Manage panels")).clicked() {
                self.panel_editor.open = true;
                ui.close();
            }
            ui.separator();
            ScrollArea::vertical().max_height(400.).show(ui, |ui| {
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
                            if self.desktop.workspace.windows.iter().any(|w| w.panel == p) {
                                ui.ctx()
                                    .send_viewport_cmd_to(p.viewport(), ViewportCommand::Focus);
                            }
                            self.dock.op = Some(Op::Show(p));
                            ui.close();
                        }
                        if ui.small_button("↗").on_hover_text(t("Detach")).clicked() {
                            self.dock.op = Some(Op::Detach(p));
                            ui.close();
                        }
                        if ui.small_button("×").on_hover_text(t("Hide")).clicked() {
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
            ui.menu_button(t("Scripts"), |ui| {
                self.extensions.menu(ui, &self.desktop, zh)
            });
        }
        ui.menu_button(t("Layout"), |ui| {
            self.settings.layouts(ui, &mut self.desktop)
        });
        ui.separator();
        let title = doc.project.as_ref().map_or("Velto", |p| p.title.as_str());
        let modified = if self.draft.dirty { " *" } else { "" };
        ui.add_sized(
            [(ui.available_width() - 166.).max(40.), 24.],
            Label::new(RichText::new(format!("{title}{modified}")).strong()).truncate(),
        )
        .on_hover_text(&doc.file);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .button(t("Settings"))
                .on_hover_text(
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

    pub(super) fn transport(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        action: &mut Option<Action>,
    ) -> Option<Value> {
        let zh = self.settings.zh;
        let t = |s: &str| tr(zh, s);
        let theme = self.desktop.theme;
        let theme = &theme;
        let s = &self.state;
        let mut command = None;
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0, theme.panel);
        ScrollArea::horizontal()
            .id_salt("transport")
            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let tooltip = |a: Action| self.extensions.hints.tooltip(a.id(), t(a.name()));
                    ui.spacing_mut().item_spacing.x = 5.;
                    ui.add_space(3.);
                    if widgets::transport(ui, true, s.playing, theme)
                        .on_hover_text(tooltip(Play))
                        .clicked()
                    {
                        *action = Some(Play);
                    }
                    if widgets::transport(ui, false, false, theme)
                        .on_hover_text(tooltip(Stop))
                        .clicked()
                    {
                        *action = Some(Stop);
                    }
                    for (a, on, name) in [(Loop, s.looping, "Loop"), (Click, s.metronome, "Click")]
                    {
                        if ui
                            .selectable_label(on, t(name))
                            .on_hover_text(tooltip(a))
                            .clicked()
                        {
                            *action = Some(a);
                        }
                    }
                    if let Some(p) = &doc.project {
                        let (bar, beat) = p.bar_position(s.beat);
                        let at = format!(
                            "{:03}.{:02}.{:02}",
                            bar,
                            beat as usize,
                            (s.beat.fract() * 100.) as usize
                        );
                        Frame::new()
                            .fill(theme.bg)
                            .inner_margin(Margin::symmetric(9, 4))
                            .corner_radius(theme.radius)
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(at).monospace().size(16.).color(theme.accent),
                                );
                            });
                        if let Some(n) = widgets::number(
                            ui,
                            p.tempo,
                            20.0..=400.,
                            self.desktop.sensitivity as f64 * 0.25,
                            2,
                            " BPM",
                        ) {
                            command =
                                Some(json!({"op":"set_tempo","tempo":n,"revision":doc.revision}));
                        }
                        self.tap.controls(
                            ui,
                            zh,
                            doc.revision,
                            &mut self.extensions.pending,
                            tooltip(TapTempo),
                        );
                        let (n, d) = p.meter_at(s.beat);
                        ui.colored_label(theme.muted, format!("{n}/{d}"));
                        if !p.time_map.tempos.is_empty() {
                            ui.label(format!("{:.2} BPM", p.tempo_at(s.beat)))
                                .on_hover_text(t("Tempo at playhead"));
                        }
                        if ui.button(t("Time map")).clicked() {
                            self.time_map = Some(crate::time_map::Editor::new(doc.revision, p));
                        }
                    }
                    ui.separator();
                    let options = [
                        (0., "Off"),
                        (0.125, "1/8"),
                        (0.25, "1/4"),
                        (1. / 3., "1/3"),
                        (0.5, "1/2"),
                        (1., "1"),
                        (2., "2"),
                        (4., "4"),
                    ];
                    let current = options
                        .iter()
                        .find(|(v, _)| *v == self.desktop.grid)
                        .map_or("Custom", |(_, s)| *s);
                    ComboBox::from_id_salt("grid")
                        .width(87.)
                        .selected_text(format!("{}  {}", t("Grid"), t(current)))
                        .show_ui(ui, |ui| {
                            ui.label(t("Snap in beats"));
                            for (v, label) in options {
                                ui.selectable_value(&mut self.desktop.grid, v, t(label));
                            }
                        });
                    for a in &self.desktop.toolbar {
                        let selected = matches!(
                            (a, self.canvas.tool),
                            (Select, Tool::Select) | (Draw, Tool::Draw) | (Erase, Tool::Erase)
                        );
                        let enabled = match a {
                            Undo => s.can_undo,
                            Redo => s.can_redo,
                            _ => true,
                        };
                        let name = match a {
                            AddTrack => format!("+ {}", t("Track")),
                            ZoomIn => "+".into(),
                            ZoomOut => "-".into(),
                            _ => t(a.name()),
                        };
                        if ui
                            .add_enabled(enabled, Button::selectable(selected, name))
                            .on_hover_text(tooltip(*a))
                            .clicked()
                        {
                            if *a == TapTempo {
                                self.extensions.pending = Some(tap_tempo::tap());
                            } else {
                                *action = Some(*a);
                            }
                        }
                    }
                    self.extensions.toolbar(ui, &self.desktop, zh);
                });
            });
        command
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
            Copy => ("save_copy", "velto"),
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
        let dirty = (template || matches!(a, New | Open | ImportMidi)) && self.draft.dirty;
        let needs_id = template || a == RecoverBackup;
        let stale = needs_id && doc.revision != self.file_revision;
        let mut submitted = false;
        egui::Window::new(t(a.name()))
            .id(Id::new("files"))
            .open(&mut open)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(true)
            .default_width(512.)
            .show(ctx, |ui| {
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
                        ui.text_edit_singleline(&mut self.file_id);
                        return;
                    }
                    ui.add(
                        TextEdit::singleline(&mut self.file_path)
                            .hint_text(format!("name.{ext}"))
                            .desired_width(ui.available_width() - 88.),
                    );
                    #[cfg(windows)]
                    if ui.button(t("Browse")).clicked() {
                        let mut dialog = rfd::FileDialog::new().add_filter(
                            ext,
                            if ext == "mid" {
                                &["mid", "midi"][..]
                            } else {
                                std::slice::from_ref(&ext)
                            },
                        );
                        if let Some(dir) = std::path::Path::new(&doc.file).parent() {
                            dialog = dialog.set_directory(dir);
                        }
                        if let Some(path) = if matches!(a, Open | ImportMidi) {
                            dialog.pick_file()
                        } else {
                            dialog.save_file()
                        } {
                            self.file_path = path.to_string_lossy().into_owned();
                        }
                    }
                });
                if a == ImportMidi {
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
                    SaveTemplate => "Save template",
                    NewFromTemplate => "Create project",
                    RecoverBackup => "Save recovered copy",
                    _ => a.name(),
                };
                if ui.add_enabled(ready, Button::new(t(submit))).clicked() {
                    let mut value = json!({"op":op});
                    if a != SaveTemplate {
                        value["path"] = json!(self.file_path.trim());
                    }
                    if needs_id {
                        value["id"] = json!(self.file_id.trim());
                    }
                    if a != ExportMidi {
                        value["revision"] = json!(doc.revision);
                    }
                    request = Some(value);
                    submitted = true;
                }
            });
        if !open || submitted || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.file_action = None;
        }
        request
    }
    pub(super) fn status_bar(&mut self, ui: &mut Ui, doc: &Document, port: u16) {
        let t = self.desktop.theme;
        let zh = self.settings.zh;
        if let Some(view) = self.views.first() {
            self.extensions
                .keyboard
                .status(ui, &self.desktop, view, zh, &self.extensions.hints);
        }
        self.extensions
            .keyboard
            .recording_ui(ui, doc, &self.state, zh);
        let error = self
            .offline
            .as_ref()
            .or(self.extensions.keyboard.error())
            .or(doc.error.as_ref())
            .or(self.settings.error.as_ref())
            .or(self.state.devices.input_error.as_ref())
            .or(self.settings.backup_error.as_ref())
            .or(self.state.audio_error.as_ref());
        let mut warning = error.is_some() || self.error;
        let message = if let Some(label) = self.extensions.pending_label("main", zh) {
            label
        } else if let Some(e) = error
            && !self.notice.is_empty()
        {
            // Recovery can succeed while the open document remains invalid.
            format!("{}  ·  {e}", self.notice)
        } else if let Some(e) = error {
            e.clone()
        } else if !self.notice.is_empty() {
            self.notice.clone()
        } else if let Some(status) = &self.state.export {
            let failed = self
                .state
                .exports
                .iter()
                .filter(|j| j.state == velto_protocol::ExportState::Failed)
                .count();
            if status.done && failed > 0 && self.state.exports.len() > 1 {
                warning = true;
                format!(
                    "{}  ·  {}  {failed}",
                    tr(zh, "Export queue"),
                    tr(zh, "Failed")
                )
            } else if let Some(e) = &status.error {
                warning = true;
                e.clone()
            } else if status.done {
                format!("{}  ·  {}", tr(zh, "Exported"), status.path)
            } else {
                format!(
                    "{}  {:.0}%",
                    tr(zh, "Export audio"),
                    100. * status.written as f64 / status.frames.max(1) as f64
                )
            }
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

//! The strip and its overflow menu present one ordered list of operations.
use super::*;
use crate::theme::{TextRole, Theme};
use velto_protocol::time_snap::SnapMode;

pub(super) const GRID: [(f64, &str); 7] = [
    (0.125, "1/8"),
    (0.25, "1/4"),
    (1. / 3., "1/3"),
    (0.5, "1/2"),
    (1., "1"),
    (2., "2"),
    (4., "4"),
];

pub(super) fn mode_label(mode: SnapMode) -> &'static str {
    match mode {
        SnapMode::Grid => "Grid",
        SnapMode::Relative => "Relative",
        SnapMode::Magnetic => "Magnetic",
        SnapMode::Continuous => "Continuous",
    }
}

enum Item {
    Action(Action, String),
    Tap,
    Tempo,
    Clock(String),
    Grid(String),
    Meter(String),
    Map,
    Script {
        id: String,
        name: String,
        description: String,
    },
}

impl Item {
    fn width(&self, ui: &Ui, t: &Theme, zh: bool) -> f32 {
        let button = |label: &str| Control::new(t, label).size(ui).x;
        let text = |label: &str, role| {
            ui.painter()
                .layout_no_wrap(label.into(), t.font_id(role), Color32::WHITE)
                .size()
                .x
                .ceil()
        };
        let spacing = ui.spacing();
        match self {
            Self::Action(Play | Stop | StopSounds, _) => {
                Control::new(t, "").icon(Icon::Play).size(ui).x
            }
            Self::Action(_, name) | Self::Script { name, .. } => button(name),
            Self::Tap => button(&tr(zh, "TAP")),
            Self::Tempo => {
                text("888.88", TextRole::Value)
                    + text(" BPM", TextRole::Parameter)
                    + 2. * spacing.button_padding.x
                    + 4.
            }
            Self::Clock(at) => {
                text(at, TextRole::Timecode)
                    + 18.
                    + t.component(theme::Component::Timecode).stroke.width * 2.
            }
            Self::Grid(label) => {
                text(label, TextRole::Parameter)
                    + spacing.icon_spacing
                    + spacing.icon_width
                    + 2. * spacing.button_padding.x
                    + 2.
            }
            Self::Meter(label) => button(label),
            Self::Map => button(&tr(zh, "Time map")),
        }
    }
}

impl Studio {
    fn strip_items(&self, doc: &Document) -> (Vec<Item>, usize) {
        let zh = self.settings.zh;
        let s = &self.state;
        let mut items = vec![
            Item::Action(Play, tr(zh, Play.name())),
            Item::Action(Stop, tr(zh, Stop.name())),
            Item::Action(StopSounds, tr(zh, StopSounds.name())),
        ];
        if let Some(p) = &doc.project {
            items.push(Item::Tap);
            items.push(Item::Tempo);
            let (n, d) = p.meter_at(s.beat);
            let mut label = format!("{n}/{d}");
            if !p.time_map.tempos.is_empty() {
                label.push_str(&format!("   {:.2} BPM", p.tempo_at(s.beat)));
            }
            items.push(Item::Meter(label));
            let (bar, beat) = p.bar_position(s.beat);
            items.push(Item::Clock(format!(
                "{bar:03}.{:02}.{:02}",
                beat as usize,
                (s.beat.fract() * 100.) as usize
            )));
        }
        items.push(Item::Action(Loop, tr(zh, "Loop")));
        items.push(Item::Action(Click, tr(zh, "Click")));
        let current = GRID
            .iter()
            .find(|(v, _)| *v == self.desktop.grid)
            .map_or("Custom", |(_, s)| *s);
        items.push(Item::Grid(format!(
            "{}  {}",
            tr(zh, mode_label(self.desktop.snap_mode)),
            tr(zh, current)
        )));
        if doc.project.is_some() {
            items.push(Item::Map);
        }
        let toolbar_start = items.len();
        items.extend(self.desktop.toolbar.iter().map(|&a| {
            let label = match a {
                AddTrack => format!("+ {}", tr(zh, "Track")),
                ZoomIn => "+".into(),
                ZoomOut => "−".into(),
                _ => tr(zh, a.name()),
            };
            Item::Action(a, label)
        }));
        items.extend(
            self.extensions
                .toolbar(&self.desktop)
                .map(|a| Item::Script {
                    id: a["id"].as_str().unwrap_or_default().into(),
                    name: a["name"].as_str().unwrap_or_default().into(),
                    description: a["description"].as_str().unwrap_or_default().into(),
                }),
        );
        (items, toolbar_start)
    }

    pub(crate) fn transport(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        action: &mut Option<Action>,
    ) -> Option<Value> {
        let zh = self.settings.zh;
        let t = self.desktop.theme.for_panel(Panel::Transport);
        ui.painter()
            .rect_filled(ui.available_rect_before_wrap(), 0, t.panel);
        let mut command = None;
        let mut open_range = false;
        ui.horizontal_centered(|ui| {
            let gap = (t.padding * 0.75).max(2.);
            ui.spacing_mut().item_spacing.x = gap;
            ui.add_space(gap);
            let (items, toolbar_start) = self.strip_items(doc);
            let slot = |i: usize| i.checked_sub(toolbar_start);
            let more_label = tr(zh, "More controls");
            let more = Control::new(&t, &more_label)
                .icon(Icon::More)
                .id(ui.id().with("more"));
            let mut room = ui.available_width() - gap;
            let widths: Vec<_> = items
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    item.width(ui, &t, zh) + gap + if i == toolbar_start { 1. + gap } else { 0. }
                })
                .collect();
            let overflow = widths.iter().sum::<f32>() > room;
            if overflow {
                room -= more.size(ui).x + gap;
            }
            let mut hidden = Vec::new();
            let mut toolbar_full = false;
            for (i, item) in items.iter().enumerate() {
                if widths[i] > room || toolbar_full {
                    toolbar_full |= i >= toolbar_start;
                    hidden.push((i, item));
                    continue;
                }
                if i == toolbar_start {
                    widgets::divider(ui, &t);
                }
                room -= widths[i];
                command = self
                    .strip_item(ui, doc, &t, item, slot(i), false, action, &mut open_range)
                    .or(command.take());
            }
            if !hidden.is_empty() {
                let menu = widgets::menu(ui, more, |ui| {
                    let size = ui.ctx().viewport_rect().size();
                    ui.set_width((size.x - 32.).clamp(100., 280.));
                    widgets::scroll(ui.id().with("overflow"), false)
                        .max_height((size.y - 40.).max(40.))
                        .show(ui, |ui| {
                            for (index, item) in hidden {
                                if index == toolbar_start {
                                    ui.separator();
                                }
                                command = self
                                    .strip_item(
                                        ui,
                                        doc,
                                        &t,
                                        item,
                                        slot(index),
                                        true,
                                        action,
                                        &mut open_range,
                                    )
                                    .or(command.take());
                            }
                        });
                });
                widgets::hint(menu, more_label);
            }
        });
        // A context menu replaces the overflow popup in egui's popup memory.
        // Keep drawing it here after the overflow menu closes.
        if self.offline.is_none() && doc.project.is_some() && ui.is_enabled() {
            let id = ui.id().with(("loop_range", &doc.file, doc.revision));
            if let Some(menu) = Popup::new(
                id,
                ui.ctx().clone(),
                PopupAnchor::PointerFixed,
                ui.layer_id(),
            )
            .open_memory(open_range.then_some(SetOpenCommand::Bool(true)))
            .kind(PopupKind::Menu)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.loop_range(ui, doc))
            {
                command = menu.inner.or(command);
            }
        }
        command
    }

    fn loop_range(&self, ui: &mut Ui, doc: &Document) -> Option<Value> {
        let text = |key| tr(self.settings.zh, key);
        let beats = doc.project.as_ref()?.beats();
        let (start, end) = crate::music_controls::loop_range(ui.ctx(), doc, &self.state);
        let end = if end == 0. { beats } else { end };
        let mut command = None;
        ui.strong(text("Loop range"));
        for (key, label, value, range) in [
            ("loop_start", "From", start, 0.0..=(end - 0.001).max(start)),
            ("loop_end", "To", end, (start + 0.001).min(end)..=beats),
        ] {
            ui.horizontal(|ui| {
                let speed = 0.125 * f64::from(self.desktop.sensitivity);
                if let Some(value) = widgets::number(ui, value, range, speed, 3, "") {
                    command = Some(json!({"op":"set_transport",(key):value}));
                }
                ui.label(text(label));
            });
        }
        ui.horizontal_wrapped(|ui| {
            let reset = ui.button(text("Entire song"));
            if widgets::hint(reset, self.extensions.hints.action(Action::ResetLoopRange)).clicked() {
                command = Some(crate::actions::reset_loop_range());
                ui.close();
            }
            if let Some((_, clip)) = arrangement::selected(doc, &self.state)
                && ui.button(text("Use clip")).clicked()
            {
                command = Some(json!({"op":"set_transport","loop_start":clip.start,"loop_end":clip.start+clip.length}));
                ui.close();
            }
        });
        if let Some(request) = &command {
            crate::music_controls::stage_loop(ui.ctx(), doc, request);
        }
        command
    }

    #[allow(clippy::too_many_arguments)]
    fn strip_item(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        theme: &Theme,
        item: &Item,
        toolbar_slot: Option<usize>,
        popup: bool,
        action: &mut Option<Action>,
        open_range: &mut bool,
    ) -> Option<Value> {
        let zh = self.settings.zh;
        let t = |s: &str| tr(zh, s);
        let view = self.views.last().unwrap_or(&Value::Null);
        let online = self.offline.is_none();
        let editable = online && doc.error.is_none() && doc.project.is_some();
        let id = ui.id().with(toolbar_slot);
        match item {
            Item::Action(a, label) => {
                let name = t(a.name());
                let mut button = Control::new(theme, if popup { &name } else { label })
                    .name(&name)
                    .id(id.with(a.id()));
                if !popup {
                    button = match a {
                        Play => button.icon(if self.state.playing {
                            Icon::Pause
                        } else {
                            Icon::Play
                        }),
                        Stop => button.icon(Icon::Stop),
                        StopSounds => button.icon(Icon::Silence),
                        _ => button,
                    };
                }
                button = match a {
                    Loop => button.selected(self.state.looping),
                    Click => button.selected(self.state.metronome),
                    Play => button.selected(self.state.playing),
                    Select => button.selected(self.canvas.tool == Tool::Select),
                    Draw => button.selected(self.canvas.tool == Tool::Draw),
                    Erase => button.selected(self.canvas.tool == Tool::Erase),
                    _ => button,
                };
                let enabled = match a {
                    Undo | Redo => self.history_available(*a),
                    Play | Stop | Loop | Click => online && doc.project.is_some(),
                    StopSounds | StopTrackSounds => {
                        self.silence_blocker(*a, doc, &self.state).is_none()
                    }
                    TapTempo => editable && self.extensions.available(a.id(), view),
                    PersistProjectId => online && self.can_persist_project_id(doc),
                    AddTrack => editable,
                    AddClip => editable && self.state.track.is_some(),
                    _ => true,
                };
                let r = ui.add_enabled(enabled, button);
                let mut hint = self.extensions.hints.tooltip(a.id(), name);
                if *a == StopSounds {
                    hint.push('\n');
                    hint.push_str(&t(
                        "End sounding notes and effect tails without moving the playhead.",
                    ));
                }
                if *a == Loop {
                    *open_range |= r.secondary_clicked();
                    hint.push_str(&format!("\n{}", t("Right-click to set the loop range")));
                }
                if widgets::hint(r, hint).clicked() {
                    if *a == TapTempo {
                        self.tap.open();
                        self.extensions.pending = Some(tap_tempo::tap());
                    } else {
                        *action = Some(*a);
                    }
                    if popup {
                        ui.close();
                    }
                }
            }
            Item::Tap => {
                let enabled = editable && self.extensions.available(TapTempo.id(), view);
                let label = t("TAP");
                let title = t("Open Tap Tempo");
                let r = ui.add_enabled(
                    enabled,
                    Control::new(theme, &label).id(id.with("tap")).name(&title),
                );
                if widgets::hint(r, title).clicked() {
                    self.tap.open();
                    if popup {
                        ui.close();
                    }
                }
            }
            Item::Tempo => {
                return ui
                    .add_enabled_ui(editable, |ui| {
                        crate::music_controls::Number::Tempo.number(
                            ui,
                            doc,
                            f64::from(self.desktop.sensitivity),
                            " BPM",
                        )
                    })
                    .inner;
            }
            Item::Clock(at) => theme.timecode(ui, at),
            Item::Grid(label) => {
                let choose = |ui: &mut Ui| {
                    if !self.can_edit_grid() {
                        ui.disable();
                    }
                    ui.label(t("Time snap"));
                    for mode in SnapMode::ALL {
                        if ui
                            .selectable_label(self.desktop.snap_mode == mode, t(mode_label(mode)))
                            .clicked()
                        {
                            self.edit_grid(|d| d.snap_mode = mode);
                        }
                    }
                    ui.separator();
                    ui.label(t("Grid spacing (beats)"));
                    ui.horizontal_wrapped(|ui| {
                        for (value, label) in GRID {
                            if ui
                                .selectable_label(self.desktop.grid == value, label)
                                .clicked()
                            {
                                self.edit_grid(|d| d.grid = value);
                                ui.close();
                            }
                        }
                    });
                    ui.weak(t("Grid visibility does not change snapping."));
                };
                if popup {
                    // Keep toolbar actions reachable below the grid in narrow windows.
                    ui.menu_button(label, choose);
                } else {
                    widgets::dropdown(
                        ui,
                        ComboBox::from_id_salt("grid")
                            .width(0.)
                            .selected_text(label),
                        choose,
                    );
                }
            }
            Item::Meter(label) => {
                let p = doc.project.as_ref()?;
                let name = t("Time signature");
                let r = ui.add_enabled(
                    editable,
                    Control::new(theme, label).name(&name).id(id.with("meter")),
                );
                let mut hint = name;
                let grouping = p.grouping_at(self.state.beat);
                for (key, lengths) in [("Groups", &grouping.groups), ("Accents", &grouping.accents)]
                {
                    if !lengths.is_empty() {
                        hint.push_str(&format!(
                            " · {} {}",
                            t(key),
                            velto_protocol::time_map::Grouping::lengths(lengths)
                        ));
                    }
                }
                if !p.time_map.tempos.is_empty() {
                    hint.push_str(&format!(" · {}", t("Tempo at playhead")));
                }
                if widgets::hint(r, hint).clicked() {
                    crate::floating::Target::TimeMap.activate(ui.ctx());
                    self.time_map = Some(crate::time_map::Editor::meter(
                        doc.revision,
                        p,
                        self.state.beat,
                    ));
                    if popup {
                        ui.close();
                    }
                }
            }
            Item::Map => {
                if ui
                    .add_enabled(
                        editable,
                        Control::new(theme, &t("Time map")).id(id.with("map")),
                    )
                    .clicked()
                {
                    crate::floating::Target::TimeMap.activate(ui.ctx());
                    self.time_map = Some(crate::time_map::Editor::new(
                        doc.revision,
                        doc.project.as_ref()?,
                    ));
                    if popup {
                        ui.close();
                    }
                }
            }
            Item::Script {
                id: command,
                name,
                description,
            } => {
                let enabled = online && self.extensions.available(command, view);
                let r = ui.add_enabled(enabled, Control::new(theme, name).id(id.with(command)));
                if widgets::hint(r, self.extensions.hints.tooltip(command, description)).clicked() {
                    self.extensions.queue(command);
                    if popup {
                        ui.close();
                    }
                }
            }
        }
        None
    }
}

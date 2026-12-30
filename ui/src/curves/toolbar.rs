use super::*;
use Action::{
    CurveAll, CurveApply, CurveCancel, CurveDelete, CurveDetach, CurveQuantize, CurveResample,
    CurveSnapX, CurveSnapY, CurveStaircase,
};

pub(super) fn action_button(
    ui: &mut Ui,
    action: Action,
    label: &str,
    hints: &Hints,
    zh: bool,
) -> bool {
    ui.button(tr(zh, label))
        .on_hover_text(hints.tooltip(action.id(), tr(zh, action.name())))
        .clicked()
}

impl Editor {
    fn lane_list(&mut self, ui: &mut Ui, c: &Curves, zh: bool) {
        let t = |s: &str| tr(zh, s);
        ui.menu_button(format!("{} · {}", t("Lanes"), self.lanes.len()), |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.multi, false, t("Focused only"));
                ui.selectable_value(&mut self.multi, true, t("Edit together"));
            });
            ui.separator();
            ScrollArea::vertical().max_height(260.).show(ui, |ui| {
                for i in &c.instances {
                    ui.horizontal(|ui| {
                        let mut included = self.lanes.contains(&i.id);
                        if ui
                            .add_enabled(
                                !included || self.lanes.len() > 1,
                                Checkbox::without_text(&mut included),
                            )
                            .changed()
                        {
                            if included {
                                self.lanes.push(i.id.clone());
                            } else {
                                self.lanes.retain(|id| id != &i.id);
                                if i.id == self.focus {
                                    self.focus_lane(&self.lanes[0].clone());
                                }
                            }
                            self.selected.clear();
                        }
                        if ui
                            .selectable_label(
                                self.focus == i.id,
                                format!("{} · {} → {}", i.id, i.source, i.target),
                            )
                            .clicked()
                        {
                            if !self.lanes.contains(&i.id) {
                                self.lanes.push(i.id.clone());
                            }
                            self.focus_lane(&i.id);
                        }
                    });
                }
            });
        });
    }

    fn operations(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        settings: &Settings,
        hints: &Hints,
        zh: bool,
    ) -> Option<Action> {
        let mut action = None;
        let t = |s: &str| tr(zh, s);
        ui.menu_button(t("Edit"), |ui| {
            for a in [
                CurveAll,
                CurveDelete,
                CurveQuantize,
                CurveResample,
                CurveStaircase,
                CurveDetach,
            ] {
                if ui
                    .add(Button::new(t(a.name())).shortcut_text(hints.action(a)))
                    .clicked()
                {
                    action = Some(a);
                    ui.close();
                }
            }
            if !self.selected.is_empty() {
                ui.separator();
                ui.label(t("Transform selection"));
                Grid::new("transform").num_columns(2).show(ui, |ui| {
                    for (label, value, range) in [
                        (
                            "Shift beats",
                            &mut self.transform.shift,
                            -131072.0..=131072.,
                        ),
                        ("Scale time", &mut self.transform.time, 0.001..=100.),
                        ("Shift Y", &mut self.transform.lift, -1.0..=1.),
                        ("Scale Y", &mut self.transform.gain, -10.0..=10.),
                    ] {
                        ui.label(t(label));
                        ui.add(DragValue::new(value).speed(0.01).range(range));
                        ui.end_row();
                    }
                });
                if ui.button(t("Preview transform")).clicked() {
                    self.stage(ui.ctx(), doc, Edit::Move(self.transform), settings);
                    ui.close();
                }
                if let Some(p) = self.picked
                    && ui.button(t("Use picked value")).clicked()
                {
                    self.stage(ui.ctx(), doc, Edit::Level(p.value), settings);
                    ui.close();
                }
            }
        });
        action
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        settings: &mut Settings,
        hints: &Hints,
        zh: bool,
        standalone: bool,
    ) -> Option<Value> {
        let c = &doc.project.as_ref()?.curves;
        let t = |s: &str| tr(zh, s);
        let mut cmd = None;
        let mut action = None;
        ScrollArea::horizontal()
            .id_salt("curve-tools")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.;
                    if self.preview.is_some() || self.drag.is_some() {
                        if action_button(ui, CurveCancel, "Cancel", hints, zh) {
                            action = Some(CurveCancel);
                        }
                        if self.drag.is_none() && action_button(ui, CurveApply, "Apply", hints, zh)
                        {
                            action = Some(CurveApply);
                        }
                        if let Some(p) = &self.preview {
                            let count: usize = p
                                .batch
                                .changes
                                .iter()
                                .map(|change| match change {
                                    CurveChange::ReplaceRange { points, .. }
                                    | CurveChange::Brush { points, .. } => points.len(),
                                    _ => 0,
                                })
                                .sum();
                            ui.label(format!(
                                "{count} {} · {} {}",
                                t("points"),
                                p.batch.conflicts,
                                t("conflicts")
                            ));
                        }
                        return;
                    }
                    if action_button(ui, Action::CurveTransfer, "Import / export", hints, zh) {
                        action = Some(Action::CurveTransfer);
                        return;
                    }
                    cmd = self.binding_menu(ui, doc, status, zh, false);
                    let Some(lane) = Lane::get(c, &self.focus) else {
                        return;
                    };
                    self.lane_list(ui, c, zh);
                    ui.separator();
                    let current = TOOLS
                        .iter()
                        .find(|(tool, _)| *tool == settings.tool)
                        .unwrap()
                        .1;
                    ui.menu_button(t(current.name()), |ui| {
                        for (tool, a) in TOOLS {
                            if ui
                                .add(
                                    Button::selectable(settings.tool == tool, t(a.name()))
                                        .shortcut_text(hints.action(a)),
                                )
                                .clicked()
                            {
                                action = Some(a);
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text(hints.tooltip(current.id(), t(current.name())));
                    if matches!(
                        settings.tool,
                        Tool::Pencil | Tool::Line | Tool::Step | Tool::Bezier
                    ) {
                        let modes = [
                            (BrushMode::Replace, "Replace"),
                            (BrushMode::Add, "Add"),
                            (BrushMode::Subtract, "Subtract"),
                            (BrushMode::Multiply, "Multiply"),
                            (BrushMode::Minimum, "Minimum"),
                            (BrushMode::Maximum, "Maximum"),
                            (BrushMode::Mix, "Mix"),
                            (BrushMode::Smooth, "Smoothing"),
                        ];
                        let name = modes.iter().find(|(m, _)| *m == settings.mode).unwrap().1;
                        ui.menu_button(t(name), |ui| {
                            for (mode, label) in modes {
                                ui.selectable_value(&mut settings.mode, mode, t(label));
                            }
                            if settings.mode == BrushMode::Mix {
                                ui.add(Slider::new(&mut settings.mix, 0.0..=1.).text(t("Mix")));
                            } else if settings.mode == BrushMode::Smooth {
                                ui.add(
                                    Slider::new(&mut settings.smoothing, 0.0..=1.)
                                        .text(t("Smoothing")),
                                );
                            }
                        });
                    }
                    for (k, a, name) in [(0, CurveSnapX, "X"), (1, CurveSnapY, "Y")] {
                        if ui
                            .selectable_label(settings.grid.live[k], name)
                            .on_hover_text(hints.tooltip(a.id(), t(a.name())))
                            .clicked()
                        {
                            action = Some(a);
                        }
                    }
                    ui.menu_button(t("Grid"), |ui| {
                        ScrollArea::vertical()
                            .max_height(450.)
                            .show(ui, |ui| settings.grid.controls(ui, zh));
                        if action_button(ui, CurveQuantize, "Quantize points", hints, zh) {
                            action = Some(CurveQuantize);
                            ui.close();
                        }
                    });
                    action = self.operations(ui, doc, settings, hints, zh).or(action);
                    cmd = cmd.take().or_else(|| self.chain_menu(ui, doc, zh));
                    ui.toggle_value(&mut settings.overlay, t("Overlay"));
                    if standalone {
                        ui.menu_button(t("Zoom"), |ui| {
                            for (name, axis) in [
                                ("X", &mut self.viewport.time),
                                ("Y", &mut self.viewport.values),
                            ] {
                                let mut factor = axis.total / axis.visible;
                                let range = 1. / 16. ..=axis.total / axis.min_visible;
                                let slider = Slider::new(&mut factor, range)
                                    .logarithmic(true)
                                    .text(name);
                                if ui.add(slider).changed() {
                                    let span = axis.total / factor;
                                    axis.offset += (axis.visible - span) * 0.5;
                                    axis.visible = span;
                                }
                            }
                            ui.horizontal(|ui| {
                                ui.label(t("Start"));
                                ui.add(DragValue::new(&mut self.viewport.time.offset).speed(0.01));
                            });
                            if ui.button(t("Fit")).clicked() {
                                crate::zoom::queue(ui.ctx(), "curves", crate::zoom::Command::Fit);
                            }
                            if ui.button(t("Fit instance")).clicked() {
                                let time = &mut self.viewport.time;
                                time.visible = (lane.i.length as f32).max(time.min_visible);
                                time.offset = lane.i.start as f32;
                            }
                        });
                    }
                    ui.menu_button(t("Style"), |ui| {
                        ui.add(Slider::new(&mut settings.width, 0.5..=6.).text(t("Line width")));
                        ui.add(Slider::new(&mut settings.radius, 1.0..=8.).text(t("Point size")));
                        ui.add(
                            Slider::new(&mut settings.lane_height, 72.0..=380.)
                                .text(t("Lane height")),
                        );
                        ui.horizontal(|ui| {
                            let mut enabled = settings.tint.is_some();
                            if ui.checkbox(&mut enabled, t("Focus color")).changed() {
                                settings.tint = enabled.then_some(ui.visuals().hyperlink_color);
                            }
                            if let Some(color) = &mut settings.tint {
                                ui.color_edit_button_srgba(color);
                            }
                        });
                        ui.separator();
                        ui.add(
                            Slider::new(&mut settings.spacing, 0.0..=32.)
                                .text(t("Pencil spacing (px)")),
                        );
                        ui.add(
                            Slider::new(&mut settings.pressure, 0.0..=1.)
                                .text(t("Pressure mix")),
                        ).on_hover_text(t("Blend pencil and step values with pen pressure. Without pressure, use pointer height."));
                        ui.add(
                            Slider::new(&mut settings.brush, 1.0..=60.)
                                .text(t("Brush radius (px)")),
                        );
                        ui.add(
                            Slider::new(&mut settings.tension, 0.0..=0.5).text(t("Bézier tension")),
                        );
                        ui.add(Slider::new(&mut settings.smoothing, 0.0..=1.).text(t("Smoothing")));
                    });
                    cmd = cmd
                        .take()
                        .or_else(|| self.binding_menu(ui, doc, status, zh, true));
                    ui.separator();
                    let linked = c.instances_for(&lane.s.id).count();
                    ui.label(format!(
                        "{} → {} · {} {}",
                        lane.s.id,
                        lane.i.target,
                        linked,
                        t("linked")
                    ));
                    if self.multi {
                        ui.strong(t("Edit together"));
                    }
                    if let Some(p) = self.picked {
                        ui.label(format!(
                            "{:.4} · {:.4} {}",
                            p.beat,
                            lane.native(p.value),
                            lane.domain.unit
                        ));
                    }
                });
            });
        if let Some(action) = action {
            return self.command(ui.ctx(), action, doc, settings);
        }
        cmd
    }
}

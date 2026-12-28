//! Keep an editable draft until the complete ordered change can be submitted.
use super::*;
use CurveEffect::*;
use egui::containers::menu::{MenuButton, MenuConfig};

#[derive(Default)]
pub(super) struct Draft {
    key: Option<(u64, String)>,
    stages: Vec<CurveStage>,
    name: String,
    start: f64,
}

fn label(effect: CurveEffect) -> &'static str {
    match effect {
        Loop { .. } => "Cycles",
        Offset { .. } => "Offset",
        Invert => "Invert",
        Strength { .. } => "Strength",
        Smooth { .. } => "Smoothing",
        QuantizeTime { .. } => "Grid (beats)",
        QuantizeValue { .. } => "Grid (value)",
    }
}

impl Draft {
    fn controls(&mut self, ui: &mut Ui, zh: bool) {
        let t = |s: &str| tr(zh, s);
        let mut change = None;
        let length = self.stages.len();
        ScrollArea::vertical().max_height(230.).show(ui, |ui| {
            for (n, stage) in self.stages.iter_mut().enumerate() {
                ui.push_id(&stage.id, |ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut stage.enabled, t(label(stage.effect)))
                            .on_hover_text(&stage.id);
                        match &mut stage.effect {
                            Loop { cycles } => {
                                ui.add(DragValue::new(cycles).range(2..=256));
                            }
                            Offset { amount } => {
                                ui.add(DragValue::new(amount).speed(0.01).range(-1.0..=1.));
                            }
                            Strength { factor } => {
                                ui.add(DragValue::new(factor).speed(0.01).range(0.0..=8.));
                            }
                            Smooth { amount } => {
                                ui.add(DragValue::new(amount).speed(0.01).range(0.0..=1.));
                            }
                            QuantizeTime { beats } => {
                                ui.add(
                                    DragValue::new(beats)
                                        .speed(0.01)
                                        .range(1e-9..=131072.)
                                        .max_decimals(9),
                                );
                            }
                            QuantizeValue { step } => {
                                ui.add(
                                    DragValue::new(step)
                                        .speed(0.01)
                                        .range(1e-9..=1.)
                                        .max_decimals(9),
                                );
                            }
                            Invert => {}
                        }
                        if ui
                            .add_enabled(n > 0, Button::new("↑"))
                            .on_hover_text(t("Move up"))
                            .clicked()
                        {
                            change = Some((n, n - 1));
                        }
                        if ui
                            .add_enabled(n + 1 < length, Button::new("↓"))
                            .on_hover_text(t("Move down"))
                            .clicked()
                        {
                            change = Some((n, n + 1));
                        }
                        if ui.button("×").on_hover_text(t("Remove stage")).clicked() {
                            change = Some((n, n));
                        }
                    });
                });
            }
        });
        if let Some((a, b)) = change {
            if a == b {
                self.stages.remove(a);
            } else {
                self.stages.swap(a, b);
            }
        }
        if length < MAX_STAGES {
            ui.menu_button(t("Add stage"), |ui| {
                for effect in [
                    Loop { cycles: 2 },
                    Offset { amount: 0.1 },
                    Invert,
                    Strength { factor: 0.5 },
                    Smooth { amount: 0.5 },
                    QuantizeTime { beats: 0.25 },
                    QuantizeValue { step: 0.1 },
                ] {
                    if ui.button(t(label(effect))).clicked() {
                        let id = (1..)
                            .map(|n| format!("stage{n}"))
                            .find(|id| !self.stages.iter().any(|s| &s.id == id))
                            .unwrap();
                        self.stages.push(CurveStage {
                            id,
                            enabled: true,
                            effect,
                        });
                        ui.close();
                    }
                }
            });
        }
    }

    fn menu(
        &mut self,
        ui: &mut Ui,
        i: &CurveInstance,
        c: &Curves,
        revision: u64,
        zh: bool,
    ) -> Vec<CurveChange> {
        let t = |s: &str| tr(zh, s);
        let mut changes = Vec::new();
        let id = i.id.clone();
        ui.label(format!("{} · {}", t("Instance"), i.id));
        self.controls(ui, zh);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(self.stages != i.chain, Button::new(t("Apply chain")))
                .clicked()
            {
                changes.push(CurveChange::SetChain {
                    id: id.clone(),
                    chain: self.stages.clone(),
                });
            }
            if ui.button(t("Reset draft")).clicked() {
                self.stages = i.chain.clone();
            }
            if ui
                .add_enabled(
                    !self.stages.is_empty() || i.link.is_some(),
                    Button::new(t("Bake")),
                )
                .clicked()
            {
                changes.push(CurveChange::Bake {
                    id: id.clone(),
                    source: bind::unused(c, &format!("baked_{revision}_")),
                });
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.name)
                    .hint_text(t("Preset ID"))
                    .desired_width(110.),
            );
            if ui
                .add_enabled(
                    !self.stages.is_empty() && !self.name.is_empty(),
                    Button::new(t("Save preset")),
                )
                .clicked()
            {
                changes.push(CurveChange::SavePreset {
                    id: id.clone(),
                    preset: self.name.clone(),
                });
            }
        });
        if !c.presets.is_empty() {
            ui.menu_button(t("Presets"), |ui| {
                ScrollArea::vertical().max_height(220.).show(ui, |ui| {
                    for preset in &c.presets {
                        ui.horizontal(|ui| {
                            if ui.button(&preset.id).clicked() {
                                self.stages = preset.chain.clone();
                                ui.close();
                            }
                            if ui.button("×").on_hover_text(t("Delete preset")).clicked() {
                                changes.push(CurveChange::DeletePreset {
                                    preset: preset.id.clone(),
                                });
                            }
                        });
                    }
                });
            });
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(t("Start"));
            ui.add(
                DragValue::new(&mut self.start)
                    .speed(0.05)
                    .range(0.0..=131072.),
            );
            if ui.button(t("Linked copy")).clicked() {
                changes.push(CurveChange::LinkedCopy {
                    id: id.clone(),
                    instance: bind::unused(c, "lane"),
                    transform: bind::unused(c, "map"),
                    start: self.start,
                });
            }
        });
        if self.stages != i.chain
            && matches!(
                changes.first(),
                Some(
                    CurveChange::Bake { .. }
                        | CurveChange::SavePreset { .. }
                        | CurveChange::LinkedCopy { .. }
                )
            )
        {
            changes.insert(
                0,
                CurveChange::SetChain {
                    id,
                    chain: self.stages.clone(),
                },
            );
        }
        changes
    }
}

fn links(ui: &mut Ui, project: &Project, i: &CurveInstance, zh: bool) -> Option<CurveChange> {
    let t = |s: &str| tr(zh, s);
    let mut change = None;
    ui.horizontal(|ui| {
        ui.menu_button(t("Share axis"), |ui| {
            if let Some(link) = &i.link {
                ui.label(format!(
                    "{} · {}",
                    link.driver,
                    t(if link.axis == SharedAxis::Time {
                        "Time positions"
                    } else {
                        "Values"
                    })
                ));
                if ui.button(t("Unlink axis")).clicked() {
                    change = Some(CurveChange::SetLink {
                        id: i.id.clone(),
                        link: None,
                    });
                }
            }
            ui.label(t("Match knots in order"));
            let drivers: Vec<_> = project
                .curves
                .instances
                .iter()
                .filter(|d| d.id != i.id && d.link.is_none())
                .collect();
            let height = ui.spacing().interact_size.y;
            ScrollArea::vertical().max_height(240.).show_rows(
                ui,
                height,
                drivers.len(),
                |ui, rows| {
                    for row in rows {
                        let d = drivers[row];
                        ui.horizontal(|ui| {
                            ui.label(&d.id).on_hover_text(&d.target);
                            for (axis, name) in [
                                (SharedAxis::Time, "Time positions"),
                                (SharedAxis::Value, "Values"),
                            ] {
                                if ui.button(t(name)).clicked() {
                                    change = Some(CurveChange::SetLink {
                                        id: i.id.clone(),
                                        link: Some(AxisLink {
                                            driver: d.id.clone(),
                                            axis,
                                        }),
                                    });
                                }
                            }
                        });
                    }
                },
            );
        });
        if let Some(target) = Target::parse(&i.target)
            && !matches!(target, Target::Parameter { .. })
            && let Some(track) = project.tracks.iter().find(|t| t.id == target.track())
        {
            ui.menu_button(t("Follow note"), |ui| {
                if let Some(id) = &i.note_id {
                    ui.label(id);
                    if ui.button(t("Unbind note")).clicked() {
                        change = Some(CurveChange::BindNote {
                            id: i.id.clone(),
                            note_id: None,
                        });
                    }
                }
                let notes: Vec<_> = track
                    .clips
                    .iter()
                    .flat_map(|c| c.notes.iter().map(move |n| (c, n)))
                    .collect();
                if notes.is_empty() {
                    ui.label(t("No notes on this track."));
                }
                let height = ui.spacing().interact_size.y;
                ScrollArea::vertical().max_height(240.).show_rows(
                    ui,
                    height,
                    notes.len(),
                    |ui, rows| {
                        for row in rows {
                            let (clip, n) = notes[row];
                            if ui
                                .button(format!(
                                    "{} · {:.4} · MIDI {}",
                                    n.id,
                                    clip.start + n.start,
                                    n.midi
                                ))
                                .clicked()
                            {
                                change = Some(CurveChange::BindNote {
                                    id: i.id.clone(),
                                    note_id: Some(n.id.clone()),
                                });
                            }
                        }
                    },
                );
            });
        }
    });
    change
}

impl Editor {
    pub(super) fn chain_menu(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let c = &doc.project.as_ref()?.curves;
        let i = Lane::get(c, &self.focus)?.i;
        let mut cmd = None;
        MenuButton::new(tr(zh, "Chain"))
            .config(MenuConfig::default().close_behavior(PopupCloseBehavior::CloseOnClickOutside))
            .ui(ui, |ui| {
                let key = (doc.revision, i.id.clone());
                if self.chain.key.as_ref() != Some(&key) {
                    self.chain = Draft {
                        key: Some(key),
                        stages: i.chain.clone(),
                        start: i.start + i.length,
                        name: String::new(),
                    };
                }
                ui.set_min_width(245.);
                let mut changes = self.chain.menu(ui, i, c, doc.revision, zh);
                if let Some(change) = links(ui, doc.project.as_ref().unwrap(), i, zh) {
                    if self.chain.stages != i.chain {
                        changes.push(CurveChange::SetChain {
                            id: i.id.clone(),
                            chain: self.chain.stages.clone(),
                        });
                    }
                    changes.push(change);
                }
                if !changes.is_empty() {
                    let next = changes.iter().find_map(|change| match change {
                        CurveChange::LinkedCopy { instance, .. } => Some(instance.clone()),
                        _ => None,
                    });
                    cmd = self.request(doc, doc.revision, changes);
                    if cmd.is_some() {
                        if let Some(id) = next {
                            self.pending_lane = Some((doc.revision, id));
                        }
                        ui.close();
                    }
                }
            });
        cmd
    }
}

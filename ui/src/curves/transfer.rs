//! The engine parses all input. The view only draws the returned paths and submits
//! the exact proposed batch, including its original revision.
use super::*;
use std::time::Instant;
use velto_protocol::curve_io::{Blend, Fold, Format, ImportPreview, Options, Unit};

struct Draft {
    format: Format,
    file: bool,
    input: String,
    path: String,
    options: Options,
    targets: Vec<(usize, bind::Binding)>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            format: Format::Svg,
            file: false,
            input: String::new(),
            path: String::new(),
            options: Options::default(),
            targets: Vec::new(),
        }
    }
}

#[derive(Default)]
pub(super) struct Transfer {
    pub(super) open: bool,
    draft: Draft,
    preview: Option<ImportPreview>,
    export_format: Option<Format>,
    output_path: String,
    output: String,
    source: String,
    pending: Option<Instant>,
    queued: Option<Value>,
    note: String,
}

fn format_menu(ui: &mut Ui, format: &mut Format, zh: bool) {
    for (value, label) in [
        (Format::Svg, "SVG"),
        (Format::Csv, "CSV"),
        (Format::Json, "JSON"),
        (Format::Txt, "TXT"),
        (Format::Preset, "Brush preset"),
    ] {
        ui.selectable_value(format, value, tr(zh, label));
    }
}

fn number(ui: &mut Ui, label: &str, value: &mut Option<f64>, initial: f64, min: f64, max: f64) {
    let mut on = value.is_some();
    if ui.checkbox(&mut on, label).changed() {
        *value = on.then_some(initial);
    }
    if let Some(v) = value {
        ui.add(DragValue::new(v).speed(0.01).range(min..=max));
    }
}

impl Draft {
    fn request(&self) -> Value {
        let mut input = json!({"format":self.format});
        if self.file {
            input["path"] = json!(self.path);
        } else {
            input["text"] = json!(self.input);
        }
        let targets: Vec<_> = self
            .targets
            .iter()
            .map(|(i, form)| form.mapping(*i))
            .collect();
        json!({"op":"preview_curve_import","input":input,"options":self.options,"targets":targets})
    }

    fn placement(&mut self, ui: &mut Ui, doc: &Document, status: &Status, zh: bool) {
        let t = |s: &str| tr(zh, s);
        let p = doc.project.as_ref().unwrap();
        let o = &mut self.options;
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Start"));
            ui.add(
                DragValue::new(o.start.get_or_insert(0.))
                    .speed(0.05)
                    .range(0.0..=p.beats()),
            );
            number(
                ui,
                &t("Stretch to beats"),
                &mut o.length,
                4.,
                0.0001,
                p.beats(),
            );
            if let Some(clip) = p
                .tracks
                .iter()
                .find(|track| Some(&track.id) == status.track.as_ref())
                .and_then(|track| {
                    track
                        .clips
                        .iter()
                        .find(|clip| Some(&clip.id) == status.clip.as_ref())
                })
                && ui.button(t("Fit to clip")).clicked()
            {
                o.start = Some(clip.start);
                o.length = Some(clip.length);
            }
            ui.label(t("Repeat"));
            ui.add(DragValue::new(o.repeat.get_or_insert(1)).range(1..=128));
            ui.checkbox(&mut o.flip_x, t("Flip X"));
            ui.checkbox(&mut o.flip_y, t("Flip Y"));
        });
        ui.collapsing(t("Shape and quantization"), |ui| {
            ui.horizontal_wrapped(|ui| {
                number(ui, &t("Smooth"), &mut o.smooth, 0.2, 0., 1.);
                number(ui, &t("Simplify"), &mut o.simplify, 0.005, 0., 1.);
                let mut crop = o.crop.is_some();
                if ui.checkbox(&mut crop, t("Crop input")).changed() {
                    o.crop = crop.then_some([0., 1.]);
                }
                if let Some(range) = &mut o.crop {
                    for n in range {
                        ui.add(DragValue::new(n).speed(0.01));
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Output range"));
                for n in o.range.get_or_insert([0., 1.]) {
                    ui.add(DragValue::new(n).range(0.0..=1.).speed(0.01));
                }
                if !p.curves.sources.is_empty() {
                    ComboBox::from_id_salt("blend")
                        .selected_text(
                            o.blend
                                .as_ref()
                                .map_or_else(|| t("No blend"), |b| b.source.clone()),
                        )
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(o.blend.is_none(), t("No blend"))
                                .clicked()
                            {
                                o.blend = None;
                            }
                            for s in &p.curves.sources {
                                if ui
                                    .selectable_label(
                                        o.blend.as_ref().is_some_and(|b| b.source == s.id),
                                        &s.id,
                                    )
                                    .clicked()
                                {
                                    o.blend = Some(Blend {
                                        source: s.id.clone(),
                                        amount: 0.5,
                                    });
                                }
                            }
                        });
                    if let Some(b) = &mut o.blend {
                        ui.add(Slider::new(&mut b.amount, 0.0..=1.).text(t("Blend")));
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                let mut x = o.x.is_some();
                if ui.checkbox(&mut x, t("X step in beats")).changed() {
                    o.x = x.then_some(q::X {
                        grid: q::Grid::Regular {
                            interval: q::Interval::Beats { step: 0.25 },
                            feel: q::Feel::Swing { amount: 0. },
                        },
                        offset: 0.,
                        direction: q::Direction::Nearest,
                        threshold: None,
                        strength: 1.,
                        preserve_endpoints: true,
                    });
                }
                if let Some(q::X {
                    grid:
                        q::Grid::Regular {
                            interval: q::Interval::Beats { step },
                            ..
                        },
                    ..
                }) = o.x.as_mut()
                {
                    ui.add(DragValue::new(step).speed(0.01).range(0.0001..=p.beats()));
                }
                let mut y = o.y.is_some();
                if ui.checkbox(&mut y, t("Y step (0–1)")).changed() {
                    o.y = y.then_some(q::Y {
                        grid: q::ValueGrid::Step {
                            min: 0.,
                            max: 1.,
                            step: 0.1,
                        },
                        strength: 1.,
                    });
                }
                if let Some(q::Y {
                    grid: q::ValueGrid::Step { step, .. },
                    ..
                }) = o.y.as_mut()
                {
                    ui.add(DragValue::new(step).speed(0.01).range(0.0001..=1.));
                }
                for (v, label) in [
                    (q::Merge::Last, "Last"),
                    (q::Merge::Average, "Average"),
                    (q::Merge::Minimum, "Minimum"),
                    (q::Merge::Maximum, "Maximum"),
                ] {
                    if ui.selectable_label(o.merge == v, t(label)).clicked() {
                        o.merge = v;
                    }
                }
            });
        });
    }

    fn show(&mut self, ui: &mut Ui, doc: &Document, status: &Status, zh: bool) -> bool {
        let t = |s: &str| tr(zh, s);
        ui.horizontal_wrapped(|ui| {
            format_menu(ui, &mut self.format, zh);
            ui.separator();
            ui.selectable_value(&mut self.file, false, t("Paste text"));
            ui.selectable_value(&mut self.file, true, t("File path"));
        });
        if self.file {
            ui.add(
                TextEdit::singleline(&mut self.path)
                    .desired_width(f32::INFINITY)
                    .hint_text(t("File path")),
            );
        } else {
            ScrollArea::vertical()
                .id_salt("input")
                .max_height(92.)
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(&mut self.input)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .code_editor(),
                    );
                });
        }
        ui.horizontal_wrapped(|ui| match self.format {
            Format::Svg => {
                ui.label(t("Overlapping paths"));
                for (v, label) in [
                    (Fold::Split, "Split"),
                    (Fold::Upper, "Upper"),
                    (Fold::Lower, "Lower"),
                    (Fold::Progress, "Path progress"),
                ] {
                    if ui
                        .selectable_label(self.options.fold == v, t(label))
                        .clicked()
                    {
                        self.options.fold = v;
                    }
                }
            }
            Format::Preset => {}
            _ => {
                for (u, label) in [
                    (Unit::Beats, "Beats"),
                    (Unit::Seconds, "Seconds"),
                    (Unit::Milliseconds, "Milliseconds"),
                ] {
                    ui.selectable_value(&mut self.options.unit, u, t(label));
                }
                number(
                    ui,
                    &t("Sample step"),
                    &mut self.options.sample_step,
                    1.,
                    0.000001,
                    1e8,
                );
            }
        });
        self.placement(ui, doc, status, zh);
        ui.separator();
        let mut remove = None;
        let mut valid = true;
        for (i, (path, binding)) in self.targets.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    ui.label(t("Path index"));
                    ui.add(DragValue::new(path).range(0..=127));
                    if ui.button(t("Remove")).clicked() {
                        remove = Some(i);
                    }
                });
                valid &= binding.target_form(ui, doc.project.as_ref().unwrap(), zh);
            });
        }
        if let Some(i) = remove {
            self.targets.remove(i);
        }
        let mut submit = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Add target")).clicked() {
                let mut binding = bind::Binding::default();
                binding.load(doc, status, None);
                self.targets.push((0, binding));
                valid = false;
            }
            if self.targets.is_empty() {
                ui.weak(t("Source only. Add a target for a lane."));
            }
            submit = ui
                .add_enabled(
                    valid
                        && !(if self.file { &self.path } else { &self.input })
                            .trim()
                            .is_empty(),
                    Button::new(t("Preview import")),
                )
                .clicked();
        });
        submit
    }
}

impl Transfer {
    #[cfg(test)]
    pub(super) fn paste_svg(&mut self, text: &str) {
        self.draft.input = text.to_string();
    }

    fn export(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let mut request = None;
        let project = doc.project.as_ref()?;
        ui.collapsing(t("Export curve"), |ui| {
            let selected = if let Some(preview) = &self.preview {
                preview.paths.iter().map(|p| &p.source).collect::<Vec<_>>()
            } else {
                project.curves.sources.iter().collect()
            };
            if selected.is_empty() {
                ui.weak(t("No curve sources"));
                return;
            }
            if !selected.iter().any(|s| s.id == self.source) {
                self.source = selected[0].id.clone();
            }
            ui.horizontal_wrapped(|ui| {
                ComboBox::from_id_salt("export-source")
                    .selected_text(&self.source)
                    .show_ui(ui, |ui| {
                        for s in &selected {
                            ui.selectable_value(&mut self.source, s.id.clone(), &s.id);
                        }
                    });
                format_menu(ui, self.export_format.get_or_insert(Format::Preset), zh);
            });
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.output_path)
                        .desired_width(240.)
                        .hint_text(t("New file path")),
                );
                let file = ui
                    .add_enabled(
                        !self.output_path.trim().is_empty(),
                        Button::new(t("Write new file")),
                    )
                    .clicked();
                if file || ui.button(t("Export text")).clicked() {
                    // Export exactly what is visible, even during a concurrent edit.
                    let source = selected.iter().find(|s| s.id == self.source).unwrap();
                    let mut cmd =
                        json!({"op":"export_curve","source":source,"format":self.export_format});
                    if file {
                        cmd["path"] = json!(self.output_path);
                    }
                    self.output.clear();
                    request = Some(cmd);
                }
                if !self.output.is_empty() && ui.button(t("Copy result")).clicked() {
                    ui.ctx().copy_text(self.output.clone());
                }
            });
        });
        request
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        hints: &Hints,
        zh: bool,
    ) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let mut apply = false;
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            if toolbar::action_button(ui, Action::CurveCancel, "Cancel", hints, zh) {
                self.close();
            }
            if self.pending.is_some() {
                ui.spinner();
            } else if let Some(preview) = &self.preview {
                let valid = doc.revision == preview.revision && doc.error.is_none();
                ui.add_enabled_ui(valid, |ui| {
                    apply = toolbar::action_button(ui, Action::CurveApply, "Apply", hints, zh);
                });
                if ui.button(t("Edit input")).clicked() {
                    self.preview = None;
                    self.output.clear();
                }
                if !valid {
                    ui.label(t("Project changed. Reopen the preview."));
                }
            }
            if !self.note.is_empty() {
                ui.label(t(&self.note));
            }
        });
        if !self.open || self.queued.is_some() || self.pending.is_some() {
            return None;
        }
        if apply {
            return self.apply(doc);
        }
        ScrollArea::vertical()
            .id_salt("curve-transfer")
            .show(ui, |ui| {
                if let Some(preview) = &self.preview {
                    for path in &preview.paths {
                        let source = &path.source;
                        let end = path.start + source.length;
                        ui.label(format!(
                            "#{} · {} · {:.3}–{:.3} {} · {} → {} {} · {} {} · Δx {:.4} · Δy {:.4}",
                            path.index,
                            source.id,
                            path.start,
                            end,
                            t("Beats"),
                            path.input_count,
                            source.points.len(),
                            t("points"),
                            path.conflicts.len(),
                            t("conflicts"),
                            path.max_shift,
                            path.max_error
                        ));
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 84.), Sense::hover());
                        if ui.is_rect_visible(rect) {
                            ui.painter()
                                .rect_filled(rect, 2., ui.visuals().extreme_bg_color);
                            paint_path(
                                ui.painter(),
                                rect.shrink(4.),
                                BeatRange {
                                    start: path.start,
                                    end,
                                },
                                path.start,
                                source.length,
                                source,
                                false,
                                Stroke::new(1.5, ui.visuals().strong_text_color()),
                            );
                        }
                    }
                    for change in &preview.changes {
                        if let CurveChange::AddInstance { instance } = change {
                            ui.label(format!(
                                "{} → {} · {} → {}",
                                instance.source,
                                instance.target,
                                instance.transform.from,
                                instance.transform.to
                            ));
                        }
                    }
                } else if self.draft.show(ui, doc, status, zh) {
                    request = Some(self.draft.request());
                    self.output.clear();
                }
                ui.separator();
                if let Some(export) = self.export(ui, doc, zh) {
                    request = Some(export);
                }
            });
        if request.is_some() {
            self.queued = request;
        }
        None
    }

    pub(super) fn close(&mut self) {
        self.open = false;
        self.preview = None;
        self.pending = None;
        self.queued = None;
        self.draft.targets.clear();
        self.note.clear();
        self.output.clear();
    }

    pub(super) fn apply(&mut self, doc: &Document) -> Option<Value> {
        if self.pending.is_some() {
            return None;
        }
        let batch = self.preview.as_ref()?;
        match edit_request(doc, batch.revision, batch.changes.clone()) {
            Ok(request) => {
                self.close();
                Some(request)
            }
            Err(e) => {
                self.note = e;
                None
            }
        }
    }
}

impl Editor {
    pub(crate) fn abort_transfer(&mut self) {
        self.transfer.close();
    }

    pub(crate) fn take_transfer_request(&mut self) -> Option<(Instant, Value)> {
        let cmd = self.transfer.queued.take()?;
        let ticket = Instant::now();
        self.transfer.pending = Some(ticket);
        self.transfer.note.clear();
        Some((ticket, cmd))
    }

    pub(crate) fn transfer_response(&mut self, ticket: Instant, mut reply: Value) {
        let transfer = &mut self.transfer;
        if transfer.pending != Some(ticket) {
            return;
        }
        transfer.pending = None;
        if reply["ok"] != true {
            transfer.note = reply["error"]
                .as_str()
                .unwrap_or("Operation failed")
                .to_string();
        } else if let Some(text) = reply["result"]["text"].as_str() {
            transfer.output = text.to_string();
            transfer.note = "Text ready to copy".into();
        } else if let Some(path) = reply["result"]["path"].as_str() {
            transfer.note = path.to_string();
        } else {
            match serde_json::from_value(reply["result"].take()) {
                Ok(preview) => transfer.preview = Some(preview),
                Err(err) => transfer.note = err.to_string(),
            }
        }
    }
}

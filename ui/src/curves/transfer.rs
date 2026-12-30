//! The engine parses all input. The view only draws the returned paths and submits
//! the exact proposed batch, including its original revision.
use super::*;
use crate::preview::{self, Until};
use std::{sync::Arc, time::Instant};
use velto_protocol::curve_io::{
    Blend, FileFormat, Fold, Format, ImportPreview, Options, PngMask, Unit,
};

struct Draft {
    format: FileFormat,
    mask: PngMask,
    file: bool,
    input: String,
    path: String,
    options: Options,
    targets: Vec<(usize, bind::Binding)>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            format: FileFormat::Text(Format::Svg),
            mask: PngMask::default(),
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
    submitted: Option<Id>,
    export_format: Option<Format>,
    output_path: String,
    output: String,
    source: String,
    pending: Option<Instant>,
    queued: Option<Value>,
    note: String,
}

const TEXT_FORMATS: [(Format, &str); 5] = [
    (Format::Svg, "SVG"),
    (Format::Csv, "CSV"),
    (Format::Json, "JSON"),
    (Format::Txt, "TXT"),
    (Format::Preset, "Brush preset"),
];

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
    fn use_path(&self) -> bool {
        self.file || self.format == FileFormat::Png
    }

    fn request(&self) -> Value {
        let mut input = json!({"format":self.format});
        if self.use_path() {
            input["path"] = json!(self.path);
        } else {
            input["text"] = json!(self.input);
        }
        let targets: Vec<_> = self
            .targets
            .iter()
            .map(|(i, form)| form.mapping(*i))
            .collect();
        let mut options = self.options.clone();
        if self.format == FileFormat::Png {
            options.png = Some(self.mask);
        }
        if matches!(
            self.format,
            FileFormat::Png | FileFormat::Text(Format::Svg | Format::Preset)
        ) {
            options.unit = Unit::Beats;
            options.sample_step = None;
        }
        json!({"op":"preview_curve_import","input":input,"options":options,"targets":targets})
    }

    fn png_options(&mut self, ui: &mut Ui, zh: bool) {
        let t = |s: &str| tr(zh, s);
        let mask = &mut self.mask;
        ui.horizontal_wrapped(|ui| {
            ui.add(Slider::new(&mut mask.min_alpha, 1..=255).text(t("Minimum alpha")));
            let mut by_color = mask.color.is_some();
            if ui.checkbox(&mut by_color, t("Match color")).changed() {
                mask.color = by_color.then_some([0; 3]);
            }
            if let Some(rgb) = &mut mask.color {
                ui.color_edit_button_srgb(rgb);
                ui.add(Slider::new(&mut mask.tolerance, 0..=255).text(t("Color tolerance")));
            } else {
                ui.weak(t(
                    "Match a color to separate a line from an opaque background.",
                ));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut mask.largest_only, false, t("All contours"));
            ui.selectable_value(&mut mask.largest_only, true, t("Largest contour"));
        });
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
            for (value, label) in TEXT_FORMATS {
                ui.selectable_value(&mut self.format, FileFormat::Text(value), t(label));
            }
            ui.selectable_value(&mut self.format, FileFormat::Png, "PNG");
            if self.format != FileFormat::Png {
                ui.separator();
                ui.selectable_value(&mut self.file, false, t("Paste text"));
                ui.selectable_value(&mut self.file, true, t("File path"));
            }
        });
        if self.use_path() {
            crate::widgets::path_field(ui, &mut self.path, t("File path"), f32::INFINITY);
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
        if self.format == FileFormat::Png {
            self.png_options(ui, zh);
        }
        ui.horizontal_wrapped(|ui| match self.format {
            FileFormat::Png | FileFormat::Text(Format::Svg) => {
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
            FileFormat::Text(Format::Preset) => {}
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
                    ui.add(DragValue::new(path).range(0..=63));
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
                        && !(if self.use_path() {
                            &self.path
                        } else {
                            &self.input
                        })
                        .trim()
                        .is_empty(),
                    Button::new(t("Preview import")),
                )
                .clicked();
        });
        submit
    }
}

// Imported instances are new, with no links or transformation stages. Sample
// their shared source in native units, including stepped and descending ranges.
fn target_preview(ui: &mut Ui, instance: &CurveInstance, source: &CurveSource) {
    let Some(target) = Target::parse(&instance.target) else {
        return;
    };
    let domain = target.domain();
    ui.label(format!(
        "{} → {} · {} → {} {}",
        instance.source,
        instance.target,
        instance.transform.from,
        instance.transform.to,
        domain.unit
    ));
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 64.), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.painter()
        .rect_filled(rect, 2., ui.visuals().extreme_bg_color);
    let plot = rect.shrink(4.);
    if !plot.is_positive() {
        return;
    }
    let sample = |t: f32| {
        let beat = instance.start + instance.length * f64::from(t);
        instance
            .at_effective(source, beat)
            .map(|value| (beat, value))
    };
    let steps = plot.width().ceil().clamp(1., 1024.) as usize;
    let points = (0..=steps)
        .filter_map(|i| {
            let t = i as f32 / steps as f32;
            let (_, value) = sample(t)?;
            let y = (value - domain.min) / (domain.max - domain.min);
            Some(plot.lerp_inside(vec2(t, 1. - y as f32)))
        })
        .collect();
    ui.painter().add(Shape::line(
        points,
        Stroke::new(1.5, ui.visuals().hyperlink_color),
    ));
    if let Some(pos) = response.hover_pos()
        && let Some((beat, value)) = sample(((pos.x - plot.left()) / plot.width()).clamp(0., 1.))
    {
        response.on_hover_text(format!("{beat:.4} · {value:.4} {}", domain.unit));
    }
}

impl Transfer {
    #[cfg(test)]
    pub(super) fn paste_svg(&mut self, text: &str) {
        self.draft.input = text.to_string();
    }

    #[cfg(test)]
    pub(super) fn set_path(&mut self, path: &str) {
        self.draft.path = path.to_string();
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
                let format = self.export_format.get_or_insert(Format::Preset);
                for (value, label) in TEXT_FORMATS {
                    ui.selectable_value(format, value, t(label));
                }
            });
            ui.horizontal_wrapped(|ui| {
                crate::widgets::path_field(ui, &mut self.output_path, t("New file path"), 240.);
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

    pub(super) fn showing(&mut self, ctx: &Context, doc: &Document) -> bool {
        if let Some(key) = self.submitted
            && !preview::get::<Arc<ImportPreview>>(ctx, key).is_some_and(|batch| {
                doc.error.is_none()
                    && doc.revision == batch.revision
                    && key == import_key(doc, &batch)
                    && doc.project.as_ref().is_some_and(|project| {
                        batch
                            .paths
                            .iter()
                            .all(|path| project.curves.source(&path.source.id).is_none())
                    })
            })
        {
            preview::clear(ctx, key);
            self.close();
        }
        self.open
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
        let submitted = self
            .submitted
            .and_then(|key| preview::get::<Arc<ImportPreview>>(ui.ctx(), key));
        ui.horizontal_wrapped(|ui| {
            if submitted.is_some() {
                ui.spinner();
                return;
            }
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
        ScrollArea::vertical()
            .id_salt("curve-transfer")
            .show(ui, |ui| {
                if let Some(preview) = submitted.as_deref().or(self.preview.as_ref()) {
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
                            canvas::paint_path(
                                ui.painter(),
                                Plot {
                                    rect: rect.shrink(4.),
                                    visible: BeatRange {
                                        start: path.start,
                                        end,
                                    },
                                    low: 0.,
                                    high: 1.,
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
                        if let CurveChange::AddInstance { instance } = change
                            && let Some(path) = preview
                                .paths
                                .iter()
                                .find(|p| p.source.id == instance.source)
                        {
                            target_preview(ui, instance, &path.source);
                        }
                    }
                } else if self.draft.show(ui, doc, status, zh) {
                    request = Some(self.draft.request());
                    self.output.clear();
                }
                if apply || submitted.is_some() {
                    return;
                }
                ui.separator();
                if let Some(export) = self.export(ui, doc, zh) {
                    request = Some(export);
                }
            });
        if apply {
            return self.apply(ui.ctx(), doc);
        }
        if request.is_some() {
            self.queued = request;
        }
        None
    }

    pub(super) fn close(&mut self) {
        self.open = false;
        self.preview = None;
        self.submitted = None;
        self.pending = None;
        self.queued = None;
        self.draft.targets.clear();
        self.note.clear();
        self.output.clear();
    }

    pub(super) fn apply(&mut self, ctx: &Context, doc: &Document) -> Option<Value> {
        if self.pending.is_some() {
            return None;
        }
        let batch = self.preview.as_ref()?;
        match edit_request(doc, batch.revision, batch.changes.clone()) {
            Ok(request) => {
                // Keep only the graphs. A confirmed import must not be applied twice.
                let key = import_key(doc, batch);
                let batch = Arc::new(self.preview.take()?);
                preview::stage(ctx, key, &request, Until::Document(doc.revision), batch);
                self.submitted = Some(key);
                self.draft.targets.clear();
                self.output.clear();
                self.note.clear();
                Some(request)
            }
            Err(e) => {
                self.note = e;
                None
            }
        }
    }
}

fn import_key(doc: &Document, batch: &ImportPreview) -> Id {
    batch
        .paths
        .iter()
        .fold(handoff::project_key(doc).with("import"), |key, path| {
            key.with(&path.source.id)
        })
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
            transfer.note = crate::widgets::display_path(path).into_owned();
        } else {
            match serde_json::from_value(reply["result"].take()) {
                Ok(preview) => transfer.preview = Some(preview),
                Err(err) => transfer.note = err.to_string(),
            }
        }
    }
}

#[cfg(test)]
#[test]
fn ui_path_curve_transfer_keeps_requests_and_exported_text_exact() {
    let raw = r"\\?\C:\Brushes\stroke.svg";
    let mut editor = Editor::default();
    editor.transfer.draft.file = true;
    editor.transfer.draft.path = raw.into();
    assert_eq!(editor.transfer.draft.request()["input"]["path"], raw);
    let ticket = Instant::now();
    editor.transfer.pending = Some(ticket);
    editor.transfer_response(ticket, json!({"ok": true, "result": {"path": raw}}));
    let expected = if cfg!(windows) {
        r"C:\Brushes\stroke.svg"
    } else {
        raw
    };
    assert_eq!(editor.transfer.note, expected);
    editor.transfer.pending = Some(ticket);
    editor.transfer_response(ticket, json!({"ok": true, "result": {"text": raw}}));
    assert_eq!(editor.transfer.output, raw);
    assert_eq!(editor.transfer.draft.path, raw);
}

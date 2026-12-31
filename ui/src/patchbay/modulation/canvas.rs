use super::*;
use egui::emath::TSTransform;
use std::collections::HashMap;

type Rects = HashMap<String, Rect>;

struct CableDrag {
    owner: Id,
    source: String,
    outlet: Id,
}

fn inputs(rects: &Rects, p: &Project) -> HashMap<String, Pos2> {
    let mut pins = HashMap::new();
    for track in &p.tracks {
        let r = rects[&track.id];
        for (param, y) in [(Parameter::Gain, 44.), (Parameter::Pan, 68.)] {
            pins.insert(param.address(&track.id), r.left_top() + vec2(0., y));
        }
    }
    for node in &p.modulation.nodes {
        let r = rects[&format!("modulator:{}", node.id)];
        for (i, &input) in node.source.inputs().iter().enumerate() {
            pins.insert(
                input.address(&node.id),
                r.left_top() + vec2(0., 46. + i as f32 * 24.),
            );
        }
    }
    pins
}

fn outlet(rects: &Rects, source: &str) -> Pos2 {
    rects[&format!("modulator:{source}")].right_center()
}

fn pairs(rects: &Rects, p: &Project, pins: &HashMap<String, Pos2>) -> Vec<(Pos2, Pos2)> {
    p.modulation
        .connections
        .iter()
        .map(|link| (outlet(rects, &link.source), pins[&link.target]))
        .collect()
}

fn input_label(
    ui: &Ui,
    r: Rect,
    at: Pos2,
    scale: f32,
    label: String,
    base: f32,
    value: Option<f32>,
) {
    let color = ui.visuals().hyperlink_color;
    let painter = ui.painter();
    painter.circle(
        at,
        5. * scale,
        ui.visuals().extreme_bg_color,
        Stroke::new(1.8 * scale, color),
    );
    if scale < 0.5 {
        return;
    }
    let text = if let Some(v) = value {
        format!("{label}  {base:.2} → {v:.2}")
    } else {
        format!("{label}  {base:.2}")
    };
    painter.with_clip_rect(r.intersect(ui.clip_rect())).text(
        at + vec2(11. * scale, 0.),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(12. * scale),
        if value.is_some() {
            color
        } else {
            ui.visuals().text_color()
        },
    );
}

pub(crate) fn track_inputs(
    ui: &Ui,
    p: &Project,
    status: &Status,
    t: &Track,
    rect: Rect,
    scale: f32,
    zh: bool,
) {
    for (param, label, base, y) in [
        (Parameter::Gain, "Gain", t.gain_db, 44.),
        (Parameter::Pan, "Pan", t.pan, 68.),
    ] {
        let address = param.address(&t.id);
        let effective = reading(p, status, &address).or_else(|| {
            param
                .at_project(p, t, status.beat)
                .as_f64()
                .map(|v| v as f32)
                .filter(|v| *v != base)
        });
        input_label(
            ui,
            rect,
            rect.left_top() + vec2(0., y * scale),
            scale,
            tr(zh, label),
            base,
            effective,
        );
    }
}

impl Editor {
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
        rects: &Rects,
        shown: &Rects,
        transform: TSTransform,
        mut title: impl FnMut(&Ui, &Response, &str) -> bool,
    ) -> Option<Value> {
        let p = doc.project.as_ref()?;
        let patch = &p.modulation;
        let owner = ui.id().with((
            "modulation",
            ui.ctx().viewport_id(),
            &doc.file,
            &p.id,
            doc.revision,
        ));
        let enabled = ui.is_enabled()
            && doc.error.is_none()
            && ui.ctx().memory(|m| m.top_modal_layer().is_none())
            && !ui.input(widgets::pointer_cancelled);
        let scale = transform.scaling;
        let pointer = ui
            .input(|i| i.pointer.interact_pos())
            .filter(|_| ui.rect_contains_pointer(ui.clip_rect()));
        let pins = inputs(rects, p);
        let hovered = pointer.and_then(|at| {
            pins.iter()
                .filter_map(|(address, &pin)| {
                    let d = at.distance_sq(transform * pin);
                    (d < (12. * scale).max(7.).powi(2)).then_some((address, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(address, _)| address)
        });
        if !enabled || self.armed.as_ref().is_some_and(|(key, _)| *key != owner) {
            self.armed = None;
        }
        let mut clicked = None;
        for (address, &at) in &pins {
            let hit = Rect::from_center_size(transform * at, Vec2::splat((20. * scale).max(12.)));
            if !ui.is_rect_visible(hit) {
                continue;
            }
            let response = ui
                .interact(hit, owner.with(("in", address)), Sense::click())
                .on_hover_text(format!("{address}\n{}", tr(zh, "Base → effective")));
            if enabled && response.clicked() {
                clicked = Some(address);
            }
        }
        let moving = (!std::ptr::eq(rects, shown)).then(|| pairs(shown, p, &inputs(shown, p)));
        let routes = super::super::nodes::modulation_paths(
            ui,
            owner,
            rects,
            &pairs(rects, p, &pins),
            moving.as_deref(),
            pointer.map(|pt| transform.inverse() * pt),
        );
        let nearest = routes
            .iter()
            .enumerate()
            .filter(|(_, (_, d))| hovered.is_none() && *d * scale * scale < 36.)
            .min_by(|a, b| a.1.1.total_cmp(&b.1.1))
            .map(|(i, _)| i);
        let focus = ui.visuals().text_cursor.stroke.color;
        let ink = ui.visuals().hyperlink_color;
        for (index, ((points, _), link)) in routes.into_iter().zip(&patch.connections).enumerate() {
            let hot = nearest == Some(index);
            let selection = Selection::Cable(link.id.clone());
            if hot && let Some(at) = pointer {
                let response = ui
                    .interact(
                        Rect::from_center_size(at, Vec2::splat(14.)),
                        owner.with(("cable", &link.id)),
                        Sense::click(),
                    )
                    .on_hover_text(format!(
                        "{} → {}  {:+.2} {}",
                        link.source,
                        link.target,
                        link.amount(),
                        link.unit()
                    ));
                if response.clicked() && enabled {
                    self.selected = Some(selection.clone());
                    self.error = None;
                }
            }
            let selected = self.selected.as_ref() == Some(&selection);
            let stroke = if hot || selected {
                Stroke::new(3., focus)
            } else {
                Stroke::new(1.8, ink)
            };
            let points: Vec<_> = points.into_iter().map(|pt| transform * pt).collect();
            if link.bypass {
                ui.painter()
                    .extend(Shape::dashed_line(&points, stroke, 5., 4.));
            } else {
                ui.painter().add(Shape::line(points, stroke));
            }
        }

        for (index, node) in patch.nodes.iter().enumerate() {
            let key = format!("modulator:{}", node.id);
            let r = transform * rects[&key];
            let visual = transform * shown[&key];
            let body = ui
                .interact(
                    r.shrink2(vec2(11. * scale, 0.)),
                    owner.with(("node", &node.id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Grab)
                .on_hover_text(&node.id);
            if title(ui, &body, &key) && enabled {
                self.selected = Some(Selection::Node(node.id.clone()));
                self.error = None;
            }
            let port = ui
                .interact(
                    Rect::from_center_size(r.right_center(), Vec2::splat((20. * scale).max(12.))),
                    owner.with(("out", &node.id)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(CursorIcon::Crosshair)
                .on_hover_text(tr(zh, "Drag to an input"));
            if enabled
                && port.drag_started_by(PointerButton::Primary)
                && !DragAndDrop::has_any_payload(ui.ctx())
            {
                self.armed = None;
                DragAndDrop::set_payload(
                    ui.ctx(),
                    CableDrag {
                        owner,
                        source: node.id.clone(),
                        outlet: port.id,
                    },
                );
            }
            if enabled && port.clicked() {
                self.armed = if self.armed.as_ref().is_some_and(|(_, id)| id == &node.id) {
                    None
                } else {
                    Some((owner, node.id.clone()))
                };
            }
            let selected = self.selected.as_ref() == Some(&Selection::Node(node.id.clone()));
            let painter = ui.painter();
            let visuals = ui.visuals();
            painter.rect(
                visual,
                visuals.window_corner_radius,
                visuals.window_fill,
                if selected {
                    Stroke::new(1.8, focus)
                } else {
                    visuals.window_stroke
                },
                StrokeKind::Inside,
            );
            let label = match &node.source {
                Source::Lfo { .. } => tr(zh, "LFO"),
                Source::Envelope { track, tap, .. } => format!(
                    "{} · {} · {}",
                    tr(zh, "Envelope"),
                    track,
                    tr(
                        zh,
                        if *tap == Tap::Pre {
                            "Pre-fader"
                        } else {
                            "Post-fader"
                        }
                    )
                ),
            };
            let clipped = painter.with_clip_rect(visual.intersect(ui.clip_rect()));
            clipped.text(
                visual.left_top() + vec2(9., 15.) * scale,
                Align2::LEFT_CENTER,
                format!("{} · {label}", node.id),
                FontId::proportional(12. * scale),
                visuals.text_color(),
            );
            for (i, &input) in node.source.inputs().iter().enumerate() {
                let name = match input {
                    Input::Amplitude => "Amplitude",
                    Input::Rate => "Rate",
                    Input::Sensitivity => "Sensitivity",
                };
                input_label(
                    ui,
                    visual,
                    visual.left_top() + vec2(0., 46. + i as f32 * 24.) * scale,
                    scale,
                    tr(zh, name),
                    input.base(&node.source).unwrap(),
                    reading(p, status, &input.address(&node.id)),
                );
            }
            if let Some(value) = status.modulation.get(index) {
                clipped.text(
                    visual.left_bottom() + vec2(10., -15.) * scale,
                    Align2::LEFT_CENTER,
                    format!("{}  {value:+.2}", tr(zh, "Modulator output")),
                    FontId::monospace(12. * scale),
                    ink,
                );
            }
            painter.circle_filled(visual.right_center(), 6. * scale, ink);
        }
        let released = ui.input(|i| i.pointer.primary_released());
        let captured = if released {
            ui.ctx().drag_stopped_id()
        } else {
            ui.ctx().dragged_id()
        };
        let drag = DragAndDrop::payload::<CableDrag>(ui.ctx()).filter(|drag| drag.owner == owner);
        let source = if let Some(drag) = &drag {
            let valid = enabled && captured == Some(drag.outlet);
            if !valid || released {
                DragAndDrop::clear_payload(ui.ctx());
            }
            valid.then(|| drag.source.clone())
        } else {
            self.armed.as_ref().map(|(_, id)| id.clone())
        };
        if let Some(source) = source {
            if let Some(address) = if released && drag.is_some() {
                hovered
            } else {
                clicked
            } {
                ui.ctx().request_repaint();
                return self.connect(doc, &source, address);
            }
            if let Some(at) = pointer {
                let start = transform * outlet(shown, &source);
                let end = hovered.map_or(at, |address| transform * pins[address]);
                ui.painter()
                    .line_segment([start, end], Stroke::new(2., focus));
                ui.painter().circle_stroke(end, 7., Stroke::new(2., focus));
            }
        }
        None
    }
}

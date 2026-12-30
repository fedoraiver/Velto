use super::*;

fn wire(painter: &Painter, surface: Surface, mode: Mode, from: Pos2, to: Pos2, color: Color32) {
    let [a, b] = match surface {
        Surface::Arrangement => {
            let mid = (from.x + to.x) * 0.5;
            [pos2(mid, from.y), pos2(mid, to.y)]
        }
        Surface::Mixer => {
            let lift = ((to.x - from.x).abs() * 0.12 + 9.)
                .min(22.)
                .min(painter.clip_rect().height() * 0.55);
            [from - vec2(0., lift), to - vec2(0., lift)]
        }
    };
    let curve = epaint::CubicBezierShape::from_points_stroke(
        [from, a, b, to],
        false,
        Color32::TRANSPARENT,
        Stroke::new(2., color),
    );
    match mode {
        Mode::Output => {
            painter.add(curve);
        }
        Mode::Send => painter.extend(Shape::dashed_line(
            &curve.flatten(Some(0.5)),
            (2., color),
            6.,
            4.,
        )),
        Mode::Sidechain => painter.extend(Shape::dotted_line(
            &curve.flatten(Some(0.5)),
            color,
            5.,
            1.5,
        )),
    }
}

fn socket(p: &Painter, mode: Mode, at: Pos2, radius: f32, fill: Color32, stroke: Stroke) {
    match mode {
        Mode::Output => {
            p.circle(at, radius, fill, stroke);
        }
        Mode::Send => {
            let rect = Rect::from_center_size(at, Vec2::splat(radius * 2.));
            p.rect(rect, 1., fill, stroke, StrokeKind::Middle);
        }
        Mode::Sidechain => {
            let x = vec2(radius + 1., 0.);
            let y = vec2(0., radius + 1.);
            p.add(Shape::convex_polygon(
                vec![at - y, at + x, at + y, at - x],
                fill,
                stroke,
            ));
        }
    }
}

impl View<'_> {
    fn color(&self, id: &str, accent: Color32) -> Color32 {
        self.tracks.get(id).map_or(accent, |track| {
            let [r, g, b] = track.color;
            Color32::from_rgb(r, g, b)
        })
    }

    fn connections(&self, ctx: &Context, mode: Mode, mut draw: impl FnMut(&str, &Ports, &Ports)) {
        let Some(selected) = self.status.track.as_deref() else {
            return;
        };
        let Some(project) = self.doc.project.as_ref() else {
            return;
        };
        for track in &project.tracks {
            let Some(from) = self.ports.get(track.id.as_str()) else {
                continue;
            };
            let mut connect = |id: &str| {
                if (track.id == selected || id == selected)
                    && let Some(to) = self.ports.get(id)
                {
                    draw(&track.id, from, to);
                }
            };
            if let Some(id) = self.pending_target(ctx, track, mode) {
                connect(id);
                // Main output replaces the old connection. A send is an
                // additional path, with its permanent ID assigned by the engine.
                if mode == Mode::Output {
                    continue;
                }
            }
            mode.each_target(track, connect);
        }
    }

    pub(super) fn paint(&self, ui: &Ui, mode: Mode, drag: Option<&Drag>, target: Option<&str>) {
        let accent = ui.visuals().selection.stroke.color;
        let weak = ui.visuals().weak_text_color();
        let background = ui.visuals().extreme_bg_color;
        self.connections(ui.ctx(), mode, |id, from, to| {
            if let Some(at) = from.output {
                let p = ui.painter_at(from.clip.union(to.clip));
                wire(&p, self.surface, mode, at, to.input, self.color(id, accent));
            }
        });
        if let Some(d) = drag
            && let Some(from) = self.ports.get(d.source.as_str()).and_then(|p| p.output)
            && let Some(pointer) = ui.input(|i| i.pointer.interact_pos())
        {
            let to = target.map_or(pointer, |id| self.ports[id].input);
            wire(ui.painter(), self.surface, mode, from, to, accent);
            if ui.input(|i| i.pointer.primary_down()) {
                use crate::cursor::Kind;
                let kind = if target.is_some() {
                    Kind::Copy
                } else if self.ports.values().any(|p| p.over) {
                    Kind::Forbidden
                } else {
                    Kind::Move
                };
                crate::cursor::control(ui, kind);
            }
        }
        for (&id, port) in &self.ports {
            let p = ui.painter_at(port.clip);
            let legal = port.enabled && drag.is_some_and(|d| d.choices.contains(id));
            let ink = if legal { accent } else { weak };
            let hot = target == Some(id);
            if legal {
                p.circle_stroke(port.input, 8., (if hot { 2.5 } else { 1. }, accent));
            }
            if mode != Mode::Sidechain || !self.inputs.on(id).is_empty() {
                socket(
                    &p,
                    mode,
                    port.input,
                    5.,
                    if hot { ink } else { background },
                    Stroke::new(1.8, ink),
                );
            } else {
                p.line_segment(
                    [port.input - vec2(4., 0.), port.input + vec2(4., 0.)],
                    (1., weak),
                );
            }
            if let Some(at) = port.output {
                let color = if port.enabled {
                    self.color(id, accent)
                } else {
                    weak
                };
                socket(&p, mode, at, 6., background, Stroke::new(1.5, color));
                p.add(Shape::convex_polygon(
                    vec![
                        at + vec2(-2., -3.5),
                        at + vec2(3.5, 0.),
                        at + vec2(-2., 3.5),
                    ],
                    color,
                    Stroke::NONE,
                ));
            }
        }
    }
}

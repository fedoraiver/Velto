use super::{Controls, Knob, Reading, Scale, ShapeKind};
use crate::theme::{Component, State, pointer_state};
use egui::*;
use std::f32::consts::PI;

impl Reading<'_> {
    fn position(&self, n: f64, kind: ShapeKind) -> f32 {
        let fraction = remap_clamp(n, self.range.clone(), 0.0..=1.0) as f32;
        if matches!(kind, ShapeKind::Vertical(_)) {
            fraction.sqrt()
        } else {
            fraction
        }
    }

    pub(super) fn value_at(&self, fraction: f32, kind: ShapeKind) -> f64 {
        let fraction = f64::from(fraction);
        let fraction = if matches!(kind, ShapeKind::Vertical(_)) {
            fraction * fraction
        } else {
            fraction
        };
        lerp(self.range.clone(), fraction)
    }
}

impl Controls<'_> {
    pub(super) fn paint(&self, ui: &Ui, r: &Response, kind: ShapeKind, reading: &Reading, n: f64) {
        if !ui.is_rect_visible(r.rect) {
            return;
        }
        let t = self.theme;
        let style = t.component(Component::Controls);
        let highlight = pointer_state(r).map(|state| t.color(state));
        let ink = |color| highlight.map_or(color, |fill| t.interaction_text(fill, color));
        let rect = r.rect.shrink(1.);
        let p = ui.painter();
        let width = style.stroke.width.max(1.);
        if r.enabled() && r.has_focus() {
            p.rect_stroke(
                rect,
                style.radius,
                (width, t.color(State::Focus)),
                StrokeKind::Inside,
            );
        }
        let base = reading.position(reading.default, kind);
        let value = reading.position(n, kind);
        let automated = reading.automation.map(|v| reading.position(v, kind));
        let start = if reading.scale == Scale::Pan {
            base
        } else {
            0.
        };
        let c = rect.center();
        if matches!(kind, ShapeKind::Knob) {
            let radius = (rect.width().min(rect.height()) * 0.5 - 4.).max(3.);
            let direction = |v: f32| Vec2::angled((1.5 * v - 1.25) * PI);
            let point = |v: f32, r: f32| c + direction(v) * r;
            let arc = |a: f32, b: f32, color| {
                let steps = ((b - a).abs() * 48.).ceil().max(1.) as usize;
                let path = (0..=steps)
                    .map(|i| point(lerp(a..=b, i as f32 / steps as f32), radius))
                    .collect();
                p.add(Shape::line(path, (width + 1., color)));
            };
            if self.options.knob != Knob::Minimal {
                arc(0., 1., t.line);
                arc(start, value, t.accent);
            }
            if self.options.knob == Knob::Ring {
                if let Some(fill) = highlight {
                    p.circle_filled(c, radius - 2., fill);
                }
            } else {
                p.circle(
                    c,
                    radius - 2.,
                    highlight.unwrap_or(style.fill),
                    style.stroke,
                );
            }
            p.line_segment(
                [point(base, radius - 1.), point(base, radius + 3.)],
                (width, style.text),
            );
            let inner = if self.options.knob == Knob::Ring {
                0.52
            } else {
                0.16
            };
            p.line_segment(
                [point(value, radius * inner), point(value, radius - 1.)],
                (width + 1., ink(t.accent)),
            );
            if let Some(v) = automated {
                p.circle_filled(point(v, radius + 2.), 2.3, t.warning);
            }
        } else {
            let vertical = matches!(kind, ShapeKind::Vertical(_));
            let point = |v: f32| {
                if vertical {
                    pos2(c.x, lerp(rect.bottom() - 5. ..=rect.top() + 5., v))
                } else {
                    pos2(lerp(rect.left() + 5. ..=rect.right() - 5., v), c.y)
                }
            };
            let across = if vertical { Vec2::X } else { Vec2::Y };
            let tick = |v, length: f32, color| {
                let a = point(v);
                p.line_segment([a - length * across, a + length * across], (width, color));
            };
            if vertical {
                for db in [-60., -30., -18., -12., -6., 6., 12.] {
                    tick(reading.position(db, kind), rect.width() * 0.38, t.line);
                }
            }
            tick(
                base,
                if vertical { rect.width() * 0.48 } else { 8. },
                t.muted,
            );
            p.line_segment([point(0.), point(1.)], (width + 3., t.bg));
            p.line_segment([point(start), point(value)], (width + 1., t.accent));
            let handle = if self.options.slim { 5. } else { 11. };
            let size = if vertical {
                vec2(t.fader, handle)
            } else {
                vec2(handle, t.fader.min(rect.height() - 2.))
            };
            let cap = Rect::from_center_size(point(value), size);
            let idle = if self.options.slim {
                t.accent
            } else {
                style.fill
            };
            p.rect(
                cap,
                style.radius,
                highlight.unwrap_or(idle),
                (width, ink(t.muted)),
                StrokeKind::Inside,
            );
            if !self.options.slim {
                tick(value, 0.42 * size.dot(across), ink(style.text));
            }
            if let Some(v) = automated {
                p.circle_filled(
                    point(v) + across * (size.dot(across) * 0.5 + 2.),
                    2.3,
                    t.warning,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{music_controls::Options, theme::Theme};

    #[test]
    fn knob_and_fader_styles_share_feedback_only_inside_the_control() {
        let mut theme = Theme::default();
        theme.semantic.hover = Some(Color32::WHITE);
        let reading = Reading {
            binding: Id::new("test-pan"),
            automation_address: None,
            value: 0.5,
            range: -1.0..=1.0,
            speed: 0.01,
            default: 0.,
            scale: Scale::Pan,
            automation: None,
        };
        let rect = Rect::from_min_size(pos2(10., 10.), vec2(64., 64.));
        let pos = rect.center();
        for (kind, knob, slim) in [
            (ShapeKind::Knob, Knob::Arc, false),
            (ShapeKind::Knob, Knob::Ring, false),
            (ShapeKind::Knob, Knob::Minimal, false),
            (ShapeKind::Horizontal, Knob::Arc, false),
            (ShapeKind::Vertical([0.; 2]), Knob::Arc, true),
        ] {
            let controls = Controls {
                theme: &theme,
                options: Options {
                    knob,
                    slim,
                    ..Default::default()
                },
                sensitivity: 1.,
                zh: false,
            };
            let ctx = Context::default();
            let frame = |events| {
                let mut out = ctx.run_ui(
                    RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let r = ui.interact(rect, Id::new("control"), Sense::click_and_drag());
                        controls.paint(ui, &r, kind, &reading, reading.value);
                    },
                );
                out.textures_delta.clear();
                let fill = out.shapes.iter().find_map(|shape| match &shape.shape {
                    Shape::Circle(c) => Some(c.fill),
                    Shape::Rect(r) if r.rect != rect.shrink(1.) => Some(r.fill),
                    _ => None,
                });
                let black_mark = out.shapes.iter().any(|s| matches!(
                    &s.shape, Shape::LineSegment { stroke, .. } if stroke.color == Color32::BLACK
                ));
                (fill, black_mark)
            };
            let idle = frame(vec![]);
            let hover = frame(vec![Event::PointerMoved(pos)]);
            assert_eq!(hover.0, Some(Color32::WHITE));
            if !slim {
                assert!(hover.1);
            }
            let down = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            };
            assert_eq!(frame(vec![down]).0, Some(theme.color(State::Pressed)));
            assert_eq!(frame(vec![Event::PointerMoved(pos2(100., 100.))]), idle);
            assert_eq!(frame(vec![Event::PointerGone]), idle);
        }
    }
}

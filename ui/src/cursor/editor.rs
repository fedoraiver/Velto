use super::{Glyph, Kind, Settings, glyph::LIMIT};
use crate::tr;
use egui::*;

pub(super) const KINDS: [(Kind, &str); 11] = [
    (Kind::Select, "Select"),
    (Kind::Pencil, "Pencil"),
    (Kind::Eraser, "Eraser"),
    (Kind::Scissors, "Scissors"),
    (Kind::Move, "Move"),
    (Kind::Stretch, "Stretch"),
    (Kind::Copy, "Copy"),
    (Kind::Velocity, "Velocity"),
    (Kind::Curve, "Curve"),
    (Kind::Audition, "Audition"),
    (Kind::Forbidden, "Forbidden"),
];

#[derive(Default)]
pub(crate) struct Editor {
    kind: Kind,
    replace: bool,
    start: Option<[u8; 2]>,
}

impl Editor {
    pub fn draw(&mut self, ui: &mut Ui, settings: &mut Settings, text: Color32, zh: bool) {
        let t = |s| tr(zh, s);
        let [r, g, b, _] = text.to_srgba_unmultiplied();
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut settings.enabled, t("Velto cursors"));
            let mut color = settings.color.unwrap_or([r, g, b]);
            if ui.color_edit_button_srgb(&mut color).changed() {
                settings.color = Some(color);
            }
            let mut custom = settings.color.is_some();
            if ui.checkbox(&mut custom, t("Cursor color")).changed() {
                settings.color = custom.then_some(color);
            }
        });
        ui.add(
            Slider::new(&mut settings.size, 16..=48)
                .suffix(" pt")
                .text(t("Cursor size")),
        );
        ui.add(
            Slider::new(&mut settings.opacity, 20..=100)
                .suffix("%")
                .text(t("Opacity")),
        );
        ui.horizontal_wrapped(|ui| {
            for (kind, name) in KINDS {
                let side = f32::from(settings.size).max(24.) + 8.;
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
                if response.clicked() {
                    self.kind = kind;
                    self.replace = false;
                    self.start = None;
                }
                let style = ui.style().interact_selectable(&response, self.kind == kind);
                ui.painter()
                    .rect(rect, 3, style.bg_fill, style.bg_stroke, StrokeKind::Inside);
                let sprite = settings.sprite(ui.ctx(), kind, [r, g, b]);
                let [x, y] = sprite.image.hotspot.map(f32::from);
                let half = sprite.image.size[0] as f32 * 0.5;
                let pos = rect.center() + vec2(x - half, y - half) / ui.ctx().pixels_per_point();
                sprite.paint(&ui.painter_at(rect), pos);
                if response.hovered() {
                    super::mark(ui, rect, kind);
                }
                response.on_hover_text(t(name));
            }
        });
        let mut glyph = settings.glyph(self.kind);
        ui.horizontal_wrapped(|ui| {
            let (_, name) = KINDS.iter().find(|(k, _)| *k == self.kind).unwrap();
            ui.strong(t(name));
            ui.label(t("Hotspot"));
            for (axis, coord) in ["X", "Y"].into_iter().zip(&mut glyph.hotspot) {
                ui.add(
                    DragValue::new(coord)
                        .prefix(format!("{axis} "))
                        .range(0..=24),
                );
            }
            if ui.button(t("Reset this cursor")).clicked() {
                glyph = self.kind.builtin();
                self.replace = false;
            }
        });
        ui.collapsing(t("Edit cursor shape"), |ui| {
            ui.weak(t("Click to set the hotspot. Drag to add a line."));
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.replace, t("Replace shape on next drag"));
                if ui
                    .add_enabled(glyph.lines.len() > 1, Button::new(t("Undo line")))
                    .clicked()
                {
                    glyph.lines.pop();
                }
                ui.weak(format!("{} / {LIMIT}", glyph.lines.len()));
            });
            self.grid(ui, &mut glyph);
        });
        if glyph != self.kind.builtin() {
            settings.assets.insert(self.kind, glyph);
        } else {
            settings.assets.remove(&self.kind);
        }
        if ui.button(t("Reset cursors")).clicked() {
            *settings = Settings::default();
            *self = Self::default();
        }
    }

    fn grid(&mut self, ui: &mut Ui, glyph: &mut Glyph) {
        let side = ui.available_width().clamp(96., 208.);
        let (bounds, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
        let rect = bounds.shrink(8.);
        let step = rect.width() / 24.;
        let point = |[x, y]: [u8; 2]| rect.min + vec2(x as f32, y as f32) * step;
        let units = |p: Pos2| {
            let offset = (rect.clamp(p) - rect.min) / step;
            [offset.x.round() as u8, offset.y.round() as u8]
        };
        let p = ui.painter_at(bounds);
        let v = ui.visuals();
        p.rect_filled(bounds, 3, v.extreme_bg_color);
        for i in (0..=24).step_by(4) {
            let pos = point([i, i]);
            p.vline(pos.x, rect.y_range(), v.widgets.noninteractive.bg_stroke);
            p.hline(rect.x_range(), pos.y, v.widgets.noninteractive.bg_stroke);
        }
        for &[x, y, u, v] in &glyph.lines {
            p.line_segment(
                [point([x, y]), point([u, v])],
                (step, ui.visuals().text_color()),
            );
        }
        if ui.input(crate::widgets::pointer_cancelled) {
            self.start = None;
        } else if let Some(pos) = response.interact_pointer_pos() {
            if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                self.start = Some(units(pos));
            }
            if response.clicked() {
                glyph.hotspot = units(pos);
            } else if (self.replace || glyph.lines.len() < LIMIT)
                && (response.dragged_by(PointerButton::Primary)
                    || response.drag_stopped_by(PointerButton::Primary))
                && let Some([x, y]) = self.start
            {
                let [u, v] = units(pos);
                p.line_segment(
                    [point([x, y]), point([u, v])],
                    (step, ui.visuals().selection.stroke.color),
                );
                if response.drag_stopped() && [x, y] != [u, v] {
                    if std::mem::take(&mut self.replace) {
                        glyph.lines.clear();
                    }
                    glyph.lines.push([x, y, u, v]);
                }
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.start = None;
        }
        let center = point(glyph.hotspot);
        p.circle_stroke(center, 5., (2., v.warn_fg_color));
        p.circle_filled(center, 1.5, v.warn_fg_color);
    }
}

#[cfg(test)]
#[test]
fn cursor_grid_replaces_one_shape_on_release_and_moves_its_hotspot() {
    let ctx = Context::default();
    let mut editor = Editor {
        replace: true,
        ..Default::default()
    };
    let mut glyph = Kind::Copy.builtin();
    let mut frame = |events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| editor.grid(ui, &mut glyph));
        out.textures_delta.clear();
        glyph.clone()
    };
    let button = |pos, pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    frame(vec![]);
    let a = pos2(40., 48.);
    let b = pos2(120., 152.);
    frame(button(a, true));
    assert_eq!(frame(vec![Event::PointerMoved(b)]), Kind::Copy.builtin());
    let edited = frame(button(b, false));
    assert_eq!(edited.lines, [[4, 5, 14, 18]]);
    frame(button(a, true));
    let result = frame(button(a, false));
    assert_eq!(result.hotspot, [4, 5]);
    assert_eq!(result.lines, edited.lines);
}

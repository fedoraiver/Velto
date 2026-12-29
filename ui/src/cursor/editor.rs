use super::{
    Glyph, Kind, Settings,
    glyph::{GRID, LIMIT, SIDE},
};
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
        self.toolbar(ui, settings, [r, g, b], zh);
        let builtin = self.kind.builtin();
        let mut asset = settings.assets.get(&self.kind).cloned();
        let mut hotspot = builtin
            .hotspot(asset.as_ref())
            .map(|v| (v * GRID / SIDE).round() as u8);
        ui.horizontal_wrapped(|ui| {
            let (_, name) = KINDS.iter().find(|(k, _)| *k == self.kind).unwrap();
            ui.strong(t(name));
            ui.label(t("Hotspot"));
            let mut changed = false;
            for (axis, coord) in ["X", "Y"].into_iter().zip(&mut hotspot) {
                changed |= ui
                    .add(
                        DragValue::new(coord)
                            .prefix(format!("{axis} "))
                            .range(0..=24),
                    )
                    .changed();
            }
            if changed {
                asset
                    .get_or_insert(Glyph {
                        hotspot,
                        lines: None,
                    })
                    .hotspot = hotspot;
            }
            if ui.button(t("Reset this cursor")).clicked() {
                asset = None;
                self.start = None;
                self.replace = false;
            }
        });
        ui.collapsing(t("Edit cursor shape"), |ui| {
            ui.weak(t("Click to set the hotspot. Drag to add a line."));
            let mut lines = asset
                .as_ref()
                .and_then(|g| g.lines.clone())
                .unwrap_or_else(|| builtin.grid_lines());
            let before = lines.len();
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.replace, t("Replace shape on next drag"));
                if ui
                    .add_enabled(lines.len() > 1, Button::new(t("Undo line")))
                    .clicked()
                {
                    lines.pop();
                }
                ui.weak(format!("{} / {LIMIT}", lines.len()));
            });
            if before != lines.len() {
                asset = Some(Glyph {
                    hotspot,
                    lines: Some(lines),
                });
            }
            self.grid(ui, &mut asset);
        });
        if let Some(glyph) = asset {
            settings.assets.insert(self.kind, glyph);
        } else {
            settings.assets.remove(&self.kind);
        }
        if ui.button(t("Reset cursors")).clicked() {
            *settings = Settings::default();
            *self = Self::default();
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, settings: &Settings, color: [u8; 3], zh: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(2.);
            let side = (f32::from(settings.size) + 6.)
                .max(26.)
                .max(ui.spacing().interact_size.y);
            for (kind, name) in KINDS {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
                if response.clicked() {
                    *self = Self {
                        kind,
                        ..Default::default()
                    };
                }
                let selected = self.kind == kind;
                let label = tr(zh, name);
                response.widget_info(|| {
                    WidgetInfo::selected(
                        WidgetType::SelectableLabel,
                        response.enabled(),
                        selected,
                        &label,
                    )
                });
                if response.gained_focus() {
                    response.scroll_to_me(None);
                }
                let v = ui.visuals();
                if selected || response.hovered() {
                    let fill = if selected {
                        v.selection.bg_fill
                    } else {
                        v.widgets.hovered.weak_bg_fill
                    };
                    ui.painter().rect_filled(rect, 4, fill);
                }
                if response.has_focus() {
                    ui.painter().rect_stroke(
                        rect,
                        4,
                        v.widgets.active.bg_stroke,
                        StrokeKind::Inside,
                    );
                }
                let sprite = settings.sprite(ui.ctx(), kind, color);
                let scale = ui.ctx().pixels_per_point();
                let offset = sprite.rect(Pos2::ZERO, scale).center().to_vec2();
                sprite.paint(&ui.painter_at(rect), rect.center() - offset);
                if response.hovered() {
                    super::mark(ui, rect, kind);
                }
                response.on_hover_text(label);
            }
        });
    }

    fn grid(&mut self, ui: &mut Ui, asset: &mut Option<Glyph>) {
        let builtin = self.kind.builtin();
        let side = ui.available_width().clamp(96., 208.);
        let (bounds, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
        let rect = bounds.shrink(8.);
        let step = rect.width() / GRID;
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
        let scale = rect.width() / SIDE;
        let at = |a: Pos2| rect.min + a.to_vec2() * scale;
        for stroke in builtin.strokes(asset.as_ref()) {
            let ink = (stroke.width * scale, v.text_color());
            if stroke.ring > 0. {
                p.circle_stroke(at(stroke.a), stroke.ring * scale, ink);
            } else if stroke.a == stroke.b {
                p.circle_filled(at(stroke.a), ink.0 * 0.5, ink.1);
            } else {
                p.line_segment([at(stroke.a), at(stroke.b)], ink);
            }
        }
        if ui.input(crate::widgets::pointer_cancelled) {
            self.start = None;
        } else if let Some(pos) = response.interact_pointer_pos() {
            if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                self.start = Some(units(pos));
            }
            if response.clicked() {
                let hotspot = units(pos);
                asset
                    .get_or_insert(Glyph {
                        hotspot,
                        lines: None,
                    })
                    .hotspot = hotspot;
            } else if (self.replace
                || asset
                    .as_ref()
                    .and_then(|g| g.lines.as_ref())
                    .is_none_or(|lines| lines.len() < LIMIT))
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
                    let glyph = asset.get_or_insert_with(|| Glyph {
                        hotspot: builtin.hotspot.map(|v| (v * GRID / SIDE).round() as u8),
                        lines: None,
                    });
                    if std::mem::take(&mut self.replace) {
                        glyph.lines = Some(Vec::new());
                    }
                    glyph
                        .lines
                        .get_or_insert_with(|| builtin.grid_lines())
                        .push([x, y, u, v]);
                }
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.start = None;
        }
        let [x, y] = builtin.hotspot(asset.as_ref());
        let center = at(pos2(x, y));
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
    editor.kind = Kind::Copy;
    let mut glyph = None;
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
    assert_eq!(frame(vec![Event::PointerMoved(b)]), None);
    let edited = frame(button(b, false)).unwrap();
    assert_eq!(edited.lines.as_ref().unwrap(), &[[4, 5, 14, 18]]);
    frame(button(a, true));
    let result = frame(button(a, false)).unwrap();
    assert_eq!(result.hotspot, [4, 5]);
    assert_eq!(result.lines, edited.lines);
}

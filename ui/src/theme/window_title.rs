//! Add pointer feedback to the foreground-only icons in egui's native window titles.
use super::{State, close_colors, pointer_state};
use egui::{Plugin, Response, Sense, Shape, Style, Ui, layers::ShapeIdx};

pub(super) struct TitleButtons;

impl Plugin for TitleButtons {
    fn debug_name(&self) -> &'static str {
        "Velto window title buttons"
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx();
        let Some(layer) = ctx.pointer_hover_pos().and_then(|pos| ctx.layer_id_at(pos)) else {
            return;
        };
        // egui 0.36 title_ui trims the drag rectangle exactly at the two
        // buttons. Use the actual hit response, including clipping and capture.
        let Some(title) = ctx.read_response(layer.id.with("__title_click")) else {
            return;
        };
        for id in ctx.interaction_snapshot(|s| s.contains_pointer.clone()) {
            let Some(button) = ctx.read_response(id) else {
                continue;
            };
            if button.layer_id != layer
                || button.sense != Sense::click()
                || !title.rect.y_range().contains(button.rect.center().y)
            {
                continue;
            }
            let close = button.rect.left() == title.rect.right();
            if !close && button.rect.right() != title.rect.left() {
                continue;
            }
            let state = if button.enabled()
                && button.is_pointer_button_down_on()
                && ctx
                    .pointer_hover_pos()
                    .is_some_and(|p| button.interact_rect.contains(p))
                && !ctx.input(crate::widgets::pointer_cancelled)
            {
                Some(State::Pressed)
            } else {
                pointer_state(&button)
            };
            if let Some(state) = state {
                highlight(&button, close, state, &ctx.global_style());
                break;
            }
        }
    }
}

fn highlight(button: &Response, close: bool, state: State, style: &Style) {
    let widgets = &style.visuals.widgets;
    let visuals = if state == State::Pressed {
        &widgets.active
    } else {
        &widgets.hovered
    };
    let (fill, ink) = if close {
        close_colors(Some(state), style.visuals.text_color())
    } else {
        (visuals.bg_fill, visuals.fg_stroke.color)
    };
    let rect = button.rect;
    let original_alpha = style.interact(button).fg_stroke.color.a().max(1);
    button.ctx.graphics_mut(|layers| {
        let Some(list) = layers.get_mut(button.layer_id) else {
            return;
        };
        // Preserve egui's triangle rotation, clipping, window fades and layer
        // order. Never add a second interactive widget or redraw the title.
        let count = if close { 2 } else { 1 };
        let glyphs: Vec<_> = list
            .all_entries()
            .enumerate()
            .filter_map(|(i, s)| match &s.shape {
                Shape::LineSegment { points, .. }
                    if close && points.iter().all(|p| rect.contains(*p)) =>
                {
                    Some(ShapeIdx(i))
                }
                Shape::Path(p) if !close && p.points.len() == 3 && rect.contains(p.points[2]) => {
                    Some(ShapeIdx(i))
                }
                _ => None,
            })
            .take(count)
            .collect();
        if glyphs.len() != count {
            return;
        }
        for (i, index) in glyphs.into_iter().enumerate() {
            list.mutate_shape(index, |s| {
                let color = match &mut s.shape {
                    Shape::Path(p) => &mut p.fill,
                    Shape::LineSegment { stroke, .. } => &mut stroke.color,
                    _ => return,
                };
                let opacity = f32::from(color.a()) / f32::from(original_alpha);
                *color = ink.gamma_multiply(opacity);
                if i == 0 {
                    let bg = Shape::rect_filled(
                        rect,
                        visuals.corner_radius,
                        fill.gamma_multiply(opacity),
                    );
                    let icon = std::mem::replace(&mut s.shape, Shape::Noop);
                    s.shape = Shape::Vec(vec![bg, icon]);
                }
            });
        }
    });
}

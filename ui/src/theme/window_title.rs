//! Add pointer feedback behind egui's native rotating collapse triangle.
use super::{State, pointer_state};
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
        // egui 0.36 title_ui starts the drag rectangle at the triangle's
        // right edge. The close button handles its own painting and input.
        let Some(title) = ctx.read_response(layer.id.with("__title_click")) else {
            return;
        };
        for id in ctx.interaction_snapshot(|s| s.contains_pointer.clone()) {
            let Some(button) = ctx.read_response(id) else {
                continue;
            };
            if button.layer_id != layer
                || button.sense != Sense::click()
                || button.rect.right() != title.rect.left()
                || !title.rect.y_range().contains(button.rect.center().y)
            {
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
                highlight(&button, state, &ctx.global_style());
                break;
            }
        }
    }
}

fn highlight(button: &Response, state: State, style: &Style) {
    let widgets = &style.visuals.widgets;
    let visuals = if state == State::Pressed {
        &widgets.active
    } else {
        &widgets.hovered
    };
    let rect = button.rect;
    let original_alpha = style.interact(button).fg_stroke.color.a().max(1);
    button.ctx.graphics_mut(|layers| {
        let Some(list) = layers.get_mut(button.layer_id) else {
            return;
        };
        // Preserve egui's triangle rotation, clipping, window fades and layer
        // order. Never add a second interactive widget or redraw the title.
        let Some(index) = list.all_entries().position(|s| {
            matches!(&s.shape, Shape::Path(p) if p.points.len() == 3 && rect.contains(p.points[2]))
        }) else {
            return;
        };
        list.mutate_shape(ShapeIdx(index), |s| {
            let Shape::Path(path) = &mut s.shape else {
                return;
            };
            let opacity = f32::from(path.fill.a()) / f32::from(original_alpha);
            path.fill = visuals.fg_stroke.color.gamma_multiply(opacity);
            let bg = Shape::rect_filled(
                rect,
                visuals.corner_radius,
                visuals.bg_fill.gamma_multiply(opacity),
            );
            let icon = std::mem::replace(&mut s.shape, Shape::Noop);
            s.shape = Shape::Vec(vec![bg, icon]);
        });
    });
}

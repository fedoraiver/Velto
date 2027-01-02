//! egui's Window couples the four edges to corner resizing. Fixed-size
//! editors still need independent viewport edges and a draggable title.
use super::*;
use egui::{Context, CursorIcon, PointerButton, Sense};

pub(super) fn drag(ctx: &Context, layer: LayerId, rect: Rect, work: Rect) -> Option<Rect> {
    let key = layer.id.with("wrapper-edge");
    let handle = ctx.dragged_id().and_then(|id| {
        let edge = (0_usize..4).find(|&edge| id == key.with(edge))?;
        let response = ctx.read_response(id)?;
        let delta = response.total_drag_delta()?;
        response
            .dragged_by(PointerButton::Primary)
            .then_some((edge, delta))
    });
    let Some((edge, delta)) = handle else {
        ctx.data_mut(|d| d.remove::<Rect>(key));
        return None;
    };
    let start = ctx.data_mut(|d| *d.get_temp_mut_or::<Rect>(key, rect));
    if ctx.input(crate::widgets::pointer_cancelled) {
        ctx.stop_dragging();
        return Some(start);
    }
    let mut next = constrain(start, MIN_SIZE, work);
    let axis = edge / 2;
    let min = MIN_SIZE[axis].min(next.size()[axis]);
    if edge % 2 == 0 {
        next.min[axis] = (start.min[axis] + delta[axis])
            .min(next.max[axis] - min)
            .max(work.min[axis]);
    } else {
        next.max[axis] = (start.max[axis] + delta[axis])
            .max(next.min[axis] + min)
            .min(work.max[axis]);
    }
    Some(next)
}

pub(super) fn register(ctx: &Context, layer: LayerId, rect: Rect, work: Rect) {
    let key = layer.id.with("wrapper-edge");
    let mut ui = Ui::new(
        ctx.clone(),
        key,
        UiBuilder::new().layer_id(layer).max_rect(rect),
    );
    ui.set_clip_rect(work);
    let side = ui.style().interaction.resize_grab_radius_side;
    let corner = ui.style().interaction.resize_grab_radius_corner;
    let vertical = vec2(side, -corner);
    let horizontal = vec2(-corner, side);
    let tl = rect.left_top();
    let tr = rect.right_top();
    let bl = rect.left_bottom();
    let br = rect.right_bottom();
    for (edge, (from, to, margin)) in [
        (tl, bl, vertical),
        (tr, br, vertical),
        (tl, tr, horizontal),
        (bl, br, horizontal),
    ]
    .into_iter()
    .enumerate()
    {
        let hit = Rect::from_min_max(from, to).expand2(margin);
        if hit.is_positive() {
            ui.interact(hit, key.with(edge), Sense::DRAG)
                .on_hover_and_drag_cursor(if edge < 2 {
                    CursorIcon::ResizeHorizontal
                } else {
                    CursorIcon::ResizeVertical
                });
        }
    }
    // A titleless Window otherwise begins an area move on the bare frame.
    for (index, point) in [tl, tr, bl, br].into_iter().enumerate() {
        let hit = Rect::from_center_size(point, Vec2::splat(2. * corner));
        ui.interact(
            hit.intersect(rect),
            key.with(("corner", index)),
            Sense::DRAG,
        );
    }
}

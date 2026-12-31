//! The handle captures a primary drag. Ordinary clicks still belong to the ruler.
use super::*;
use crate::{arrangement::header_divider, preview};

#[derive(Clone, Copy)]
pub(super) struct Drag {
    surface: Id,
    frame: u64,
    offset: f32,
}

fn surface(response: &Response, revision: u64) -> Id {
    response.id.with((response.ctx.viewport_id(), revision))
}

impl View {
    // Move the axis before navigation paints the scrollbar and before the grid,
    // clips and playhead take their common snapshot of the transform.
    pub(super) fn advance_scrub(
        &mut self,
        response: &Response,
        body: Rect,
        revision: u64,
        x: &mut Axis,
    ) -> Option<Pos2> {
        let mut drag = self.scrub.take()?;
        let ctx = &response.ctx;
        let frame = ctx.cumulative_frame_nr();
        let (point, down, cancel, dt) = ctx.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_down(),
                gesture_cancelled(i) || i.pointer.secondary_down() || i.pointer.middle_down(),
                i.stable_dt.min(0.05),
            )
        });
        let released = response.drag_stopped_by(PointerButton::Primary);
        if cancel
            || !response.enabled()
            || drag.surface != surface(response, revision)
            || frame > drag.frame + 1
            || point.is_none()
            || !(down || released || response.clicked())
        {
            x.offset = drag.offset;
            self.press = None;
            return None;
        }
        if down {
            drag.frame = frame;
            self.scrub = Some(drag);
        }
        if !released && !response.dragged_by(PointerButton::Primary) {
            return None;
        }
        self.press = None;
        let point = point?;
        if !released && x.visible < x.total {
            let edge = 32_f32.min(body.width() * 0.2);
            let left = ((body.left() + edge - point.x) / edge).clamp(0., 1.);
            let right = ((point.x - body.right() + edge) / edge).clamp(0., 1.);
            // Preserve a margin introduced by zooming until the pointer pans away.
            let next = (x.offset + (right - left) * x.visible * dt)
                .clamp(x.offset.min(0.), x.offset.max(x.total - x.visible));
            if next != x.offset {
                x.offset = next;
                ctx.request_repaint();
            }
        }
        Some(point)
    }

    pub(in crate::arrangement) fn arrangement_playhead(
        &mut self,
        ui: &mut Ui,
        t: &Timeline,
        doc: &Document,
        display: f64,
        theme: &Theme,
        zh: bool,
    ) -> Option<Value> {
        let ctx = &t.response.ctx;
        let key = t.response.id.with(("playhead", doc.revision));
        let beat = t.scrub_point.map_or_else(
            || preview::get(ctx, key).unwrap_or(display),
            |pos| t.beat(t.body.clamp(pos).x),
        );
        let top = t.view.top();
        let handle = t.playhead_x(beat).map(|x| {
            Rect::from_x_y_ranges(
                (x - 8.).max(t.body.left() - 4.)..=(x + 8.).min(t.body.right()),
                top..=top + 13.,
            )
        });
        let over = |p| handle.is_some_and(|rect| rect.contains(p));
        if t.response.is_pointer_button_down_on()
            && t.response.enabled()
            && ctx.input(|i| {
                i.pointer.primary_pressed()
                    && !gesture_cancelled(i)
                    && i.pointer.press_origin().is_some_and(over)
            })
        {
            self.scrub = Some(Drag {
                surface: surface(&t.response, doc.revision),
                frame: ctx.cumulative_frame_nr(),
                offset: t.beat_offset,
            });
        }
        let highlight = self.scrub.is_some()
            || t.scrub_point.is_some()
            || (t.response.hover_pos().is_some_and(over) && !ctx.input(|i| i.pointer.any_down()));
        if highlight {
            ui.set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        t.draw_playhead(beat, theme, highlight);

        // At beat zero the divider runs through the handle. Reserve only the
        // nine painted points at the top and keep the rest of its grip intact.
        let clip = ui.clip_rect();
        if handle.is_some_and(|r| r.left() <= t.body.left() + 4.) {
            ui.shrink_clip_rect(Rect::everything_below(top + 9.));
        }
        header_divider::show(ui, t, theme, zh);
        ui.set_clip_rect(clip);

        if t.scrub_point.is_some() && t.response.drag_stopped_by(PointerButton::Primary) {
            let seek = json!({"op":"seek","beat":beat});
            preview::stage(ctx, key, &seek, preview::Until::Status, beat);
            return Some(seek);
        }
        None
    }
}

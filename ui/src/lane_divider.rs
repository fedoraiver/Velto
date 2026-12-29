//! Lane sizing is a desktop preference. Preview from the initial press and
//! commit only on release, even if the pointer has left the lane.
use crate::{theme::Theme, tr, widgets::pointer_cancelled};
use egui::*;

pub enum Change {
    Resize,
    Reset,
}

fn reset_requested(response: &Response) -> bool {
    crate::mouse::dispatch(response, crate::mouse::Target::Divider)
}

/// Read the captured divider before placing the timeline or the scroll rows.
/// One pointer can resize at most one row, including its final release frame.
pub fn drag(ui: &Ui) -> Option<(Id, f32)> {
    let ctx = ui.ctx();
    let id = ctx.dragged_id().or_else(|| ctx.drag_stopped_id())?;
    let start = ctx.data(|d| d.get_temp::<Press>(id))?;
    if !ui.is_enabled() || ui.input(pointer_cancelled) {
        ctx.data_mut(|d| d.remove::<Press>(id));
        return None;
    }
    let y = ui.input(|i| i.pointer.interact_pos())?.y;
    Some((id, y - start.0))
}

#[derive(Clone, Copy, Default)]
struct Press(f32);

pub fn interact(ui: &Ui, id: Id, rect: Rect, theme: &Theme, zh: bool) -> Option<Change> {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let reset = reset_requested(&response);
    let active = response.hovered() || response.dragged();
    let p = ui.painter();
    let y = rect.center().y;
    let x = rect.center().x;
    let ink = if active { theme.feedback() } else { theme.line };
    p.hline(rect.x_range(), y, (1., ink));
    p.hline(
        x - 13. ..=x + 13.,
        y,
        (3., if active { ink } else { theme.muted }),
    );
    crate::cursor::horizontal_divider(ui, &response);
    let response = response.on_hover_text(tr(zh, "Drag to resize the lane"));
    if !response.enabled() || ui.input(pointer_cancelled) {
        if response.dragged() {
            ui.ctx().stop_dragging();
        }
        ui.data_mut(|d| d.remove::<Press>(id));
        return None;
    }
    if response.is_pointer_button_down_on()
        && ui.input(|i| i.pointer.primary_pressed())
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        ui.data_mut(|d| d.insert_temp(id, Press(origin.y)));
    }
    if ui.input(|i| i.pointer.primary_released())
        && ui.data_mut(|d| d.remove_temp::<Press>(id)).is_some()
        && response.drag_stopped_by(PointerButton::Primary)
    {
        return Some(Change::Resize);
    }
    reset.then_some(Change::Reset)
}

pub const COLLAPSED: f32 = 22.;

pub fn velocity_height(ui: &Ui, theme: &Theme) -> f32 {
    let available = ui.available_height();
    if !theme.velocity_lane || available < 138. {
        return 0.;
    }
    let max = (available * 0.5).min(180.);
    let height = if theme.canvas.velocity_collapsed {
        COLLAPSED
    } else {
        theme
            .canvas
            .velocity_height
            .unwrap_or_else(|| (available * 0.18).clamp(36., 70.))
            .min(max)
    };
    if let Some((id, delta)) = drag(ui)
        && id == ui.id().with("velocity-divider")
    {
        if theme.canvas.velocity_collapsed && height - delta < 36. {
            return COLLAPSED;
        }
        return (height - delta).clamp(36., max);
    }
    height
}

pub fn velocity(ui: &Ui, view: Rect, body: Rect, height: f32, theme: &mut Theme, zh: bool) {
    if height == 0. {
        return;
    }
    let collapsed = height == COLLAPSED;
    let bar = Rect::from_x_y_ranges(view.x_range(), body.bottom() - 4. ..=body.bottom() + 4.);
    let label = Rect::from_min_max(bar.left_bottom(), pos2(body.left(), view.bottom()));
    let toggle = ui
        .interact(label, ui.id().with("velocity-toggle"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tr(
            zh,
            if collapsed {
                "Expand velocity lane"
            } else {
                "Collapse velocity lane"
            },
        ));
    let ink = if toggle.hovered() {
        theme.feedback()
    } else {
        theme.muted
    };
    let p = ui.painter_at(label);
    let c = label.left_center() + vec2(9., 0.);
    let dy = if collapsed { -2. } else { 2. };
    p.line_segment([c + vec2(-3., -dy), c + vec2(0., dy)], (1.5, ink));
    p.line_segment([c + vec2(0., dy), c + vec2(3., -dy)], (1.5, ink));
    p.text(
        c + vec2(8., 0.),
        Align2::LEFT_CENTER,
        tr(zh, "Velocity"),
        FontId::proportional(11.),
        ink,
    );
    if toggle.clicked() {
        theme.canvas.velocity_collapsed ^= true;
    }
    match interact(ui, ui.id().with("velocity-divider"), bar, theme, zh) {
        Some(Change::Reset) => {
            theme.canvas.velocity_height = None;
            theme.canvas.velocity_collapsed = false;
        }
        Some(Change::Resize) if !collapsed => {
            theme.canvas.velocity_height = Some(height);
            theme.canvas.velocity_collapsed = false;
        }
        _ => {}
    }
}

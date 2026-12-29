//! The divider owns both clicks and drags above the header buttons and timeline.
use super::*;

#[derive(Clone, Copy)]
struct Press {
    x: f32,
    width: f32,
}

fn id(ui: &Ui) -> Id {
    ui.id()
        .with(("track-header-divider", ui.ctx().viewport_id()))
}

pub(super) fn automatic(width: f32) -> f32 {
    (width * 0.19).clamp(140., 205.).min(width * 0.45)
}

/// Read the previous pass's hit target before laying out any of the rows.
pub(super) fn width(
    ui: &Ui,
    available: f32,
    automatic: f32,
    saved: &mut Option<f32>,
) -> (f32, bool) {
    let id = id(ui);
    // Keep the original automatic layout reachable even with the routing rail visible.
    let max = (available * 0.55)
        .min(480.)
        .max(automatic)
        .min((available - 24.).max(0.));
    let bounded = |width: f32| width.clamp(110_f32.min(automatic).min(max), max);
    let current = bounded(saved.unwrap_or(automatic));
    let Some(response) = ui.ctx().read_response(id) else {
        return (current, false);
    };
    if max <= 0. || !ui.is_enabled() || !response.enabled() || ui.input(timeline::gesture_cancelled)
    {
        ui.data_mut(|d| d.remove::<Press>(id));
        return (current, false);
    }
    if response.is_pointer_button_down_on()
        && ui.input(|i| i.pointer.primary_pressed())
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        let start = Press {
            x: origin.x,
            width: current,
        };
        ui.data_mut(|d| d.insert_temp(id, start));
    }
    let press = ui.data(|d| d.get_temp::<Press>(id));
    if press.is_some() && !ui.input(|i| i.pointer.primary_down()) {
        ui.data_mut(|d| d.remove::<Press>(id));
    }
    if mouse::dispatch(&response, mouse::Target::Divider) {
        *saved = None;
        return (bounded(automatic), false);
    }
    let released = response.drag_stopped_by(PointerButton::Primary);
    if (released || response.dragged_by(PointerButton::Primary))
        && let Some(start) = press
        && let Some(pos) = response.interact_pointer_pos()
    {
        let width = bounded(start.width + (pos.x - start.x));
        if released && width != start.width {
            *saved = Some(width);
        }
        return (width, !released);
    }
    (current, false)
}

pub(super) fn show(ui: &Ui, t: &Timeline, theme: &Theme, zh: bool) {
    let x = t.body.left();
    let grip = Rect::from_x_y_ranges(x - 4. ..=x + 4., t.view.y_range());
    let response = ui.interact(grip, id(ui), Sense::click_and_drag());
    let dragging = response.dragged_by(PointerButton::Primary)
        && ui.data(|d| d.get_temp::<Press>(response.id).is_some());
    if dragging || (response.hovered() && !response.dragged()) {
        t.p.vline(x, t.view.y_range(), (2., theme.feedback()));
        cursor::mark(
            ui,
            if dragging { ui.clip_rect() } else { grip },
            Kind::Stretch,
        );
    }
    response.on_hover_text(tr(zh, "Drag to resize track headers"));
}

//! Widgets stage values locally. A gesture yields at most one engine edit.
use crate::theme::Theme;
use egui::*;

pub fn number(
    ui: &mut Ui,
    value: f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    precision: usize,
    suffix: &str,
) -> Option<f64> {
    let id = ui.next_auto_id().with("staged");
    let mut n = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(value);
    let r = ui.add(
        DragValue::new(&mut n)
            .range(range)
            .speed(speed)
            .max_decimals(precision)
            .suffix(suffix)
            .update_while_editing(false),
    );
    if r.dragged() || r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, n));
        None
    } else {
        ui.data_mut(|d| d.remove::<f64>(id));
        ((r.changed() || r.drag_stopped() || r.lost_focus()) && n != value).then_some(n)
    }
}

pub fn transport(ui: &mut Ui, play: bool, paused: bool, t: &Theme) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(30., 26.), Sense::click());
    let p = ui.painter();
    let c = r.center();
    p.rect_filled(
        r,
        t.radius,
        if response.hovered() { t.line } else { t.raised },
    );
    let ink = if play { t.accent } else { t.text };
    if !play {
        p.rect_filled(Rect::from_center_size(c, vec2(10., 10.)), 1, ink);
    } else if paused {
        for dx in [-3., 3.] {
            p.rect_filled(
                Rect::from_center_size(c + vec2(dx, 0.), vec2(3., 12.)),
                1,
                ink,
            );
        }
    } else {
        p.add(Shape::convex_polygon(
            vec![c + vec2(-4., -7.), c + vec2(7., 0.), c + vec2(-4., 7.)],
            ink,
            Stroke::NONE,
        ));
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

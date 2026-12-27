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

pub fn meter(ui: &mut Ui, peaks: [f32; 2], height: f32, t: &Theme) {
    let (r, _) = ui.allocate_exact_size(vec2(12., height), Sense::hover());
    for (i, a) in peaks.into_iter().enumerate() {
        let x = r.left() + 6. * i as f32;
        let level = (1. + a.max(0.0001).log10() / 3.).clamp(0., 1.);
        let mut bar = Rect::from_min_size(pos2(x, r.top()), vec2(4., height));
        ui.painter().rect_filled(bar, 0, t.bg);
        bar.min.y = bar.bottom() - level * height;
        ui.painter()
            .rect_filled(bar, 0, if a >= 0.98 { t.warning } else { t.success });
    }
}
pub fn fader(ui: &mut Ui, value: f32, height: f32, t: &Theme) -> Option<f32> {
    let (r, resp) = ui.allocate_exact_size(vec2(t.fader + 18., height), Sense::click_and_drag());
    let y0 = r.bottom() - 7.;
    let y1 = r.top() + 7.;
    let pos = |db: f32| lerp(y0..=y1, ((db + 90.) / 102.).sqrt());
    let mut db = ui.data(|d| d.get_temp::<f32>(resp.id)).unwrap_or(value);
    if resp.is_pointer_button_down_on()
        && let Some(p) = resp.interact_pointer_pos()
    {
        db = ((remap_clamp(p.y, y1..=y0, 1.0..=0.).powi(2) * 102. - 90.) * 10.).round() / 10.;
        ui.data_mut(|d| d.insert_temp(resp.id, db));
    }
    if resp.double_clicked() {
        db = 0.;
    }
    let x = r.center().x;
    let p = ui.painter();
    for db in [-60., -30., -18., -12., -6., 0., 6., 12.] {
        p.hline(
            r.x_range(),
            pos(db),
            (1., if db == 0. { t.muted } else { t.raised }),
        );
    }
    p.vline(x, y1..=y0, (4., t.bg));
    p.vline(x, pos(db)..=y0, (2., t.accent));
    let knob = Rect::from_center_size(pos2(x, pos(db)), vec2(t.fader, 13.));
    p.rect_filled(
        knob,
        t.radius,
        if resp.dragged() { t.accent } else { t.muted },
    );
    p.hline(knob.x_range(), pos(db), (1., t.panel));
    if resp.dragged() {
        resp.clone().on_hover_text(format!("{db:.1} dB"));
    }
    if resp.drag_stopped() || resp.clicked() {
        ui.data_mut(|d| d.remove::<f32>(resp.id));
        return (db != value).then_some(db);
    }
    None
}
pub fn knob(ui: &mut Ui, value: f32, t: &Theme, sensitivity: f32) -> Option<f32> {
    let (r, response) = ui.allocate_exact_size(vec2(30., 30.), Sense::click_and_drag());
    let mut v = ui.data(|d| d.get_temp::<f32>(response.id)).unwrap_or(value);
    if response.dragged() {
        let delta = response.drag_delta();
        v = (v + (delta.x - delta.y) * 0.01 * sensitivity).clamp(-1., 1.);
        ui.data_mut(|d| d.insert_temp(response.id, v));
    }
    if response.double_clicked() {
        v = 0.;
    }
    let c = r.center();
    let angle = v * 2.35 - std::f32::consts::FRAC_PI_2;
    ui.painter().circle_filled(c, 13., t.raised);
    ui.painter()
        .line_segment([c, c + Vec2::angled(angle) * 11.], (2., t.accent));
    response.clone().on_hover_text(format!("{v:.2}"));
    if response.drag_stopped() || response.double_clicked() {
        ui.data_mut(|d| d.remove::<f32>(response.id));
        return (v != value).then_some(v);
    }
    None
}

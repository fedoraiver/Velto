//! Naturals meet under the center of each accidental. The note grid keeps
//! one equal-height row per semitone, even at the exposed ends of the keys.
use super::{Theme, Timeline};
use crate::theme::KeyStyle;
use egui::*;

pub(super) fn black(midi: u8) -> bool {
    matches!(midi % 12, 1 | 3 | 6 | 8 | 10)
}

fn bounds(t: &Timeline) -> Rect {
    Rect::from_min_max(pos2(t.view.left(), t.body.top()), t.body.left_bottom())
}

pub(super) fn rect(t: &Timeline, midi: u8) -> Rect {
    let y = t.y(127 - usize::from(midi));
    let mut r = Rect::from_min_size(pos2(t.view.left(), y), vec2(bounds(t).width(), t.row));
    if black(midi) {
        r.max.x = r.left() + r.width() * f32::from(t.style.piano_keys.black_percent) / 100.;
    } else {
        if midi < 127 && black(midi + 1) {
            r.min.y -= t.row * 0.5;
        }
        if midi > 0 && black(midi - 1) {
            r.max.y += t.row * 0.5;
        }
    }
    r
}

fn radius(t: &Timeline, r: Rect) -> u8 {
    t.style
        .piano_keys
        .radius
        .min((r.height().min(r.width()) * 0.5) as u8)
}

fn contains(r: Rect, radius: u8, pos: Pos2) -> bool {
    let radius = f32::from(radius);
    r.contains(pos) && r.shrink(radius).distance_sq_to_pos(pos) <= radius * radius
}

pub(super) fn hit(t: &Timeline, pos: Pos2) -> Option<u8> {
    if !bounds(t).contains(pos) || pos.x >= t.body.left() || pos.y >= t.body.bottom() {
        return None;
    }
    let row = t.row_at(pos.y);
    if row > 127 {
        return None;
    }
    // Test in reverse paint order, including white keys peeking out past
    // the short end and rounded corners of a black key.
    let midi = 127 - row as u8;
    let nearby = midi.saturating_sub(1)..=(midi + 1).min(127);
    [true, false].into_iter().find_map(|accidental| {
        nearby.clone().rev().find(|&key| {
            let r = rect(t, key);
            black(key) == accidental && contains(r, radius(t, r), pos)
        })
    })
}

pub(super) fn select_pitch(response: &Response, midi: u8) -> bool {
    crate::mouse::dispatch_at(response, crate::mouse::Target::PianoKey, midi)
}

pub(super) fn draw(t: &Timeline, theme: &Theme) {
    let p = t.p.with_clip_rect(bounds(t));
    let hover = t.hover.and_then(|pos| hit(t, pos));
    let pressed = t.press.and_then(|origin| hit(t, origin)).and_then(|_| {
        t.response
            .interact_pointer_pos()
            .and_then(|pos| hit(t, pos))
    });
    for accidental in [false, true] {
        for midi in 0..=127 {
            if black(midi) == accidental && rect(t, midi).intersects(p.clip_rect()) {
                paint(
                    &p,
                    t,
                    theme,
                    midi,
                    hover == Some(midi),
                    pressed == Some(midi),
                );
            }
        }
    }
}

fn paint(p: &Painter, t: &Timeline, theme: &Theme, midi: u8, hover: bool, pressed: bool) {
    let keys = t.style.piano_keys;
    let r = rect(t, midi);
    let radius = radius(t, r);
    let base = if black(midi) { keys.black } else { keys.white };
    let active = keys.pressed.unwrap_or_else(|| theme.feedback());
    let fill = if pressed {
        active
    } else if hover {
        base.lerp_to_gamma(active, 0.42)
    } else {
        base
    };
    let ink = if u16::from(fill.r()) * 3 + u16::from(fill.g()) * 6 + u16::from(fill.b()) > 1450 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    let edge = match keys.style {
        KeyStyle::Realistic => 0.36,
        KeyStyle::Flat => 0.24,
        KeyStyle::Minimal => 0.10,
    };
    p.rect(
        r,
        radius,
        fill,
        (1., fill.lerp_to_gamma(ink, edge)),
        StrokeKind::Inside,
    );
    if keys.style == KeyStyle::Realistic && !pressed {
        let inset = f32::from(radius).max(2.);
        let span = r.left() + inset..=r.right() - inset;
        p.hline(
            span.clone(),
            r.top() + 1.5,
            (1., Color32::from_white_alpha(52)),
        );
        p.hline(span, r.bottom() - 1.5, (1., Color32::from_black_alpha(47)));
        p.vline(
            r.right() - 2.,
            r.top() + inset..=r.bottom() - inset,
            (2., Color32::from_black_alpha(36)),
        );
    }
    let root = midi.is_multiple_of(12);
    if root || (!black(midi) && t.row >= 12.) {
        let name = velto_protocol::keyboard::mapping::note_name(midi);
        let y = t.y(127 - usize::from(midi)) + t.row * 0.5;
        p.with_clip_rect(r).text(
            pos2(r.right() - 5., y),
            Align2::RIGHT_CENTER,
            name,
            FontId::proportional(t.row.clamp(9., 11.)),
            ink.gamma_multiply(if root { 0.94 } else { 0.67 }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::{Geometry, View};

    #[test]
    fn piano_keys_share_semitone_centers_and_expose_white_tips() {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 2700.))),
            ..Default::default()
        };
        let _ = Context::default().run_ui(input, |ui| {
            let mut theme = Theme::default();
            theme.canvas.piano_keys.width = 100.;
            let t = View::default()
                .open(
                    ui,
                    Geometry {
                        header: vec2(100., 22.),
                        row: 20.,
                        rows: 128,
                        footer: 0.,
                        keep_center: true,
                        length: 4.,
                        bar: 4,
                    },
                    1,
                    0.25,
                    Default::default(),
                    &theme,
                )
                .unwrap();
            for midi in 0..=127 {
                let key = rect(&t, midi);
                let center = pos2(key.left() + 10., t.y(127 - midi as usize) + 10.);
                assert_eq!(hit(&t, center), Some(midi));
                if [1, 3, 6, 8, 10].contains(&(midi % 12)) {
                    assert_eq!(key.width(), 60.);
                    assert_eq!(rect(&t, midi + 1).bottom(), center.y);
                    assert_eq!(rect(&t, midi - 1).top(), center.y);
                    assert_eq!(hit(&t, center + vec2(70., 4.)), Some(midi - 1));
                    assert_eq!(hit(&t, center + vec2(70., -4.)), Some(midi + 1));
                    assert_eq!(hit(&t, key.right_top() + vec2(-0.1, 0.1)), Some(midi + 1));
                } else {
                    assert_eq!(key.width(), 100.);
                    if matches!(midi % 12, 4 | 11) {
                        assert_eq!(key.top(), rect(&t, midi + 1).bottom());
                    }
                }
            }
            assert_eq!(hit(&t, t.body.center()), None);
            assert_eq!(hit(&t, t.view.left_bottom()), None);
        });
    }

    #[test]
    fn piano_keys_preferences_default_clamp_and_round_trip() {
        use crate::theme::Appearance;
        let a: Appearance = serde_json::from_str(r#"{"canvas":{}}"#).unwrap();
        assert_eq!(a.canvas.piano_keys, Default::default());
        let mut a: Appearance = serde_json::from_str(
            r#"{"canvas":{"piano_keys":{
            "width":260, "black_percent":5, "style":"flat", "radius":35
        }}}"#,
        )
        .unwrap();
        a.normalize();
        let keys = a.canvas.piano_keys;
        assert_eq!(keys.style, KeyStyle::Flat);
        assert_eq!((keys.width, keys.black_percent, keys.radius), (160., 35, 8));
        assert_eq!(
            serde_json::from_str::<Appearance>(&serde_json::to_string(&a).unwrap()).unwrap(),
            a
        );
    }
}

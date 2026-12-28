//! Adjacent visible naturals meet halfway between their row centers.
//! The exposed tips remain part of the natural, even after folding rows.
use super::{Rows, Theme, Timeline, key_map};
use crate::theme::KeyStyle;
use egui::*;

pub(super) fn black(midi: u8) -> bool {
    matches!(midi % 12, 1 | 3 | 6 | 8 | 10)
}

fn bounds(t: &Timeline) -> Rect {
    Rect::from_min_max(pos2(t.view.left(), t.body.top()), t.body.left_bottom())
}

pub(super) fn rect(t: &Timeline, midi: u8) -> Rect {
    key_rect(
        &t.pitches.rows,
        midi,
        pos2(t.view.left(), t.y(0)),
        bounds(t).width(),
        t.row,
        t.style.piano_keys.black_percent,
    )
}

fn key_rect(
    rows: &Rows,
    midi: u8,
    origin: Pos2,
    width: f32,
    height: f32,
    black_percent: u8,
) -> Rect {
    if !rows.visible(midi) {
        return Rect::NOTHING;
    }
    let row = rows.row(midi);
    let mut r = Rect::from_min_size(origin + vec2(0., row as f32 * height), vec2(width, height));
    if black(midi) {
        r.max.x = r.left() + r.width() * f32::from(black_percent) / 100.;
    } else {
        let [above, below] = rows.neighboring_naturals(midi);
        let boundary = |other| origin.y + (row + rows.row(other) + 1) as f32 * height * 0.5;
        r.min.y = above.map_or(origin.y, boundary);
        r.max.y = below.map_or(origin.y + rows.len() as f32 * height, boundary);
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
    let rows = &t.pitches.rows;
    if row >= rows.len() {
        return None;
    }
    let midi = rows.midi(row);
    let covers = |&key: &u8| {
        let r = rect(t, key);
        contains(r, radius(t, r), pos)
    };
    if covers(&midi) {
        return Some(midi);
    }
    // Folded rows can place multiple accidentals between two naturals.
    rows.neighboring_naturals(midi)
        .into_iter()
        .flatten()
        .find(covers)
}

pub(super) fn select_pitch(response: &Response, midi: u8) -> bool {
    crate::mouse::dispatch_at(response, crate::mouse::Target::PianoKey, midi)
}

pub(super) fn draw(t: &Timeline, theme: &Theme) {
    let p = t.p.with_clip_rect(bounds(t));
    let hover = t.hover.and_then(|pos| hit(t, pos));
    if let Some(midi) = hover {
        let mapped = key_map::lookup(t.pitches.track, midi);
        let name = t.pitches.scale.name(midi, mapped.name);
        let mut tip = format!("{name} · MIDI {midi}");
        if let Some(comment) = mapped.comment.filter(|s| !s.is_empty()) {
            tip.push('\n');
            tip.push_str(comment);
        }
        t.response.clone().on_hover_text(tip);
    }
    let pressed = t.press.and_then(|origin| hit(t, origin)).and_then(|_| {
        t.response
            .interact_pointer_pos()
            .and_then(|pos| hit(t, pos))
    });
    for accidental in [false, true] {
        for midi in (0..=127).filter(|&midi| t.pitches.rows.visible(midi)) {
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
    let mapped = key_map::lookup(t.pitches.track, midi);
    let base = mapped
        .color
        .unwrap_or(if black(midi) { keys.black } else { keys.white });
    let dim = t.pitches.dim(midi);
    let base = if dim {
        base.lerp_to_gamma(theme.bg, 0.55)
    } else {
        base
    };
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
    let root = t.pitches.scale.root(midi);
    if t.pitches.scale.show_label(midi) {
        let name = t.pitches.scale.name(midi, mapped.name);
        let y = t.y(t.pitches.rows.row(midi));
        let row = Rect::from_min_size(pos2(r.left(), y), vec2(r.width(), t.row));
        p.with_clip_rect(row).text(
            pos2(r.right() - 3., y + t.row * 0.5),
            Align2::RIGHT_CENTER,
            name,
            FontId::proportional(t.row.clamp(9., 11.)),
            ink.gamma_multiply(if dim {
                0.46
            } else if root {
                0.94
            } else {
                0.67
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arrangement::{Geometry, View};

    #[test]
    fn folded_key_geometry_keeps_raised_accidentals_over_the_visible_naturals() {
        let rows = Rows::new((1 << 60) | (1 << 61) | (1 << 63) | (1 << 64));
        let key = |midi| key_rect(&rows, midi, Pos2::ZERO, 100., 20., 60);
        assert_eq!(key(62), Rect::NOTHING);
        assert_eq!(key(64).bottom(), key(60).top());
        assert_eq!(key(64).bottom(), 40.);
        assert_eq!(key(63).center().y, 30.);
        assert_eq!(key(61).center().y, 50.);
        assert!(!contains(key(63), 2, pos2(85., 30.)));
        assert!(contains(key(64), 2, pos2(85., 30.)));
        assert!(contains(key(60), 2, pos2(85., 50.)));
    }

    #[test]
    fn piano_keys_share_semitone_centers_and_expose_white_tips() {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 2700.))),
            ..Default::default()
        };
        let mut output = Context::default().run_ui(input, |ui| {
            let mut theme = Theme::default();
            theme.canvas.piano_keys.width = 100.;
            let timeline = View::default()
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
            let (doc, status) = crate::arrangement::tests::document();
            let (track, _) = crate::arrangement::selected(&doc, &status).unwrap();
            let scale = super::super::PianoScale::default();
            let t = Timeline {
                timeline,
                pitches: super::super::Pitches::new(&scale, track),
            };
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
        output.textures_delta.clear();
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

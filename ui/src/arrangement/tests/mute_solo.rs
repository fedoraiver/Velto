//! Inspect the clipped shapes from the native arrangement without a device or engine.
use super::*;

const MUTE: Color32 = Color32::from_rgb(0xff, 0x72, 0x7c);
const SOLO: Color32 = Color32::from_rgb(0xff, 0xda, 0x54);
const MUTE_HEADER: Color32 = Color32::from_rgb(0x5c, 0x2c, 0x37);
const MUTE_LANE: Color32 = Color32::from_rgb(0x39, 0x1e, 0x27);
const SOLO_HEADER: Color32 = Color32::from_rgb(0x61, 0x4b, 0x1e);
const SOLO_LANE: Color32 = Color32::from_rgb(0x39, 0x2e, 0x16);

fn fills(h: &Harness, color: Color32) -> Vec<Rect> {
    h.rectangles
        .iter()
        .filter_map(|&(rect, fill)| (fill == color).then_some(rect))
        .collect()
}

fn unique_fill(h: &Harness, color: Color32) -> Rect {
    let matches = fills(h, color);
    assert_eq!(matches.len(), 1, "Expected one {color:?} fill");
    matches[0]
}

#[test]
fn rows_keep_track_stripes_grid_and_an_independent_selection_outline() {
    let mut h = Harness::new(false);
    let focus = Color32::from_rgb(90, 230, 253);
    h.theme.semantic.focus = Some(focus);
    h.theme.semantic.selected = Some(Color32::GREEN);
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    tracks[0].mute = true;
    tracks[1].solo = true;
    let stripe = track_color(&tracks[0]);
    assert_eq!(h.frame(vec![]), None);
    for (label, button, head, body) in [
        ("M", MUTE, MUTE_HEADER, MUTE_LANE),
        ("S", SOLO, SOLO_HEADER, SOLO_LANE),
    ] {
        let button = unique_fill(&h, button);
        let head = unique_fill(&h, head);
        let body = unique_fill(&h, body);
        assert!(head.contains_rect(button));
        assert_eq!(head.right(), body.left());
        assert_eq!(head.top(), body.top());
        assert!(fills(&h, stripe).iter().any(|r| head.contains_rect(*r)));
        assert!(h.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text() == label && button.contains(t.pos)
                && t.fallback_color == Color32::from_rgb(0x1c, 0x17, 0x1b))));
        let background = h
            .shapes
            .iter()
            .position(|s| {
                matches!(&s.shape, Shape::Rect(r)
            if r.rect == body && r.fill != Color32::TRANSPARENT)
            })
            .unwrap();
        assert!(h.shapes[background + 1..].iter().any(|s| matches!(&s.shape,
            Shape::LineSegment { points: [a, b], .. }
                if a.x == b.x && a.x > body.left() && a.x < body.right()
                    && a.y <= body.top() && b.y >= body.bottom())));
    }
    let selected = unique_fill(&h, MUTE_HEADER).union(unique_fill(&h, MUTE_LANE));
    assert!(h.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r)
        if r.rect == selected && r.fill == Color32::TRANSPARENT
            && r.stroke.color == focus && r.stroke.width >= 1.5)));
    h.status.track = Some("other".into());
    h.status.clip = None;
    h.frame(vec![]);
    assert_eq!(
        selected,
        unique_fill(&h, MUTE_HEADER).union(unique_fill(&h, MUTE_LANE))
    );
    assert!(!h.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r)
        if r.rect == selected && r.stroke.color == focus)));
    let other = unique_fill(&h, SOLO_HEADER).union(unique_fill(&h, SOLO_LANE));
    assert!(h.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r)
        if r.rect == other && r.stroke.color == focus)));
}

#[test]
fn multiple_solos_dim_only_excluded_clips_and_respect_group_inputs() {
    let mut h = Harness::new(false);
    h.status = Status::default();
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    tracks[1].solo = true;
    let mut third = tracks[1].clone();
    third.id = "lead".into();
    tracks.push(third);
    let clip = h.point(6., 53.);
    let dim = h.theme.bg.lerp_to_gamma(h.theme.muted, 0.09);
    h.frame(vec![]);
    for color in [SOLO, SOLO_HEADER, SOLO_LANE] {
        assert_eq!(fills(&h, color).len(), 2);
    }
    for color in [MUTE, MUTE_HEADER, MUTE_LANE] {
        assert!(fills(&h, color).is_empty());
    }
    assert!(fills(&h, dim).iter().any(|r| r.contains(clip)));
    let track = &mut h.doc.project.as_mut().unwrap().tracks[0];
    track.output = Some("other".into());
    let ink = track_color(track).lerp_to_gamma(h.theme.text, 0.10);
    h.doc.revision += 1;
    h.frame(vec![]);
    assert!(!fills(&h, dim).iter().any(|r| r.contains(clip)));
    assert!(
        fills(&h, h.theme.bg.lerp_to_gamma(ink, 0.17))
            .iter()
            .any(|r| r.contains(clip))
    );
    assert_eq!(fills(&h, SOLO).len(), 2);
    assert!(fills(&h, MUTE).is_empty());
}

#[test]
fn switching_and_clearing_follow_the_revisioned_snapshot() {
    let mut h = Harness::new(false);
    h.doc.project.as_mut().unwrap().tracks[0].mute = true;
    for (on, off, key, value) in [(MUTE, SOLO, "solo", true), (SOLO, MUTE, "solo", false)] {
        h.frame(vec![]);
        assert_eq!(fills(&h, on).len(), 1);
        assert!(fills(&h, off).is_empty());
        let pos = h.labels.iter().find(|(s, _)| s == "S").unwrap().1;
        assert_eq!(h.button(pos, true), None);
        assert_eq!(
            h.button(pos, false),
            Some(json!({
                "op":"set_parameter", "address":format!("track:keys:{key}"),
                "value":value, "revision":h.doc.revision
            }))
        );
        assert_eq!(fills(&h, on).len(), 1);
        let track = &mut h.doc.project.as_mut().unwrap().tracks[0];
        track.solo = value;
        track.mute = false;
        h.doc.revision += 1;
    }
    h.frame(vec![]);
    for color in [MUTE, MUTE_HEADER, MUTE_LANE, SOLO, SOLO_HEADER, SOLO_LANE] {
        assert!(fills(&h, color).is_empty());
    }
}

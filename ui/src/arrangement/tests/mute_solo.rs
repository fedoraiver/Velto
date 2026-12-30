//! Inspect the clipped shapes from the native arrangement without a device or engine.
use super::*;

const MUTE: Color32 = Color32::from_rgb(0xff, 0x72, 0x7c);
const SOLO: Color32 = Color32::from_rgb(0xff, 0xda, 0x54);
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
    let backgrounds = |h: &Harness| {
        h.rectangles
            .iter()
            .copied()
            .filter(|(r, _)| r.width() > 100.)
            .collect::<Vec<_>>()
    };
    let outline = |h: &Harness| {
        h.shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Rect(r)
                    if r.stroke.color == focus
                        && r.stroke.width >= 1.5
                        && r.rect.width() > 400.
                        && r.fill == Color32::TRANSPARENT =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .unwrap()
    };
    // Compare the same tracks with both buttons off. Keep clip dimming out of
    // this comparison because audibility is independent of the button color.
    h.doc.project.as_mut().unwrap().tracks[0].clips.clear();
    h.status.clip = None;
    h.frame(vec![]);
    let original = backgrounds(&h);
    let selected = outline(&h);
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    tracks[0].mute = true;
    tracks[1].solo = true;
    let stripe = track_color(&tracks[0]);
    h.doc.revision += 1;
    assert_eq!(h.frame(vec![]), None);
    assert_eq!(backgrounds(&h), original);
    assert_eq!(outline(&h), selected);
    for (label, color) in [("M", MUTE), ("S", SOLO)] {
        let button = unique_fill(&h, color);
        assert!(button.width() < 50.);
        assert!(
            fills(&h, stripe)
                .iter()
                .any(|r| r.y_range().contains(button.center().y))
        );
        assert!(h.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
            if t.galley.text() == label && button.contains(t.pos)
                && t.fallback_color == Color32::from_rgb(0x1c, 0x17, 0x1b))));
    }
    assert!(h.shapes.iter().any(|s| matches!(&s.shape,
        Shape::LineSegment { points: [a, b], .. }
            if a.x == b.x && a.x > selected.center().x && a.x < selected.right()
                && a.y <= selected.top() && b.y >= selected.bottom())));
    h.status.track = Some("other".into());
    h.frame(vec![]);
    let other = outline(&h);
    assert!(other.contains_rect(unique_fill(&h, SOLO)));
    assert!(!other.intersects(unique_fill(&h, MUTE)));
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
    assert_eq!(fills(&h, SOLO).len(), 2);
    assert!(fills(&h, MUTE).is_empty());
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
    for color in [MUTE, SOLO] {
        assert!(fills(&h, color).is_empty());
    }
}

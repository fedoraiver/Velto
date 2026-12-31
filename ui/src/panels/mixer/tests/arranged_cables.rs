//! Exercise the actual toolbar, world transform, painted curve and route menu
//! together. No editor or engine connection is required.
use super::*;

/// Read a point on a main cable from the painted shapes. An endpoint chord
/// or a hardcoded screen position would miss regressions in the transform.
fn point_on_curve(output: &FullOutput) -> Pos2 {
    output
        .shapes
        .iter()
        .filter_map(|clipped| {
            let Shape::Path(path) = &clipped.shape else {
                return None;
            };
            let points = &path.points;
            if path.closed || points.len() < 6 {
                return None;
            }
            let start = points[0];
            let end = *points.last()?;
            let span = end - start;
            if span.x < 28. || span.y.abs() < 30. {
                return None;
            }
            let point = points
                .iter()
                .copied()
                .filter(|p| {
                    p.distance(start) > 15.
                        && p.distance(end) > 15.
                        && clipped.clip_rect.contains(*p)
                })
                .max_by(|a, b| {
                    let distance = |p: Pos2| (p - start).dot(span.rot90()).abs();
                    distance(*a).total_cmp(&distance(*b))
                })?;
            Some((span.length(), point))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .expect("No curved output on the arranged canvas")
        .1
}

#[test]
fn arranged_cable_click_after_zoom_opens_one_route_and_submits_once() {
    for animate in [false, true] {
        let mut h = Harness::new(vec2(1360., 940.));
        h.theme.interface_animations = animate;
        let document = serde_json::to_value(&h.doc).unwrap();
        assert_eq!(h.click(h.label("Auto arrange")), None);
        let saved = h.board();
        for _ in 0..24 {
            assert_eq!(h.frame(vec![]).1, None);
        }
        let before = h.canvas().camera.zoom;
        zoom::queue(&h.ctx, "mixer", zoom::Command::Out);
        for _ in 0..24 {
            assert_eq!(h.frame(vec![]).1, None);
        }
        assert!(h.canvas().camera.zoom < before);
        let at = point_on_curve(&h.frame(vec![]).0);
        assert_eq!(h.click(at), None);
        assert!(Popup::is_any_open(&h.ctx));
        for _ in 0..4 {
            assert_eq!(h.frame(vec![]).1, None);
        }
        let out = h.frame(vec![]).0;
        let main = |source: &str| {
            locate(&out, |s, _| s == format!("Main output · {source} → Master")).is_some()
        };
        let (source, target, name) = match (main("keys"), main("other")) {
            (true, false) => ("keys", "other", "Bus · other"),
            (false, true) => ("other", "keys", "Keys · keys"),
            pair => panic!("Expected one main output at {at:?}, found {pair:?}"),
        };
        assert_eq!(
            h.click(h.label(name)),
            Some(json!({
                "op":"edit_track", "action":"update", "track":source,
                "output":target, "revision":h.doc.revision,
            }))
        );
        assert_eq!(h.frame(vec![]).1, None);
        assert_eq!(h.board(), saved);
        assert_eq!(serde_json::to_value(&h.doc).unwrap(), document);
    }
}

#[test]
fn hundred_channels_remain_editable_after_arrange_and_fit_is_explicit() {
    let mut h = Harness::new(vec2(1340., 840.));
    h.theme.interface_animations = false;
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    let template = tracks[1].clone();
    for i in 2..100 {
        tracks.push(Track {
            id: format!("track_{i}"),
            name: format!("Channel {i}"),
            ..template.clone()
        });
    }
    let document = serde_json::to_value(&h.doc).unwrap();
    let arrange = h.label("Auto arrange");
    let original = h.board();
    assert_eq!(h.click(arrange), None);
    let arranged = h.board();
    let scale = h.canvas().camera.zoom;
    assert!((0.9..=1.).contains(&scale));
    h.label("Sends and inserts");
    let start = arranged.0["keys"].at;
    assert!(arranged.0.values().any(|node| node.at.y > start.y));
    assert!(arranged.0["other"].at.x > start.x);
    assert_eq!(h.click(arrange), None);
    assert_eq!(h.board(), arranged);
    assert_eq!(h.click(h.label("Fit all")), None);
    assert!(h.canvas().camera.zoom < scale);
    assert_eq!(h.board(), arranged);
    assert_eq!(h.click(h.label("Single row")), None);
    assert_eq!(h.board(), original);
    assert_eq!(serde_json::to_value(&h.doc).unwrap(), document);
}

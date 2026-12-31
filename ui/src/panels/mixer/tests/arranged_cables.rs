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

fn synthetic_board(size: Vec2, inputs: usize, buses: usize, sends: usize, folded: bool) -> Harness {
    use velto_protocol::routing::{SendRoute, Tap};

    let mut h = Harness::new(size);
    h.theme.interface_animations = false;
    h.theme.strip = 120.;
    let project = h.doc.project.as_mut().unwrap();
    let template = project.tracks[1].clone();
    let id = |i: usize| format!("channel_{i}");
    project.tracks = (0..inputs + buses)
        .map(|i| {
            let mut t = Track {
                id: id(i),
                name: format!("Channel {i}"),
                ..template.clone()
            };
            if buses > 0 && i < inputs {
                t.output = Some(id(inputs + i % buses));
                for j in 0..sends {
                    let bus = id(inputs + (i + j + 1) % buses);
                    t.sends.push(SendRoute {
                        id: format!("send_{j}"),
                        tap: Tap::Post,
                        target: if j % 3 == 0 {
                            format!("{bus}:key")
                        } else {
                            bus
                        },
                        gain_db: -6.,
                    });
                }
            } else if i >= inputs {
                if sends > 0 {
                    t.inserts.push(Insert {
                        id: "key".into(),
                        latency_frames: 0,
                        device: None,
                    });
                }
                if i < inputs + buses / 2 {
                    t.output = Some(id(i + buses / 2));
                }
            }
            t
        })
        .collect();
    let board = h.layouts.get_mut().entry(project.id.clone()).or_default();
    board.sync(project);
    if folded {
        for i in 0..inputs {
            board.0.get_mut(&id(i)).unwrap().folded = i % 4 != 0;
        }
    }
    h
}

#[test]
fn auto_arrange_uses_the_same_world_positions_in_wide_and_tall_views() {
    for (count, buses) in [(5, 0), (24, 4)] {
        let run = |size| {
            let h = synthetic_board(size, count, buses, 0, false);
            let row = h.board();
            assert_eq!(h.click(h.label("Auto arrange")), None);
            let arranged = h.board();
            assert!(arranged.0.values().any(|node| node.at.y > 0.));
            assert_eq!(h.click(h.label("Fit all")), None);
            assert_eq!(h.board(), arranged);
            assert_eq!(h.click(h.label("Single row")), None);
            assert_eq!(h.board(), row);
            arranged
        };
        assert_eq!(run(vec2(2600., 480.)), run(vec2(1220., 1800.)));
    }
}

// Time through the first completed release frame, including cable geometry,
// controls and painting. The press and release are consecutive synthetic
// events with no wait or animation. No wall-clock limit is portable across CI.
#[test]
fn auto_arrange_click_to_first_layout_ms() {
    use std::time::Instant;

    for (name, inputs, buses, sends, folded) in [
        ("five-direct", 5, 0, 0, false),
        ("dozens", 36, 0, 0, false),
        ("hundreds", 128, 0, 0, false),
        ("nested-buses", 72, 6, 0, false),
        ("dense-sends-and-keys", 48, 8, 7, false),
        ("mixed-folds", 96, 6, 0, true),
    ] {
        let h = synthetic_board(vec2(1440., 800.), inputs, buses, sends, folded);
        let at = h.label("Auto arrange");
        let original = h.board();
        let document = serde_json::to_value(&h.doc).unwrap();
        let pressed = Instant::now();
        h.button(at, PointerButton::Primary, true);
        let clicked = Instant::now();
        h.button(at, PointerButton::Primary, false);
        let first_frame = Instant::now();
        let arranged = h.board();
        assert_ne!(arranged, original, "{name}");
        assert!(arranged.0.values().any(|node| node.at.y > 0.));
        for (id, node) in &arranged.0 {
            assert_eq!(node.folded, original.0[id].folded);
        }
        // Compare the first frame with the same controls and cached routes.
        let idle = Instant::now();
        assert_eq!(h.frame(vec![]).1, None);
        let idle_ms = idle.elapsed().as_secs_f64() * 1_000.;
        assert_eq!(arranged, h.board());
        assert_eq!(serde_json::to_value(&h.doc).unwrap(), document);
        eprintln!(
            "{name} tracks={} sends={} click_to_first_layout_ms={:.3} press_to_frame_ms={:.3} next_frame_ms={idle_ms:.3}",
            inputs + buses,
            inputs * sends,
            (first_frame - clicked).as_secs_f64() * 1_000.,
            (first_frame - pressed).as_secs_f64() * 1_000.,
        );
    }
}

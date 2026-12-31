use super::*;
use paths::{Lanes, Path, Router};
use std::sync::Arc;

fn assert_detour(cards: &HashMap<String, Rect>, start: Pos2, end: Pos2, path: &Path) {
    let p = &path.points;
    assert_eq!(p.first(), Some(&start));
    assert_eq!(p.last(), Some(&end));
    assert!(p[1].x > start.x && p[p.len() - 2].x < end.x);
    assert!(p.windows(2).any(|s| s[0].x != s[1].x && s[0].y != s[1].y));
    for pair in p.windows(2) {
        let steps = pair[0].distance(pair[1]).ceil() as usize;
        for i in 0..steps {
            let at = pair[0].lerp(pair[1], i as f32 / steps as f32);
            for card in cards.values() {
                assert!(!card.shrink(0.1).contains(at), "{at:?} in {card:?}");
            }
        }
    }
}

#[test]
fn paths_avoid_cards_in_both_directions_and_clip_long_spans_before_dashing() {
    let cards = rects();
    let mut router = Router::new(&cards);
    let mut lanes = Lanes::default();
    for (from, to) in [("a", MASTER), (MASTER, "a"), ("fx", "bus")] {
        let start = cards[from].right_center();
        let end = cards[to].left_center();
        let path = router.route(start, end, lanes.next(start, end));
        assert_detour(&cards, start, end, &path);
    }
    let clip = Rect::from_min_max(Pos2::ZERO, pos2(900., 400.));
    let path = Path::new(vec![pos2(-100_000., 100.), pos2(100_000., 100.)]);
    let [a, b] = path.visible(clip).next().unwrap();
    assert!(a.distance(pos2(0., 100.)) < 0.01 && b.distance(pos2(900., 100.)) < 0.01);
    let diagonal = Path::new(vec![pos2(-100., 20.), pos2(1100., 620.)]);
    let [a, b] = diagonal.visible(clip).next().unwrap();
    assert!(a.distance(pos2(0., 70.)) < 0.01 && b.distance(pos2(660., 400.)) < 0.01);
}

#[test]
fn crowded_alternating_barriers_keep_smooth_bends_outside_every_card() {
    let rect = |x, y, w, h| Rect::from_min_size(pos2(x, y), vec2(w, h));
    let cards = HashMap::from([
        ("a".into(), rect(0., 50., 100., 100.)),
        ("b".into(), rect(620., 50., 100., 100.)),
        ("upper".into(), rect(60., -80., 60., 80.)),
        ("lower".into(), rect(600., 200., 60., 40.)),
        ("first".into(), rect(150., -100., 100., 235.)),
        ("second".into(), rect(400., 65., 100., 275.)),
    ]);
    let a = cards["a"].right_center();
    let b = cards["b"].left_center();
    let path = Router::new(&cards).route(a, b, Lanes::default().next(a, b));
    assert_detour(&cards, a, b, &path);
    assert!(path.bounds.top() < 65. && path.bounds.bottom() > 135.);
}

#[test]
fn direct_and_reverse_parallel_cables_separate_at_max_sends() {
    let mut cards = rects();
    cards.retain(|id, _| matches!(id.as_str(), "a" | "bus"));
    let mut router = Router::new(&cards);
    let mut lanes = Lanes::default();
    for (from, to) in [("a", "bus"), ("bus", "a")] {
        let a = cards[from].right_center();
        let b = cards[to].left_center();
        let paths: Vec<_> = (0..MAX_SENDS)
            .map(|_| router.route(a, b, lanes.next(a, b)))
            .collect();
        for (i, path) in paths.iter().enumerate() {
            if i > 0 || a.x > b.x {
                assert_detour(&cards, a, b, path);
            }
            for (j, other) in paths[..i].iter().enumerate() {
                assert!(
                    path.points.iter().any(|&p| other.distance_sq(p) > 36.),
                    "{from} to {to}: lanes {i} and {j}"
                );
            }
        }
    }
}

#[test]
fn every_send_in_a_full_bank_is_pickable_and_keeps_its_lane_on_pickup() {
    let mut doc = document();
    doc.project.as_mut().unwrap().tracks[0].sends = (0..MAX_SENDS)
        .map(|i| SendRoute {
            id: format!("send{i}"),
            tap: Tap::Post,
            gain_db: -3.,
            target: "fx".into(),
        })
        .collect();
    let lines = cables(doc.project.as_ref().unwrap(), None);
    Context::default()
        .run_ui(RawInput::default(), |ui| {
            let status = Status::default();
            let view = View::new(ui, &doc, &status, false, Surface::Mixer);
            let card = |x| Rect::from_min_size(pos2(x, 220.), vec2(150., 110.));
            for (x, y) in [(100., 490.), (490., 100.)] {
                let cards = HashMap::from([("a".into(), card(x)), ("fx".into(), card(y))]);
                let board = Board::new(ui, &view, &cards, &lines, TSTransform::IDENTITY, false);
                for (i, cable) in lines.iter().enumerate().skip(1).take(MAX_SENDS) {
                    let points = &board.paths[i].points;
                    assert!(
                        points.windows(2).any(|p| {
                            hit::nearest(&board, &lines, p[0].lerp(p[1], 0.5)) == Some(i)
                        }),
                        "{x} to {y}: {:?}",
                        cable.line
                    );
                    let preview =
                        board.preview(&lines, &cable.line, points[0], *points.last().unwrap());
                    assert_eq!(&preview.points, points);
                }
            }
        })
        .textures_delta
        .clear();
}

#[test]
fn zoom_preserves_screen_tolerance_and_blank_bends_do_not_capture_the_canvas() {
    for scale in [0.75, 1., 1.45] {
        let mut canvas = Canvas::new();
        canvas.transform = TSTransform {
            scaling: scale,
            translation: vec2(12., 16.),
        };
        canvas.idle(vec![]);
        // The original cubic at t=1/4, away from the straight chord.
        let start = ports::outlet(canvas.rects["a"], false);
        let delta = pos2(360., 283.) - start;
        let on = canvas.transform * (start + vec2(delta.x * 0.296875, delta.y * 0.15625));
        let near = on + vec2(-3., 3.);
        let blank = canvas.transform * pos2(244., 247.);
        let highlighted = |frame: &FullOutput| {
            frame.shapes.iter().any(|s| {
                matches!(&s.shape, Shape::Circle(c)
                    if c.center.distance(canvas.transform * start) < 0.01
                        && (c.radius - 9. * scale).abs() < 0.01)
            })
        };
        assert!(highlighted(&canvas.idle(vec![Event::PointerMoved(near)])));
        assert!(!highlighted(&canvas.idle(vec![Event::PointerMoved(blank)])));
        canvas.idle(pointer(blank, true));
        canvas.idle(vec![Event::PointerMoved(on)]);
        assert!(!DragAndDrop::has_any_payload(&canvas.ctx));
        canvas.idle(pointer(on, false));
        canvas.idle(pointer(blank, true));
        canvas.idle(pointer(blank, false));
        assert!(!Popup::is_any_open(&canvas.ctx));
        canvas.idle(pointer(near, true));
        canvas.idle(pointer(near, false));
        assert!(Popup::is_any_open(&canvas.ctx));
    }
}

#[test]
fn clicking_a_second_send_on_shared_sockets_edits_only_that_send() {
    let mut canvas = Canvas::new();
    canvas.doc.project.as_mut().unwrap().tracks[0]
        .sends
        .push(SendRoute {
            id: "second".into(),
            target: "fx".into(),
            tap: Tap::Post,
            gain_db: -3.,
        });
    canvas.idle(vec![]);
    let a = ports::outlet(canvas.rects["a"], false);
    let b = pos2(360., 283.);
    let at = a.lerp(b, 0.5) + vec2(a.y - b.y, b.x - a.x).normalized() * 13.;
    canvas.idle(pointer(at, true));
    canvas.idle(pointer(at, false));
    let tap = canvas.label("Post-fader");
    canvas.idle(pointer(tap, true));
    let (_, request) = canvas.frame(pointer(tap, false));
    assert_eq!(
        request,
        Some(json!({
            "op":"edit_routing","revision":17,"track":"a","kind":"send","id":"second",
            "action":"update","tap":"pre"
        }))
    );
}

#[test]
fn curve_drag_keeps_identity_and_only_confirms_a_legal_release_once() {
    let canvas = Canvas::new();
    let at = pos2(273., 202.);
    let blank = pos2(325., 440.);
    let target = pos2(360., 306.);
    canvas.drag(at, blank);
    canvas.idle(pointer(blank, false));
    let preview = canvas.drag(at, target);
    let drag = DragAndDrop::payload::<Drag>(&canvas.ctx).unwrap();
    assert_eq!(drag.line, Line::new("a", Outlet::Send("wet".into())));
    assert!(
        preview.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::Circle(c) if c.center == target && c.radius == 3.)
        })
    );
    assert!(
        preview.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::Circle(c) if (c.radius - 3. * 0.78).abs() < 0.01)
        })
    );
    let (_, request) = canvas.frame(pointer(target, false));
    assert_eq!(
        request,
        Some(json!({
            "op":"edit_routing","track":"a","id":"wet","kind":"send","revision":17,
            "action":"update","target":"fx:gate"
        }))
    );
    canvas.idle(vec![]);
    assert_eq!(canvas.doc.project.unwrap().tracks[0].sends[0].target, "fx");
}

#[test]
fn dragging_a_sidechain_keeps_dots_until_a_valid_send_is_chosen() {
    let mut canvas = Canvas::new();
    canvas.doc.project.as_mut().unwrap().tracks[0].sends[0].target = "fx:gate".into();
    canvas.idle(vec![]);
    let at = ports::outlet(canvas.rects["a"], false).lerp(pos2(360., 306.), 0.5);
    let dotted = |output: &FullOutput| {
        output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Circle(c) if (c.radius - 3. * 0.78).abs() < 0.01))
    };
    assert!(dotted(&canvas.drag(at, pos2(295., 425.))));
    let blocked = pos2(36., 87.);
    assert!(dotted(&canvas.idle(vec![Event::PointerMoved(blocked)])));
    canvas.idle(pointer(blocked, false));
    let send = pos2(360., 283.);
    let preview = canvas.drag(at, send);
    assert!(!dotted(&preview));
    assert!(
        preview.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::LineSegment { stroke, .. } if stroke.width == 3.)
        })
    );
    let (_, request) = canvas.frame(pointer(send, false));
    assert_eq!(request.unwrap()["target"], "fx");
}

#[test]
fn animated_and_folded_cables_follow_display_ports_but_drop_at_committed_ports() {
    let mut canvas = Canvas::new();
    let source = ports::outlet(canvas.rects["a"], true);
    let input = pos2(360., 283.);
    let mut moving = canvas.rects.clone();
    moving.insert("a".into(), canvas.rects["a"].translate(vec2(14., 50.)));
    moving.insert(
        "fx".into(),
        Rect::from_min_size(pos2(416., 266.), vec2(150., 54.)),
    );
    let shown = ports::outlet(moving["a"], true);
    let destination = pos2(416., ports::outlet(moving["fx"], true).y);
    canvas.animation = Some(moving);
    canvas.ctx.global_style_mut(|s| s.animation_time = 0.15);
    let connects = |frame: &FullOutput, from: Pos2, to: Pos2| {
        frame.shapes.iter().any(|s| {
            matches!(&s.shape, Shape::Path(p)
                if p.points.first() == Some(&from) && p.points.last() == Some(&to))
        })
    };
    let frame = canvas.drag(source, input);
    assert!(connects(&frame, shown, destination));
    let (release, request) = canvas.frame(pointer(input, false));
    assert_eq!(request.as_ref().unwrap()["output"], "fx");
    preview::dispatch(&canvas.ctx, request.as_ref()).unwrap();
    assert!(connects(&release, shown, destination));
    canvas.animation = None;
    canvas.ctx.global_style_mut(|s| s.animation_time = 0.);
    assert!(connects(&canvas.idle(vec![]), source, input));
    assert_eq!(canvas.doc.revision, 17);
}

#[test]
fn hundred_track_row_reuses_world_paths_across_zoom_and_animation() {
    let mut doc = document();
    let project = doc.project.as_mut().unwrap();
    let template = project.tracks[1].clone();
    let mut cards = HashMap::new();
    let card = |i: usize| Rect::from_min_size(pos2(i as f32 * 210., 20.), vec2(150., 90.));
    project.tracks = (0..128)
        .map(|i| {
            let mut track = template.clone();
            track.id = format!("strip{i}");
            cards.insert(track.id.clone(), card(i));
            track
        })
        .collect();
    cards.insert(MASTER.into(), card(project.tracks.len()));
    let lines = cables(project, None);
    let ctx = Context::default();
    ctx.run_ui(RawInput::default(), |ui| {
        let status = Status::default();
        let view = View::new(ui, &doc, &status, false, Surface::Mixer);
        let build = |rects: &HashMap<String, Rect>, scale, moving| {
            let t = TSTransform {
                scaling: scale,
                translation: vec2(15., 10.),
            };
            Board::new(ui, &view, rects, &lines, t, moving).paths
        };
        let paths = build(&cards, 1., false);
        assert_eq!(paths.len(), 128);
        assert!(paths.iter().all(|p| !p.points.is_empty()));
        let mut moved = cards.clone();
        moved.insert(MASTER.into(), card(128).translate(vec2(0., 70.)));
        let display = build(&moved, 1., true);
        assert_ne!(display[0].points.last(), paths[0].points.last());
        assert!(Arc::ptr_eq(&paths, &build(&cards, 0.4, false)));
        assert!(!Arc::ptr_eq(&paths, &build(&moved, 1., false)));
    })
    .textures_delta
    .clear();
}

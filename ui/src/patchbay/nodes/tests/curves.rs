use super::*;
use paths::{Lanes, Obstacles, Path, Router};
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
                let board =
                    Board::new(ui, &view, &cards, &lines, TSTransform::IDENTITY, Vec::new());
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
        let build = |rects: &HashMap<String, Rect>, scale| {
            let t = TSTransform {
                scaling: scale,
                translation: vec2(15., 10.),
            };
            Board::new(ui, &view, rects, &lines, t, Vec::new()).paths
        };
        let board = Board::new(ui, &view, &cards, &lines, TSTransform::IDENTITY, Vec::new());
        let paths = Arc::clone(&board.paths);
        assert_eq!(paths.len(), 128);
        assert!(paths.iter().all(|p| !p.points.is_empty()));
        let mut moved = cards.clone();
        moved.insert(MASTER.into(), card(128).translate(vec2(0., 70.)));
        let display = board.moving(&view, &moved, &lines).paths;
        assert_ne!(display[0].points.last(), paths[0].points.last());
        assert!(Arc::ptr_eq(&paths, &build(&cards, 0.4)));
        assert!(!Arc::ptr_eq(&paths, &build(&moved, 1.)));
    })
    .textures_delta
    .clear();
}

#[test]
fn finishing_a_layout_sample_preserves_every_lane_endpoint_and_pickable_segment() {
    let mut doc = document();
    let project = doc.project.as_mut().unwrap();
    let mut cards = rects();
    let source = project.tracks[0].clone();
    for i in 1..32 {
        let mut track = source.clone();
        track.id = format!("source_{i}");
        let offset = vec2(-210. * (i % 8) as f32, 160. * (i / 8) as f32);
        cards.insert(track.id.clone(), cards["a"].translate(offset));
        project.tracks.push(track);
    }
    let lines = cables(project, None);
    assert!(lines.len() > 48);
    let ctx = Context::default();
    ctx.run_ui(RawInput::default(), |ui| {
        let status = Status::default();
        let view = View::new(ui, &doc, &status, false, Surface::Mixer);
        let (_, sample) = Board::sample(&view, &cards, &lines);
        let transform = TSTransform::IDENTITY;
        let arranged = Board::new(ui, &view, &cards, &lines, transform, vec![sample]);
        // Evict the arranged paths before routing the same board from scratch.
        Board::new(ui, &view, &rects(), &lines, transform, Vec::new());
        let cold = Board::new(ui, &view, &cards, &lines, transform, Vec::new());
        assert!(!Arc::ptr_eq(&arranged.paths, &cold.paths));
        assert_eq!(arranged.paths.len(), lines.len());
        for (path, reference) in arranged.paths.iter().zip(cold.paths.iter()) {
            assert!(!path.points.is_empty());
            assert_eq!(path.points, reference.points);
            assert!(path.pickable().eq(reference.pickable()));
        }
    })
    .textures_delta
    .clear();
}

#[test]
fn corner_grazes_score_better_than_deep_runs_and_short_port_leads() {
    let card = Rect::from_min_max(pos2(50., 50.), pos2(150., 150.));
    let one = Obstacles::new(&[card]);
    let graze = Path::new(vec![pos2(0., 104.), pos2(104., 0.)]).measure(&one);
    assert!((5.5..5.8).contains(&graze.exposure.longest));
    assert!((1.9..2.1).contains(&graze.exposure.depth));
    assert!(graze.exposure.exit > 50. && graze.exposure.entry > 50.);

    // Merge consecutive samples and overlapping cards, but never sum two
    // disjoint hidden stretches when measuring the longest interruption.
    let obstacles = Obstacles::new(&[
        card,
        card.translate(vec2(50., 0.)),
        card.translate(vec2(200., 0.)),
    ]);
    let path =
        Path::new((0..=30).map(|i| pos2(10. * i as f32, 100.)).collect()).measure(&obstacles);
    assert!((path.exposure.longest - 150.).abs() < 0.1);
    assert!((path.exposure.depth - 50.).abs() < 0.1);
    assert!((path.exposure.exit - 50.).abs() < 0.1);
    assert!(path.exposure.entry < 0.1);
    assert!(path.cost() > graze.cost());
    assert!(path.distance_sq(pos2(125., 100.)) > 70. * 70.);
    assert!(path.distance_sq(pos2(220., 100.)) < 0.01);

    for (start, end) in [
        (pos2(49., 55.), pos2(104., 0.)),
        (pos2(0., 104.), pos2(55., 49.)),
    ] {
        let short = Path::new(vec![start, end]).measure(&one);
        assert!(short.cost() > graze.cost());
    }
}

#[test]
fn occlusion_keeps_wide_cards_behind_narrower_overlapping_columns() {
    let wide = Rect::from_min_max(pos2(10., 20.), pos2(390., 80.));
    let mut cards: Vec<_> = (1..12)
        .map(|i| Rect::from_min_size(pos2(30. * i as f32, 100.), vec2(16., 40.)))
        .collect();
    cards.push(wide);
    let obstacles = Obstacles::new(&cards);
    for x in [20., 360.] {
        let path = Path::new(vec![pos2(x, 0.), pos2(x, 90.)]).measure(&obstacles);
        assert!((path.exposure.longest - 60.).abs() < 0.1);
        assert!(path.distance_sq(pos2(x, 50.)) > 29. * 29.);
    }
}

#[test]
fn steep_cables_leave_clear_leads_at_both_crowded_sockets() {
    let cards = HashMap::from([
        (
            "a".into(),
            Rect::from_min_size(Pos2::ZERO, vec2(196., 396.)),
        ),
        (
            "b".into(),
            Rect::from_min_size(pos2(252., 850.), vec2(196., 396.)),
        ),
    ]);
    let a = ports::outlet(cards["a"], true);
    let b = cards["b"].left_top() + vec2(0., 60.);
    let path = Router::new(&cards).route(a, b, Lanes::default().next(a, b));
    assert!(!path.exposure.crowded);
    assert!(path.exposure.exit >= 18. && path.exposure.entry >= 18.);
    assert!(path.distance_sq(ports::outlet(cards["a"], false)) > 9. * 9.);
    assert!(path.distance_sq(b - vec2(0., 24.)) > 9. * 9.);
    assert_detour(&cards, a, b, &path);
}

#[test]
fn covered_centerlines_never_win_picking_and_parallel_gaps_choose_the_nearest_line() {
    let doc = document();
    let lines = cables(doc.project.as_ref().unwrap(), None);
    let mut cards = rects();
    cards.insert(
        "fx".into(),
        Rect::from_min_size(pos2(232., 70.), vec2(70., 30.)),
    );
    let obstacles = Obstacles::new(&[cards["fx"]]);
    let center = |y| Path::new(vec![pos2(186., y), pos2(360., y)]).measure(&obstacles);
    let board = Board {
        rects: &cards,
        transform: TSTransform::IDENTITY,
        pins: Vec::new(),
        paths: Arc::new(vec![center(87.), center(93.)]),
    };
    assert_eq!(hit::nearest(&board, &lines, pos2(260., 87.)), None);
    assert_eq!(hit::nearest(&board, &lines, pos2(218., 89.)), Some(0));
    assert_eq!(hit::nearest(&board, &lines, pos2(218., 91.)), Some(1));
    assert_eq!(hit::nearest(&board, &lines, pos2(218., 90.)), Some(1));
}

#[test]
fn the_same_curve_moves_above_the_card_for_hover_and_selection_then_drops_back() {
    let doc = document();
    let status = Status::default();
    let mut cards = rects();
    cards.insert("bus".into(), cards["bus"].translate(vec2(0., 60.)));
    let ctx = Context::default();
    let lines = cables(doc.project.as_ref().unwrap(), None);
    let a = ports::outlet(cards["a"], true);
    let b = pos2(cards["bus"].left(), ports::outlet(cards["bus"], true).y);
    let frame = |hovered: bool, selected: bool| {
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let view = View::new(ui, &doc, &status, false, Surface::Mixer);
            let board = Board::new(ui, &view, &cards, &lines, TSTransform::IDENTITY, Vec::new());
            let line = &lines[0].line;
            let _ = paint::scene(
                ui,
                &view,
                &board,
                &lines,
                hovered.then_some(line),
                selected.then_some(line),
                |ui| {
                    ui.painter().rect_filled(cards["bus"], 0, Color32::RED);
                    None
                },
            );
        });
        output.textures_delta.clear();
        let surface = output
            .shapes
            .iter()
            .position(|item| matches!(&item.shape, Shape::Rect(r) if r.fill == Color32::RED))
            .unwrap();
        let mut paths = output.shapes.iter().enumerate().filter_map(|(i, item)| {
            let Shape::Path(p) = &item.shape else {
                return None;
            };
            (p.points.first() == Some(&a) && p.points.last() == Some(&b))
                .then(|| (i > surface, p.points.clone()))
        });
        let result = paths.next().unwrap();
        assert!(paths.next().is_none());
        result
    };
    let (raised, original) = frame(false, false);
    assert!(!raised);
    assert_eq!(frame(true, false), (true, original.clone()));
    assert_eq!(frame(false, true), (true, original.clone()));
    assert_eq!(frame(false, false), (false, original));
}

#[test]
fn the_route_menu_keeps_one_cable_raised_and_modal_input_never_picks_it_up() {
    let mut canvas = Canvas::new();
    let a = ports::outlet(canvas.rects["a"], false);
    let at = a.lerp(pos2(360., 283.), 0.5);
    let away = pos2(15., 453.);
    let raised = |output: &FullOutput| {
        output
            .shapes
            .iter()
            .any(|item| matches!(&item.shape, Shape::Circle(c) if c.center == a && c.radius == 9.))
    };
    canvas.idle(pointer(at, true));
    canvas.idle(pointer(at, false));
    assert!(Popup::is_any_open(&canvas.ctx));
    assert!(raised(&canvas.idle(vec![Event::PointerMoved(away)])));
    canvas.idle(pointer(away, true));
    canvas.idle(pointer(away, false));
    assert!(!raised(&canvas.idle(vec![])));
    assert!(!Popup::is_any_open(&canvas.ctx));

    canvas.modal = true;
    canvas.idle(vec![]);
    assert!(canvas.ctx.memory(|m| m.top_modal_layer().is_some()));
    assert!(!raised(&canvas.idle(pointer(at, true))));
    canvas.idle(vec![Event::PointerMoved(away)]);
    assert!(!DragAndDrop::has_payload_of_type::<Drag>(&canvas.ctx));
    canvas.idle(pointer(away, false));
    assert!(!Popup::is_any_open(&canvas.ctx));
}

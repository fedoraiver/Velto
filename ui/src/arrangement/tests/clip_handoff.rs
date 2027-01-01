//! The same arrangement must be visible before release, during sync lag and after sync.
use super::*;
use crate::preview;

fn focused(h: &Harness, start: f32, end: f32, row: usize) {
    let center = row as f32 + 0.5;
    let left = h.row_point(start, center);
    let right = h.row_point(end, center);
    let focus = Stroke::new(h.theme.stroke.max(1.4), h.theme.feedback());
    assert!(h.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r)
        if r.stroke == focus && (r.rect.left() - (left.x + 1.)).abs() < 0.1
            && (r.rect.right() - (right.x - 1.)).abs() < 0.1
            && (r.rect.center().y - left.y).abs() < 0.1)));
}

fn released(h: &Harness) {
    assert!(!h.labels.iter().any(|(s, _)| s.starts_with("Start beat ")));
    assert!(!h.shapes.iter().any(|s| match &s.shape {
        Shape::Rect(r) =>
            r.stroke == Stroke::new(2.5, h.theme.bg)
                || r.fill == h.theme.feedback().gamma_multiply(0.14),
        Shape::LineSegment { stroke, .. } => stroke.color == h.theme.feedback().gamma_multiply(0.6),
        _ => false,
    }));
}

fn dispatched(h: &Harness, request: &Value) -> u64 {
    assert_eq!(request["revision"], h.doc.revision);
    preview::dispatch(&h.ctx, Some(request)).expect("the clip edit must own a ticket")
}

#[test]
fn cross_track_drag_shows_one_placement_through_reply_and_sync() {
    for detached in [false, true] {
        let mut h = Harness::in_window(false, detached);
        h.canvas.gestures.clip_drag.show_guides = true;
        let from = h.point(4.5, 53.);
        let to = h.point(6.56, 113.);
        let moved = |h: &Harness| {
            focused(h, 6., 10., 1);
            assert_eq!(h.labels.iter().filter(|(s, _)| s == "a").count(), 1);
            assert!(!h.rectangles.iter().any(|(r, fill)| r.contains(from)
                && r.height() < 60.
                && r.width() > 150.
                && *fill != Color32::TRANSPARENT));
            assert_eq!(h.canvas.mouse["track"], "other");
            assert_eq!(h.canvas.mouse["clip_uid"], "test-clip");
        };
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        moved(&h);
        let request = h.button(to, false).unwrap();
        assert_eq!(request["start"], 6.);
        assert_eq!(request["target_track"], "other");
        moved(&h);
        released(&h);
        let ticket = dispatched(&h, &request);
        for frame in 0..12 {
            if frame == 3 {
                preview::reply(
                    &h.ctx,
                    ticket,
                    &json!({"ok":true,"result":{"revision":4,"changed":true}}),
                );
            }
            assert_eq!(h.frame(vec![]), None);
            moved(&h);
            released(&h);
            assert_eq!(h.doc.project.as_ref().unwrap().tracks[0].clips[0].start, 4.);
        }
        assert_eq!(h.frame(vec![Event::PointerMoved(from)]), None);
        assert!(h.canvas.mouse["clip_uid"].is_null());
        assert_eq!(h.button(to, true), None);
        assert_eq!(
            h.button(to, false),
            Some(json!({"op":"select","track":"other","clip":"a"}))
        );
        let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
        let mut clip = tracks[0].clips.remove(0);
        clip.start = 6.;
        tracks[1].clips.push(clip);
        h.doc.revision = 4;
        h.status.track = Some("other".into());
        preview::document(&h.ctx, 4);
        assert_eq!(h.frame(vec![]), None);
        moved(&h);
        released(&h);
    }
}

#[test]
fn copy_and_draw_keep_the_original_and_reject_without_a_duplicate_edit() {
    for copy in [false, true] {
        let mut h = Harness::new(false);
        let (from, to) = if copy {
            (h.point(4.5, 53.), h.point(9.5, 113.))
        } else {
            h.canvas.tool = Tool::Draw;
            (h.point(9., 113.), h.point(13., 113.))
        };
        let mods = if copy {
            Modifiers::CTRL
        } else {
            Modifiers::NONE
        };
        let both = |h: &Harness| {
            focused(h, 9., 13., 1);
            assert!(h.labels.iter().any(|(s, _)| s == "a"));
            assert!(h.labels.iter().any(|(s, _)| s == "clip1"));
        };
        assert_eq!(h.button(from, true), None);
        assert_eq!(
            h.frame(vec![Event::ModifiersChanged(mods), Event::PointerMoved(to)]),
            None
        );
        both(&h);
        let request = h
            .frame(vec![
                Event::ModifiersChanged(mods),
                Event::PointerButton {
                    pos: to,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: mods,
                },
            ])
            .unwrap();
        assert_eq!(request["action"], if copy { "duplicate" } else { "add" });
        assert_eq!(request["start"], 9.);
        let ticket = dispatched(&h, &request);
        both(&h);
        released(&h);
        let dest = h.point(10., 113.);
        for _ in 0..12 {
            assert_eq!(h.frame(vec![Event::PointerMoved(dest)]), None);
            both(&h);
            released(&h);
            assert_eq!(h.canvas.mouse["clip_uid"], "other:clip1");
        }
        preview::reply(&h.ctx, ticket, &json!({"ok":false,"error":"conflict"}));
        assert_eq!(h.frame(vec![]), None);
        focused(&h, 4., 8., 0);
        assert!(h.canvas.mouse["clip_uid"].is_null());
        assert!(!h.labels.iter().any(|(s, _)| s == "clip1"));
    }
}

#[test]
fn resize_uses_release_position_and_discards_stale_or_unsent_previews() {
    for outcome in [
        "unsent",
        "unchanged",
        "offline",
        "stale",
        "invalid",
        "removed",
        "switched",
    ] {
        let mut h = Harness::new(false);
        let edge = |beat| h.point(beat, 53.) - vec2(4., 0.);
        let (from, near, to) = (edge(8.), edge(7.), edge(6.75));
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(near)]), None);
        focused(&h, 4., 7., 0);
        let request = h.button(to, false).unwrap();
        assert_eq!(request["length"], 2.75);
        focused(&h, 4., 6.75, 0);
        released(&h);
        if outcome == "unsent" {
            assert_eq!(preview::dispatch(&h.ctx, None), None);
        } else {
            let ticket = dispatched(&h, &request);
            assert_eq!(h.frame(vec![Event::PointerMoved(from)]), None);
            assert!(h.canvas.mouse["clip_uid"].is_null());
            focused(&h, 4., 6.75, 0);
            match outcome {
                "unchanged" => {
                    preview::reply(
                        &h.ctx,
                        ticket,
                        &json!({"ok":true,"result":{"changed":false}}),
                    );
                }
                "offline" => {
                    preview::offline(&h.ctx);
                }
                "stale" => h.doc.revision += 1,
                "invalid" => h.doc.error = Some("Invalid source".into()),
                "removed" => {
                    h.doc.project.as_mut().unwrap().tracks[0].clips[0].uid = "replacement".into()
                }
                "switched" => h.doc.file = "different.velto".into(),
                _ => unreachable!(),
            }
        }
        assert_eq!(h.frame(vec![]), None);
        focused(&h, 4., 8., 0);
        released(&h);
    }
}

fn with_peaks() -> Harness {
    let mut h = Harness::new(false);
    (h.doc, h.status) = crate::media::tests::document();
    let clips = &mut h.doc.project.as_mut().unwrap().tracks[0].clips;
    clips.truncate(1);
    let edits = &mut clips[0].media.as_mut().unwrap().edits;
    edits.fade_in_seconds = 0.25;
    edits.fade_out_seconds = 0.5;
    edits.envelope.push(velto_protocol::media::EnvelopePoint {
        id: "mark".into(),
        seconds: 1.,
        gain_db: -3.,
        curve: Default::default(),
    });
    h.canvas.waveforms.sync(Some(&h.doc), Some(7));
    assert_eq!(h.frame(vec![]), None);
    let (ticket, mut page) = waveforms::tests::next(&mut h.canvas.waveforms);
    assert_eq!((page.start, page.end), (4., 8.));
    // A distinct signed peak on the last half must not be synthesized or stretched.
    let middle = page.peaks.len() / 2;
    page.peaks[middle..].fill([-0.8, -0.4]);
    h.canvas.waveforms.receive(ticket, Some(page));
    assert_eq!(h.frame(vec![]), None);
    h
}

fn peak_bars(h: &Harness) -> Vec<Rect> {
    let color = h.theme.canvas.waveform_color.unwrap_or(h.theme.accent);
    h.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Mesh(m) if m.vertices.first().is_some_and(|v| v.color == color) => Some(m),
            _ => None,
        })
        .flat_map(|m| {
            m.vertices
                .chunks_exact(4)
                .map(|quad| Rect::from_two_pos(quad[0].pos, quad[3].pos))
        })
        .collect()
}

#[test]
fn media_trims_keep_source_peaks_fades_and_envelope_until_sync() {
    for (from, to, offset, start, end) in [
        (4., 5., 4., 5., 8.),
        (8., 7., -4., 4., 7.),
        (4., 2., 4., 2., 8.),
        (8., 10., -4., 4., 10.),
    ] {
        let mut h = with_peaks();
        let old = peak_bars(&h);
        assert!(old.len() > 100);
        let check = |h: &Harness| {
            focused(h, start, end, 0);
            let bars = peak_bars(h);
            assert!(bars.len() >= old.len() * 3 / 4);
            assert_eq!(bars.first().unwrap().top(), old.first().unwrap().top());
            assert_eq!(bars.last().unwrap().top(), old.last().unwrap().top());
            let change = bars
                .iter()
                .find(|r| r.top() == old.last().unwrap().top())
                .unwrap();
            assert!((change.left() - h.point(6., 53.).x).abs() < 3.);
            let mut fades = Vec::new();
            for s in &h.shapes {
                if let Shape::LineSegment { points, stroke } = &s.shape
                    && stroke.width == 1.5
                    && points[0].y > points[1].y
                    && points[0].x != points[1].x
                {
                    fades.push(points[1].x);
                }
            }
            for beat in [start + 0.5, end - 1.] {
                assert!(fades.iter().any(|x| (x - h.point(beat, 53.).x).abs() < 0.1));
            }
            assert!(h.shapes.iter().any(|s| matches!(&s.shape, Shape::Circle(c)
                if c.radius == 2. && (c.center.x - h.point(6., 53.).x).abs() < 0.1)));
        };
        let a = h.point(from, 53.) + vec2(offset, 0.);
        let b = h.point(to, 53.) + vec2(offset, 0.);
        assert_eq!(h.button(a, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(b)]), None);
        check(&h);
        let cmd = h.button(b, false).unwrap();
        assert_eq!(cmd["action"], "trim");
        assert_eq!(cmd["clip"], "original:take");
        assert_eq!(cmd["start"], f64::from(start));
        assert_eq!(cmd["end"], f64::from(end));
        let _ticket = dispatched(&h, &cmd);
        check(&h);
        released(&h);
        for _ in 0..12 {
            assert_eq!(h.frame(vec![]), None);
            check(&h);
            released(&h);
        }
        let project = h.doc.project.as_ref().unwrap();
        let original = &project.tracks[0].clips[0];
        let span = velto_protocol::BeatRange {
            start: start.into(),
            end: end.into(),
        };
        let trimmed = original
            .media
            .as_ref()
            .unwrap()
            .trimmed(project, original.start, span);
        let clip = &mut h.doc.project.as_mut().unwrap().tracks[0].clips[0];
        clip.media = trimmed;
        clip.start = span.start;
        clip.length = span.end - span.start;
        h.doc.revision += 1;
        preview::document(&h.ctx, h.doc.revision);
        h.canvas.waveforms.sync(Some(&h.doc), Some(7));
        assert_eq!(h.frame(vec![]), None);
        focused(&h, start, end, 0);
        assert!(peak_bars(&h).is_empty());
        let (_, page) = waveforms::tests::next(&mut h.canvas.waveforms);
        assert_eq!((page.start, page.end), (span.start, span.end));
    }
}

#[test]
fn media_move_across_tempo_change_clamps_and_keeps_cached_extrema() {
    let mut h = with_peaks();
    h.doc
        .project
        .as_mut()
        .unwrap()
        .push_tempo(
            "slow".into(),
            8.,
            60.,
            velto_protocol::time_map::Curve::Step,
        )
        .unwrap();
    let from = h.point(4.5, 53.);
    let to = h.point(15.5, 113.);
    let check = |h: &Harness| {
        focused(h, 14., 16., 1);
        let bars = peak_bars(h);
        assert!(bars.len() > 100);
        assert!(bars.iter().all(|bar| bar.left() >= h.point(14., 113.).x));
        assert_eq!(h.canvas.mouse["clip_uid"], "original:take");
    };
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    check(&h);
    let request = h.button(to, false).unwrap();
    assert_eq!(request["start"], 14.);
    let ticket = dispatched(&h, &request);
    for _ in 0..12 {
        check(&h);
        released(&h);
        assert_eq!(h.frame(vec![]), None);
    }
    assert_eq!(h.button(to, true), None);
    preview::reply(&h.ctx, ticket, &json!({"ok":false,"error":"conflict"}));
    assert_eq!(h.button(to, false), None);
    focused(&h, 4., 8., 0);
    assert!(h.canvas.mouse["clip_uid"].is_null());
}

#[test]
fn marquee_is_local_and_released_without_guides_or_a_ticket() {
    let mut h = Harness::new(false);
    h.theme.canvas.guides = true;
    let a = h.point(3.75, 53.);
    let b = h.point(5., 113.);
    assert_eq!(h.button(a, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(b)]), None);
    let extent = |h: &Harness| {
        h.rectangles
            .iter()
            .find(|(_, fill)| *fill == h.theme.feedback().gamma_multiply(0.14))
            .unwrap()
            .0
    };
    // Keep the range for editing, but remove its fill and outline on release.
    assert_eq!(extent(&h), Rect::from_two_pos(a, b));
    assert_eq!(h.button(b, false), None);
    assert_eq!(preview::dispatch(&h.ctx, None), None);
    for _ in 0..12 {
        assert!(
            !h.rectangles
                .iter()
                .any(|(_, fill)| *fill == h.theme.feedback().gamma_multiply(0.14))
        );
        let selection = h.canvas.context(&h.doc, &h.status);
        assert_eq!(selection["tracks"], json!(["keys", "other"]));
        assert_eq!(selection["clip_uids"], json!(["test-clip"]));
        assert!(
            !h.shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::LineSegment {stroke, ..}
            if stroke.color == h.theme.feedback().gamma_multiply(0.6)))
        );
        assert_eq!(h.frame(vec![]), None);
    }
    h.doc.revision += 1;
    assert_eq!(h.frame(vec![]), None);
    assert!(h.canvas.context(&h.doc, &h.status)["clip_uids"].is_null());
}

#[test]
fn same_track_drag_cancels_and_ignores_a_return_to_the_source() {
    for cancel in [false, true] {
        let mut h = Harness::new(false);
        let from = h.point(4.5, 53.);
        let to = h.point(15., 53.);
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        focused(&h, 12., 16., 0);
        if cancel {
            assert_eq!(h.frame(vec![Event::WindowFocused(false)]), None);
            focused(&h, 4., 8., 0);
            assert_eq!(h.button(to, false), None);
        } else {
            assert_eq!(h.button(from, false), None);
        }
        assert_eq!(preview::dispatch(&h.ctx, None), None);
        released(&h);
        focused(&h, 4., 8., 0);
    }
}

#[test]
fn move_onto_a_name_collision_preserves_the_uid_and_routes_the_visible_top_clip() {
    let mut h = Harness::new(false);
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    let mut other = tracks[0].clips[0].clone();
    other.uid = "other:clip1".into();
    tracks[1].clips.push(other);
    assert_eq!(h.frame(vec![]), None);
    let from = h.point(4.5, 53.);
    let to = h.point(4.5, 113.);
    let request = h.drag(from, to);
    assert_eq!(request["clip"], "a");
    let ticket = dispatched(&h, &request);
    for _ in 0..12 {
        assert_eq!(h.frame(vec![]), None);
        focused(&h, 4., 8., 1);
        assert_eq!(h.canvas.mouse["clip_uid"], "test-clip");
        assert_eq!(h.canvas.mouse["clip"], "clip2");
    }
    assert_eq!(h.button(to, true), None);
    assert_eq!(
        h.button(to, false),
        Some(json!({"op":"select","track":"other","clip":"clip2"}))
    );
    preview::reply(&h.ctx, ticket, &json!({"ok":false,"error":"conflict"}));
    assert_eq!(h.frame(vec![]), None);
    assert_eq!(h.canvas.mouse["clip_uid"], "other:clip1");
}

use super::*;
use crate::zoom::{self, Command};

fn with_margins(detached: bool) -> Harness {
    let mut h = Harness::in_window(false, detached);
    h.theme.interface_animations = false;
    for command in [Command::Fit, Command::OutY] {
        zoom::queue(&h.ctx, "arrangement", command);
        assert_eq!(h.frame(vec![]), None);
    }
    // In the harness's original 0..16 point coordinates, real time now
    // occupies 4..12. Both tracks have blank space above and below.
    h.canvas.tracks.zoom(0.5);
    assert_eq!(h.frame(vec![]), None);
    h
}

fn drag_box(h: &mut Harness, from: Pos2, to: Pos2) {
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    let bounds = Rect::from_two_pos(from, to);
    let feedback = h.theme.feedback().gamma_multiply(0.14);
    assert!(h.rectangles.contains(&(bounds, feedback)));
    assert_eq!(h.button(to, false), None);
    assert_eq!(h.frame(vec![]), None);
}

fn expect_seek(request: Option<Value>, beat: f64) {
    let request = request.expect("Expected one seek");
    assert_eq!(request["op"], "seek");
    assert!((request["beat"].as_f64().unwrap() - beat).abs() < 1e-4);
}

#[test]
fn blank_canvas_marquee_from_each_margin_and_corner_uses_one_unsnapped_box() {
    for (x, y) in [
        (2., 52.),
        (2., 110.),
        (2., 300.),
        (8.75, 52.),
        (8.75, 300.),
        (14., 52.),
        (14., 110.),
        (14., 300.),
    ] {
        let mut h = with_margins(x > 12.);
        let from = h.point(x, y);
        let to = h.point(6.565, 124.);
        drag_box(&mut h, from, to);
        let view = h.canvas.context(&h.doc, &h.status);
        assert_eq!(view["clip_uids"], json!(["test-clip"]));
        let range = h.canvas.marquee.as_ref().unwrap().range;
        let origin = (f64::from(x) * 2. - 8.).clamp(0., 16.);
        assert!((range.start - origin.min(5.13)).abs() < 1e-4);
        assert!((range.end - origin.max(5.13)).abs() < 1e-4);
        assert_eq!(h.doc.revision, 3);
    }
}

#[test]
fn blank_canvas_marquee_never_turns_empty_margins_or_a_clip_gap_into_a_clip() {
    let mut h = with_margins(false);
    for ((x, y), (end_x, end_y)) in [
        ((2., 52.), (10., 60.)),
        ((14., 300.), (5., 290.)),
        ((1., 115.), (3., 215.)),
        ((15., 215.), (13., 115.)),
    ] {
        let from = h.point(x, y);
        let to = h.point(end_x, end_y);
        drag_box(&mut h, from, to);
        assert!(h.canvas.marquee.is_none());
    }
    let mut h = Harness::new(false);
    h.theme.canvas.clip_gap = 12.;
    h.frame(vec![]);
    let top = h
        .rectangles
        .iter()
        .find(|(rect, fill)| *fill == h.theme.bg && rect.contains(h.point(3., 75.)))
        .unwrap()
        .0
        .top()
        - h.viewport.top();
    let from = h.point(3., top + 1.);
    let to = h.point(5., top + 4.);
    drag_box(&mut h, from, to);
    let view = h.canvas.context(&h.doc, &h.status);
    assert_eq!(view["tracks"], json!(["keys"]));
    assert_eq!(view["clip_uids"], json!([]));
    assert_eq!(h.canvas.delete(&h.doc, &h.status), None);
}

#[test]
fn blank_canvas_click_clears_the_box_and_resolves_each_axis_independently() {
    for (x, y, track, beat) in [
        (2., 52., None, None),
        (14., 52., None, None),
        (2., 300., None, None),
        (14., 300., None, None),
        (2., 215., Some("other"), None),
        (14., 110., Some("keys"), None),
        (6.565, 52., None, Some(5.13)),
        (6.565, 300., None, Some(5.13)),
        (6.565, 215., Some("other"), Some(5.13)),
        (9.565, 110., Some("keys"), Some(11.13)),
    ] {
        let mut h = with_margins(y > 200.);
        let from = h.point(2., 52.);
        let to = h.point(6.565, 124.);
        drag_box(&mut h, from, to);
        let pos = h.point(x, y);
        assert_eq!(h.frame(vec![Event::PointerMoved(pos)]), None);
        assert_eq!(h.canvas.mouse["track"], json!(track));
        assert_eq!(h.canvas.mouse["beat"].is_number(), beat.is_some());
        assert!(h.canvas.mouse["clip_uid"].is_null());
        assert_eq!(h.button(pos, true), None);
        assert!(h.canvas.marquee.is_some());
        let target = track.unwrap_or("keys");
        assert_eq!(
            h.button(pos, false),
            Some(json!({"op":"select","track":target}))
        );
        assert!(h.canvas.marquee.is_none());
        // The selection may have synced before the next pass.
        h.status.track = Some(target.into());
        h.status.clip = None;
        if let Some(beat) = beat {
            expect_seek(h.frame(vec![]), beat);
        }
        assert_eq!(h.frame(vec![]), None);
    }
}

#[test]
fn blank_canvas_without_tracks_can_seek_but_never_select_or_invent_a_row() {
    let mut h = with_margins(false);
    h.doc.project.as_mut().unwrap().tracks.clear();
    h.doc.revision += 1;
    h.status.track = None;
    h.status.clip = None;
    h.frame(vec![]);
    let corner = h.point(2., 52.);
    let timed = h.point(6.565, 215.);
    drag_box(&mut h, corner, timed);
    assert!(h.canvas.marquee.is_none());
    assert_eq!(h.button(corner, true), None);
    assert_eq!(h.button(corner, false), None);
    assert_eq!(h.button(timed, true), None);
    expect_seek(h.button(timed, false), 5.13);
    assert_eq!(h.frame(vec![]), None);
}

#[test]
fn blank_canvas_seek_does_not_wait_for_selection_sync_or_follow_a_moving_clock() {
    for playing in [false, true] {
        let mut h = Harness::new(false);
        h.status.playing = playing;
        let pos = h.point(5.13, 113.);
        assert_eq!(h.button(pos, true), None);
        assert_eq!(
            h.button(pos, false),
            Some(json!({"op":"select","track":"other"}))
        );
        if playing {
            h.status.beat += 0.125;
        }
        expect_seek(h.frame(vec![]), 5.13);
        assert_eq!(h.frame(vec![]), None);
    }
}

#[test]
fn blank_canvas_seek_expires_on_new_input_focus_loss_or_a_changed_context() {
    for change in 0..9 {
        let mut h = Harness::new(false);
        let pos = h.point(5.13, 113.);
        assert_eq!(h.button(pos, true), None);
        assert_eq!(
            h.button(pos, false),
            Some(json!({"op":"select","track":"other"}))
        );
        let mut events = vec![];
        match change {
            0 => h.doc.revision += 1,
            1 => h.doc.file = "another.velto".into(),
            2 => h.doc.project.as_mut().unwrap().id = "another".into(),
            3 => events.push(Event::WindowFocused(false)),
            4 => events.push(Event::Key {
                key: Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }),
            5 => h.status.clip = None,
            6 => h.status.beat = 9.,
            7 => h.detached = true,
            _ => {
                let clip = h.point(5., 53.);
                assert_eq!(h.button(clip, true), None);
                assert_eq!(h.button(clip, false).unwrap()["clip"], "a");
            }
        }
        assert_eq!(h.frame(events), None);
        assert_eq!(h.frame(vec![]), None);
    }
}

#[test]
fn blank_canvas_respects_bound_creation_and_keeps_draw_and_erase_out_of_margins() {
    let mut h = with_margins(false);
    h.desktop.mouse_bindings = serde_json::from_value(json!([{
        "key":"left","command":"clip.create_at_pointer","when":"mouseTarget == empty_lane"
    }]))
    .unwrap();
    let pos = h.point(6.565, 215.);
    assert_eq!(h.button(pos, true), None);
    let add = h.button(pos, false).unwrap();
    assert_eq!(add["action"], "add");
    assert_eq!(add["track"], "other");
    assert_eq!(h.frame(vec![]), None);
    for tool in [Tool::Draw, Tool::Erase] {
        h.canvas.tool = tool;
        for at in [h.point(2., 110.), h.point(6.565, 52.), h.point(14., 300.)] {
            assert_eq!(h.button(at, true), None);
            assert_eq!(h.button(at, false), None);
            assert_eq!(h.button(at, true), None);
            assert_eq!(h.frame(vec![Event::PointerMoved(pos)]), None);
            assert_eq!(h.button(pos, false), None);
            assert!(h.canvas.marquee.is_none());
        }
    }
}

#[test]
fn empty_grid_marquee_reaches_clips_without_inventing_tracks() {
    let mut h = Harness::new(false);
    let from = h.point(3.75, 245.);
    let to = h.point(5.25, 53.);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    assert_eq!(h.button(to, false), None);
    let view = h.canvas.context(&h.doc, &h.status);
    assert_eq!(view["clip_uids"], json!(["test-clip"]));
    assert_eq!(view["tracks"], json!(["keys", "other"]));
    let empty = h.point(10., 196.);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(empty)]), None);
    assert_eq!(h.button(empty, false), None);
    assert!(h.canvas.marquee.is_none());
}

#[test]
fn empty_grid_marquee_with_zero_tracks_or_cancel_is_local() {
    for zero in [false, true] {
        let mut h = Harness::new(false);
        if zero {
            h.doc.project.as_mut().unwrap().tracks.clear();
            h.status.track = None;
            h.status.clip = None;
            h.doc.revision += 1;
            assert_eq!(h.frame(vec![]), None);
        }
        let from = h.point(3.75, 245.);
        let to = h.point(5.25, 53.);
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        if !zero {
            assert_eq!(h.frame(vec![Event::WindowFocused(false)]), None);
        }
        assert_eq!(h.button(to, false), None);
        assert!(h.canvas.marquee.is_none());
    }
}

#[test]
fn short_marquee_uses_pointer_beats_in_both_directions() {
    for reverse in [false, true] {
        let mut h = Harness::new(false);
        let a = h.point(4.01, 42.);
        let b = h.point(4.11, 120.);
        let (from, to) = if reverse { (b, a) } else { (a, b) };
        let mods = Modifiers::ALT;
        let button = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: mods,
                },
            ]
        };
        assert_eq!(h.frame(button(from, true)), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        assert_eq!(h.frame(button(to, false)), None);
        let m = h.canvas.marquee.as_ref().unwrap();
        assert!((m.range.start - 4.01).abs() < 1e-4 && (m.range.end - 4.11).abs() < 1e-4);
    }
}

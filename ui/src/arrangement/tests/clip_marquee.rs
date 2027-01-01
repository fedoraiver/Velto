use super::*;
use crate::preview;

const MEMBERS: [(&str, &str, f32); 3] = [
    ("keys", "Echo", 4.),
    ("other", "Mist", 5.3125),
    ("third", "Skip", 7.5),
];

fn arrangement() -> Harness {
    let mut h = Harness::new(false);
    h.theme.interface_animations = false;
    h.theme.canvas.clip_gap = 12.;
    h.canvas.snap_mode = SnapMode::Grid;
    h.status.clip = None;
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    let template = tracks[0].clone();
    *tracks = MEMBERS
        .into_iter()
        .map(|(track, id, start)| {
            let mut lane = template.clone();
            lane.id = track.into();
            let clip = &mut lane.clips[0];
            clip.id = id.into();
            clip.uid = format!("{track}:{id}");
            clip.start = start.into();
            clip.length = 2.;
            for note in &mut clip.notes {
                note.id = format!("{id}:{}", note.id);
            }
            if id == "Skip" {
                clip.pattern = "empty".into();
                clip.notes.clear();
            }
            lane
        })
        .collect();
    let mut outside = tracks[1].clips[0].clone();
    outside.uid = "other:Stay".into();
    outside.id = "Stay".into();
    outside.start = 12.;
    outside.pattern = "empty".into();
    outside.notes.clear();
    tracks[1].clips.push(outside);
    assert_eq!(h.frame(vec![]), None);
    h
}

fn check_clip(h: &Harness, id: &str, row: usize, start: f32, selected: bool) {
    let min = h.row_point(start, row as f32);
    let max = h.row_point(start + 2., row as f32 + 1.);
    let bounds = Rect::from_min_max(min, max);
    let mut labels = h.labels.iter().filter(|(label, _)| label == id);
    assert!(
        bounds.contains(labels.next().expect(id).1),
        "{id} at {start}"
    );
    assert!(labels.next().is_none(), "duplicate placement for {id}");
    let focus = Stroke::new(h.theme.stroke.max(1.4), h.theme.feedback());
    let highlighted = h.shapes.iter().any(|s| {
        matches!(&s.shape, Shape::Rect(r)
        if r.stroke == focus && (r.rect.left() - (min.x + 1.)).abs() < 0.1
            && (r.rect.right() - (max.x - 1.)).abs() < 0.1
            && (r.rect.center().y - bounds.center().y).abs() < 0.1)
    });
    assert_eq!(highlighted, selected, "{id} at {start}");
}

fn check_group(h: &Harness, delta: f32) {
    for (row, (_, id, start)) in MEMBERS.into_iter().enumerate() {
        check_clip(h, id, row, start + delta, true);
    }
    check_clip(h, "Stay", 1, 12., false);
}

fn select_group(h: &mut Harness) {
    let from = h.row_point(3., 0.05);
    let to = h.row_point(10.5, 2.95);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    check_group(h, 0.);
    assert_eq!(h.button(to, false), None);
    check_group(h, 0.);
    assert_eq!(
        h.canvas.context(&h.doc, &h.status)["clip_uids"],
        json!(["keys:Echo", "other:Mist", "third:Skip"])
    );
}

#[test]
fn any_selected_body_moves_the_highlighted_group_in_one_transaction() {
    for (row, (_, _, start)) in MEMBERS.into_iter().enumerate() {
        let mut h = arrangement();
        select_group(&mut h);
        let from = h.row_point(start + 0.75, row as f32 + 0.5);
        let to = h.row_point(start + 0.75 - 2.02, row as f32 + 0.5);
        // Only the grabbed clip snaps to the quarter-beat grid.
        let delta = if row == 1 { -2.0625 } else { -2. };
        assert_eq!(h.button(from, true), None);
        check_group(&h, 0.);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        check_group(&h, delta);
        let request = h.button(to, false).unwrap();
        check_group(&h, delta);
        assert_eq!(request["op"], "transaction");
        assert_eq!(request["revision"], h.doc.revision);
        let edits = request["edits"].as_array().unwrap();
        assert_eq!(edits.len(), MEMBERS.len());
        for (track, id, start) in MEMBERS {
            let uid = format!("{track}:{id}");
            let edit = edits.iter().find(|edit| edit["clip"] == uid).unwrap();
            assert_eq!(edit["op"], "edit_clip");
            assert_eq!(edit["action"], "update");
            assert_eq!(edit["track"], track);
            assert!(edit["target_track"].is_null() || edit["target_track"] == track);
            assert_eq!(edit["start"], f64::from(start + delta));
            assert!(edit.get("revision").is_none());
        }
        let ticket = preview::dispatch(&h.ctx, Some(&request)).unwrap();
        for (lane, (track, id, beat)) in MEMBERS.into_iter().enumerate() {
            let pos = h.row_point(beat + delta + 0.75, lane as f32 + 0.5);
            assert_eq!(h.frame(vec![Event::PointerMoved(pos)]), None);
            check_group(&h, delta);
            assert_eq!(h.canvas.mouse["clip_uid"], format!("{track}:{id}"));
        }
        if row == 1 {
            preview::reply(
                &h.ctx,
                ticket,
                &json!({"ok":true,"result":{"revision":4,"changed":true}}),
            );
            for _ in 0..3 {
                assert_eq!(h.frame(vec![]), None);
                check_group(&h, delta);
            }
        } else {
            preview::reply(&h.ctx, ticket, &json!({"ok":false,"error":"conflict"}));
            assert_eq!(h.frame(vec![]), None);
            check_group(&h, 0.);
        }
    }
}

#[test]
fn losing_focus_cancels_the_whole_move_and_keeps_the_selection() {
    let mut h = arrangement();
    select_group(&mut h);
    let from = h.row_point(8.25, 2.5);
    let to = h.row_point(6.25, 2.5);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    check_group(&h, -2.);
    assert_eq!(h.frame(vec![Event::WindowFocused(false)]), None);
    check_group(&h, 0.);
    assert_eq!(h.button(to, false), None);
    assert_eq!(preview::dispatch(&h.ctx, None), None);
    check_group(&h, 0.);
}

fn shift_button(h: &mut Harness, pos: Pos2, pressed: bool) {
    assert_eq!(
        h.frame(vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::SHIFT,
            },
        ]),
        None
    );
}

#[test]
fn shift_adds_a_disjoint_box_and_toggles_one_clip_at_a_time() {
    let mut h = arrangement();
    let from = h.row_point(3., 0.05);
    // The lower edge touches Mist but never crosses into its painted body.
    let to = h.row_point(7., 1.) + vec2(0., h.theme.canvas.clip_gap * 0.5);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    assert_eq!(h.button(to, false), None);
    let ids = |h: &Harness| h.canvas.context(&h.doc, &h.status)["clip_uids"].clone();
    assert_eq!(ids(&h), json!(["keys:Echo"]));
    let from = h.row_point(10., 2.95);
    let to = h.row_point(8.5, 2.05);
    shift_button(&mut h, from, true);
    assert_eq!(
        h.frame(vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::PointerMoved(to),
        ]),
        None
    );
    check_clip(&h, "Echo", 0, 4., true);
    check_clip(&h, "Skip", 2, 7.5, true);
    shift_button(&mut h, to, false);
    assert_eq!(ids(&h), json!(["keys:Echo", "third:Skip"]));
    let echo = h.row_point(4.75, 0.5);
    for selected in [false, true] {
        shift_button(&mut h, echo, true);
        shift_button(&mut h, echo, false);
        assert_eq!(h.frame(vec![]), None);
        check_clip(&h, "Echo", 0, 4., selected);
        check_clip(&h, "Mist", 1, 5.3125, false);
        check_clip(&h, "Skip", 2, 7.5, true);
        check_clip(&h, "Stay", 1, 12., false);
    }
}

#[test]
fn release_removes_the_box_but_the_clips_stay_highlighted_away_from_the_pointer() {
    let mut h = arrangement();
    let from = h.row_point(3., 0.05);
    let to = h.row_point(10.5, 2.95);
    // A long ruler or scrollbar can share the feedback color. Only the
    // marquee covers the dragged beats and spans all three rows.
    let box_visible = |h: &Harness| {
        h.shapes.iter().any(|shape| {
            let Shape::Rect(r) = &shape.shape else {
                return false;
            };
            let covers_rows = r.rect.top() <= from.y + 1. && r.rect.bottom() >= to.y - 1.;
            let covers_beats =
                (r.rect.left() - from.x).abs() < 1. && (r.rect.right() - to.x).abs() < 1.;
            covers_rows && covers_beats && (r.fill != Color32::TRANSPARENT || r.stroke.width > 0.)
        })
    };
    assert!(!box_visible(&h));
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    assert!(box_visible(&h));
    assert_eq!(h.button(to, false), None);
    assert!(!box_visible(&h), "release frame");
    check_group(&h, 0.);
    for event in [
        Event::PointerMoved(h.row_point(14., 0.5)),
        Event::PointerGone,
    ] {
        assert_eq!(h.frame(vec![event]), None);
        assert!(!box_visible(&h), "after pointer movement");
        check_group(&h, 0.);
    }
    assert_eq!(
        h.canvas.context(&h.doc, &h.status)["clip_uids"],
        json!(["keys:Echo", "other:Mist", "third:Skip"])
    );
}

#[test]
fn moving_down_one_track_clamps_all_clips_at_the_earliest_start() {
    let mut h = arrangement();
    let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
    let mut fourth = tracks[2].clone();
    fourth.id = "fourth".into();
    fourth.clips.clear();
    tracks.push(fourth);
    select_group(&mut h);
    let from = h.row_point(6.0625, 1.5);
    let to = h.row_point(0.75, 2.5);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    for (row, (_, id, beat)) in MEMBERS.into_iter().enumerate() {
        check_clip(&h, id, row + 1, beat - 4., true);
    }
    check_clip(&h, "Stay", 1, 12., false);
    let request = h.button(to, false).unwrap();
    for (row, (_, id, start)) in MEMBERS.into_iter().enumerate() {
        let edit = &request["edits"][2 - row];
        assert_eq!(edit["target_track"], ["other", "third", "fourth"][row]);
        assert_eq!(edit["clip"], format!("{}:{id}", MEMBERS[row].0));
        assert_eq!(edit["start"], f64::from(start - 4.));
    }
}

#[test]
fn copy_drag_allocates_separate_placements_on_the_same_lane() {
    for mods in [
        Modifiers::CTRL | Modifiers::COMMAND,
        Modifiers::MAC_CMD | Modifiers::COMMAND,
    ] {
        let mut h = arrangement();
        let project = h.doc.project.as_mut().unwrap();
        let mut extra = project.tracks[0].clips[0].clone();
        extra.id = "Extra".into();
        extra.uid = "keys:Extra".into();
        extra.start = 7.;
        project.tracks[0].clips.push(extra);
        let a = h.row_point(3., 0.1);
        let b = h.row_point(10., 0.9);
        assert_eq!(h.button(a, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(b)]), None);
        assert_eq!(h.button(b, false), None);
        let from = h.row_point(4.75, 0.5);
        let to = h.row_point(9.75, 0.5);
        assert_eq!(h.button(from, true), None);
        assert_eq!(
            h.frame(vec![Event::ModifiersChanged(mods), Event::PointerMoved(to)]),
            None
        );
        for (id, start) in [("Echo", 4.), ("Extra", 7.)] {
            check_clip(&h, id, 0, start, false);
        }
        check_clip(&h, "clip1", 0, 9., true);
        check_clip(&h, "clip2", 0, 12., true);
        let request = h
            .frame(vec![Event::PointerButton {
                pos: to,
                pressed: false,
                button: PointerButton::Primary,
                modifiers: mods,
            }])
            .unwrap();
        assert_eq!(request["op"], "transaction");
        assert_eq!(request["edits"].as_array().unwrap().len(), 2);
        assert!(
            request["edits"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["action"] == "duplicate")
        );
    }
}

//! Drive the same timeline response through successive context menu targets.
use super::*;

fn label(h: &Harness, name: &str) -> Pos2 {
    h.labels
        .iter()
        .find(|(text, _)| text == name)
        .unwrap_or_else(|| panic!("Missing {name} in {:?}", h.labels))
        .1
}

fn arrangement() -> (Harness, Pos2, Pos2) {
    let mut h = Harness::new(false);
    let project = h.doc.project.as_mut().unwrap();
    project.bars = 16;
    project.tracks[1].name = "Bass".into();
    h.doc.revision += 1;
    h.canvas.tracks.fit();
    assert_eq!(h.frame(vec![]), None);
    let scale = h.canvas.curve_ruler.unwrap();
    let x = lerp(scale.left..=scale.right, 12.125 / scale.visible.end as f32);
    let lane = pos2(x, label(&h, "Keys").y);
    let ruler = label(&h, "12");
    (h, lane, ruler)
}

fn open(h: &mut Harness, at: Pos2, item: &str, absent: &str) -> Pos2 {
    assert_eq!(h.click(at, Secondary, Modifiers::NONE), None);
    assert!(h.menu_open, "Menu closed on release at {at:?}");
    assert_eq!(h.frame(vec![]), None);
    assert!(h.menu_open, "Menu lost on the next frame at {at:?}");
    assert!(!h.labels.iter().any(|(text, _)| text == absent));
    label(h, item)
}

fn closed(h: &mut Harness) {
    for _ in 0..2 {
        assert_eq!(h.frame(vec![]), None);
        assert!(!h.menu_open);
    }
}

#[test]
fn grid_to_bar_twelve_and_back_keeps_only_the_last_action() {
    for finish_on_ruler in [true, false] {
        let (mut h, lane, ruler) = arrangement();
        h.status.loop_end = 8.;
        let reset = Action::ResetLoopRange.name();
        open(&mut h, lane, "Add clip", reset);
        open(&mut h, ruler, reset, "Add clip");
        open(&mut h, lane, "Add clip", reset);
        if finish_on_ruler {
            open(&mut h, ruler, reset, "Add clip");
            assert_eq!(h.choose(reset), crate::actions::reset_loop_range());
        } else {
            assert_eq!(
                h.choose("Add clip"),
                json!({"op":"edit_clip","action":"add","revision":h.doc.revision,
                    "track":"keys","start":12.0,"length":4.0})
            );
        }
        closed(&mut h);
    }
}

#[test]
fn repeated_lane_press_keeps_the_menu_until_escape_or_an_outside_click() {
    for escape in [false, true] {
        let (mut h, lane, _) = arrangement();
        // Leave the original press point just outside the popup's hit rectangle.
        assert_eq!(
            h.frame(button(lane, Secondary, true, Modifiers::NONE)),
            None
        );
        let release = lane + vec2(2., 0.);
        assert_eq!(
            h.frame(button(release, Secondary, false, Modifiers::NONE)),
            None
        );
        assert_eq!(h.frame(vec![]), None);
        assert!(h.menu_open);
        let item = open(&mut h, lane, "Add clip", "Reset loop range");
        let popup = h.ctx.layer_id_at(item).unwrap().id;
        assert_eq!(Popup::position_of_id(&h.ctx, popup), Some(lane));
        if escape {
            let event = Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            assert_eq!(h.frame(vec![event]), None);
        } else {
            let outside = h.viewport.right_bottom() - Vec2::splat(2.);
            assert_eq!(h.click(outside, Primary, Modifiers::NONE), None);
        }
        closed(&mut h);
    }
}

#[test]
fn secondary_click_on_a_menu_item_does_not_reach_the_lane_behind_it() {
    let (mut h, lane, _) = arrangement();
    let item = open(&mut h, lane, "Add clip", "Reset loop range");
    assert_eq!(h.click(item, Secondary, Modifiers::NONE), None);
    closed(&mut h);
}

#[test]
fn stale_or_cancelled_press_cannot_retarget_the_open_menu() {
    for cancel in [
        None,
        Some(Event::WindowFocused(false)),
        Some(Event::PointerGone),
    ] {
        let (mut h, lane, ruler) = arrangement();
        open(&mut h, lane, "Add clip", "Reset loop range");
        assert_eq!(
            h.frame(button(ruler, Secondary, true, Modifiers::NONE)),
            None
        );
        if let Some(event) = cancel {
            assert_eq!(h.frame(vec![event]), None);
        } else {
            h.doc.revision += 1;
        }
        assert_eq!(
            h.frame(button(ruler, Secondary, false, Modifiers::NONE)),
            None
        );
        assert!(!h.labels.iter().any(|(s, _)| s == "Reset loop range"));
        closed(&mut h);
    }
}

#[test]
fn revision_change_during_item_press_discards_the_retargeted_edit() {
    let (mut h, lane, ruler) = arrangement();
    open(&mut h, ruler, "Reset loop range", "Add clip");
    let item = open(&mut h, lane, "Add clip", "Reset loop range");
    assert_eq!(h.button(item, true), None);
    h.doc.revision += 1;
    assert_eq!(h.button(item, false), None);
    closed(&mut h);
}

#[test]
fn bound_secondary_click_owns_the_release_while_a_menu_is_open() {
    let (mut h, lane, ruler) = arrangement();
    h.desktop.mouse_bindings = serde_json::from_value(json!([{
        "id":"reset","key":"right","command":Action::ResetLoopRange.id(),
        "when":"mouseTarget == arrangement_ruler"
    }]))
    .unwrap();
    open(&mut h, lane, "Add clip", "Reset loop range");
    assert_eq!(
        h.click(ruler, Secondary, Modifiers::NONE),
        Some(crate::actions::reset_loop_range())
    );
    closed(&mut h);
}

#[test]
fn piano_roll_retargets_from_empty_space_to_the_clicked_note_once() {
    let mut h = Harness::new(true);
    h.desktop.mouse_bindings.clear();
    let empty = h.point(2.7, h.middle_c());
    let note = h.point(0.2, h.middle_c());
    open(&mut h, empty, "Add note", "Delete notes");
    open(&mut h, note, "Delete notes", "Add note");
    assert_eq!(
        h.choose("Delete notes"),
        json!({"op":"edit_note","revision":h.doc.revision,"action":"delete",
            "track":"keys","clip":"a","note_id":"note-0"})
    );
    closed(&mut h);
}

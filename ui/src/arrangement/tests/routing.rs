//! Exercise the real arrangement with in-memory project snapshots and egui events.
use super::*;

fn click_label(h: &mut Harness, label: &str) -> Option<Value> {
    let pos = h
        .labels
        .iter()
        .find(|(text, _)| text == label)
        .unwrap_or_else(|| panic!("Missing {label} in {:?}", h.labels))
        .1;
    assert_eq!(h.frame(vec![Event::PointerMoved(pos)]), None);
    assert_eq!(h.button(pos, true), None);
    h.button(pos, false)
}

fn open_ruler_menu(h: &mut Harness) {
    let pos = pos2(
        h.canvas.curve_ruler.unwrap().left + 65.,
        h.viewport.top() + 12.,
    );
    for pressed in [true, false] {
        assert_eq!(
            h.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Secondary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]),
            None
        );
    }
    assert!(h.menu_open);
    for _ in 0..2 {
        assert_eq!(h.frame(vec![]), None);
    }
}

#[test]
fn ruler_keeps_track_creation_fit_and_extensions_without_curve_or_routing_switches() {
    let mut h = Harness::new(false);
    let before = h.canvas.curve_ruler.unwrap();
    h.canvas.context_actions = vec![("test.action".into(), "Custom action".into())];
    open_ruler_menu(&mut h);
    for item in ["Add track", "Fit timeline", "Custom action"] {
        assert!(h.labels.iter().any(|(text, _)| text == item));
    }
    for item in [
        "Routing",
        "Curves",
        "Main output",
        "Parallel send",
        "Sidechain",
    ] {
        assert!(!h.labels.iter().any(|(text, _)| text == item));
    }
    assert!(h.cables.is_empty());
    assert_eq!(h.canvas.curve_ruler.unwrap().left, before.left);
    assert_eq!(click_label(&mut h, "Custom action"), None);
    assert_eq!(h.canvas.pending_action.as_deref(), Some("test.action"));
}

#[test]
fn automation_rows_exclude_clip_input_and_keep_real_track_indices() {
    let mut h = Harness::new(false);
    h.canvas.automation.open("keys", "track:keys:gain");
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.canvas.automation.rows[1].source, 1);
    assert_eq!(h.canvas.automation.rows[1].top, h.viewport.top() + 203.);
    let child = h.point(4.5, 113.);
    h.canvas.tool = Tool::Draw;
    assert_eq!(h.button(child, true), None);
    assert_eq!(h.button(child, false), None);
    h.canvas.tool = Tool::Select;
    let source = h.point(4.5, 53.);
    assert_eq!(h.button(source, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(child)]), None);
    assert_eq!(h.button(child, false), None);
    let request = h.drag(source, h.point(6.52, 233.));
    assert_eq!(request["track"], "keys");
    assert_eq!(request["target_track"], "other");
}

#[test]
fn automation_group_reorder_moves_children_and_keeps_the_blank_sentinel() {
    let (doc, _) = document();
    let mut lanes = crate::curves::Tracks::default();
    lanes.open("keys", "track:keys:gain");
    lanes.open("keys", "track:keys:pan");
    let mut slots = automation::Slots::new(doc.project.as_ref().unwrap(), &lanes);
    assert_eq!(slots.track(0), Some(0));
    assert_eq!(slots.track(1), None);
    assert_eq!(slots.track(4), None);
    assert_eq!(slots.track(5), Some(1));
    slots.reorder(crate::arrangement::reorder::Placement {
        source: 0,
        position: 1,
    });
    assert_eq!(slots.track(0), Some(0));
    assert_eq!(slots.track(1), Some(1));
    assert_eq!(slots.track(2), None);
    assert_eq!(slots.start(2), 6);
}

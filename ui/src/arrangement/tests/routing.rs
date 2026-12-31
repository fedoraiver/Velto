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

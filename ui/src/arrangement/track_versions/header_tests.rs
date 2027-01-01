//! Exercise the version button alongside the track row and its other controls.
use super::*;

#[test]
fn track_versions_visible_header_copies_without_selecting_or_dragging_the_track() {
    let mut h = Harness::new(false);
    h.canvas.select_all(&h.doc, &h.status);
    let selected = h.canvas.selection.indices(&h.doc, &h.status).to_vec();
    assert_eq!(selected.len(), 2);
    let label = |h: &Harness, names: &[&str]| {
        h.labels
            .iter()
            .find(|(s, _)| names.contains(&s.as_str()))
            .unwrap_or_else(|| panic!("Missing {names:?} in {:?}", h.labels))
            .1
    };
    let button = label(&h, &["V1", "Main ▾"]);
    assert_eq!(h.button(button, true), None);
    assert_eq!(h.button(button, false), None);
    for _ in 0..2 {
        assert_eq!(h.frame(vec![]), None);
    }
    let copy = label(&h, &["Copy current version"]);
    assert_eq!(h.frame(vec![Event::PointerMoved(copy)]), None);
    assert_eq!(h.button(copy, true), None);
    assert_eq!(
        h.button(copy, false),
        Some(json!({
            "op":"edit_track_version","revision":h.doc.revision,
            "track":"keys","action":"duplicate","name":"Version 2"
        }))
    );
    assert_eq!(h.frame(vec![]), None);
    // A rejected request leaves the original snapshot and selection in place.
    assert_eq!(h.canvas.selection.indices(&h.doc, &h.status), selected);
    assert!(
        h.doc.project.as_ref().unwrap().tracks[0]
            .versions
            .is_empty()
    );

    // Opening the same track's context menu must also leave the selection available.
    let pos = pos2(h.viewport.left() + 65., h.row_point(0., 0.25).y);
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
    assert_eq!(h.frame(vec![]), None);
    assert!(h.menu_open);
    assert_eq!(h.canvas.selection.indices(&h.doc, &h.status), selected);
}

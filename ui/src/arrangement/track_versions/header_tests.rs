//! Exercise the version button alongside the track row and its other controls.
use super::*;

#[test]
fn track_versions_visible_header_copies_without_selecting_or_dragging_the_track() {
    let mut h = Harness::new(false);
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
    assert!(
        h.doc.project.as_ref().unwrap().tracks[0]
            .versions
            .is_empty()
    );
}

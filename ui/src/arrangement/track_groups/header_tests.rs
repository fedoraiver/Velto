//! Route a real secondary click through the track header popup in an in-memory frame.
use super::*;
use velto_protocol::track_groups::{Link, TrackGroup};

#[test]
fn track_group_header_emits_one_pause_resume_or_delete_without_editing_the_snapshot() {
    for (label, paused, expected) in [
        (
            "Pause linking",
            false,
            json!({"action":"update","id":"pair","paused":true}),
        ),
        (
            "Resume linking",
            true,
            json!({"action":"update","id":"pair","paused":false}),
        ),
        (
            "Ungroup tracks",
            false,
            json!({"action":"delete","id":"pair"}),
        ),
    ] {
        let mut h = Harness::new(false);
        h.doc
            .project
            .as_mut()
            .unwrap()
            .track_groups
            .push(TrackGroup {
                id: "pair".into(),
                tracks: vec!["keys".into(), "other".into()],
                links: vec![Link::Gain],
                paused,
                line: 6,
            });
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
                    }
                ]),
                None
            );
        }
        for _ in 0..2 {
            assert_eq!(h.frame(vec![]), None);
        }
        let point = h
            .labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("Missing {label} in {:?}", h.labels))
            .1;
        assert_eq!(h.frame(vec![Event::PointerMoved(point)]), None);
        assert_eq!(h.button(point, true), None);
        assert_eq!(
            h.button(point, false),
            Some(json!({
                "op":"edit_track","revision":h.doc.revision,"action":"group","group":expected
            }))
        );
        assert_eq!(h.frame(vec![]), None);
        assert_eq!(
            h.doc.project.as_ref().unwrap().track_groups[0].paused,
            paused
        );
    }
}

//! The list toolbar shares the ruler height but does not change the selection.
use super::*;

fn clear_button(h: &Harness) -> Pos2 {
    h.labels
        .iter()
        .find(|(text, _)| text == "Clear M/S")
        .unwrap_or_else(|| panic!("Missing clear control in {:?}", h.labels))
        .1
}

#[test]
fn clear_mute_solo_uses_the_document_action_once_and_preserves_note_selection() {
    for detached in [false, true] {
        let mut h = Harness::in_window(false, detached);
        h.canvas.select_all(&h.doc, &h.status);
        let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
        tracks[0].mute = true;
        tracks[1].solo = true;
        assert_eq!(h.frame(vec![]), None);
        let at = clear_button(&h);
        assert_eq!(h.button(at, true), None);
        assert_eq!(
            h.button(at, false),
            Some(json!({
                "op":"execute_action", "id":"velto.clear_mute_solo", "origin":"gui", "revision":3
            }))
        );
        assert_eq!(h.frame(vec![]), None);
        assert_eq!(
            h.canvas.context(&h.doc, &h.status)["note_ids"],
            json!(["note-0", "note-1"])
        );
        assert!(h.canvas.track_drag.is_none() && !h.menu_open);
    }
}

#[test]
fn clear_mute_solo_ignores_inactive_invalid_and_superseded_snapshots() {
    let mut h = Harness::new(false);
    let at = clear_button(&h);
    assert_eq!(h.button(at, true), None);
    assert_eq!(h.button(at, false), None);

    h.doc.project.as_mut().unwrap().tracks[1].solo = true;
    h.doc.error = Some("Invalid source".into());
    assert_eq!(h.frame(vec![]), None);
    assert_eq!(h.button(at, true), None);
    assert_eq!(h.button(at, false), None);

    h.doc.error = None;
    assert_eq!(h.frame(vec![]), None);
    assert_eq!(h.button(at, true), None);
    h.doc.revision += 1;
    assert_eq!(h.button(at, false), None);
    assert_eq!(h.frame(vec![]), None);
    assert_eq!(h.button(at, true), None);
    assert_eq!(h.button(at, false).unwrap()["revision"], 4);

    h.doc.project = None;
    assert_eq!(h.frame(vec![]), None);
    assert!(!h.labels.iter().any(|(text, _)| text == "Clear M/S"));
}

#[test]
fn clear_mute_solo_tooltip_follows_effective_bindings_and_removal() {
    let mut h = Harness::new(false);
    h.doc.project.as_mut().unwrap().tracks[0].mute = true;
    h.ctx
        .global_style_mut(|style| style.interaction.tooltip_delay = 0.);
    let at = clear_button(&h);
    let bindings = serde_json::from_value(json!([
        {"key":"ctrl+k m","command":Action::ClearMuteSolo.id(),"when":"arrangementFocus"},
        {"key":"shift+x","command":Action::ClearMuteSolo.id(),"when":"pianoRollFocus"}
    ]))
    .unwrap();
    let view = json!({"arrangementFocus":true, "pianoRollFocus":false});
    h.hints = crate::actions::Shortcuts::new(vec![bindings], &view).hints();
    for expected in [
        "Clear all mute and solo   ctrl+k m",
        "Clear all mute and solo",
    ] {
        assert_eq!(h.frame(vec![Event::PointerMoved(at)]), None);
        for _ in 0..4 {
            assert_eq!(h.frame(vec![]), None);
        }
        assert!(
            h.labels.iter().any(|(text, _)| text == expected),
            "{:?}",
            h.labels
        );
        h.hints = Hints::default();
    }
}

#[test]
fn compact_arrangement_toolbar_keeps_the_count_and_does_not_reserve_a_second_row() {
    let mut h = Harness::new(false);
    for width in [900., 220., 180.] {
        assert_eq!(h.frame_at_width(width, vec![]), None);
        let left = h.canvas.curve_ruler.unwrap().left;
        let top = h.viewport.top();
        let body = top + timeline::arrangement_header(false);
        let labels: Vec<_> = h
            .labels
            .iter()
            .filter(|(_, p)| p.x < left && p.y < body)
            .collect();
        assert_eq!(labels.len(), 2, "{labels:?}");
        assert!(matches!(labels[0].0.as_str(), "Tracks   2" | "2"));
        assert!(matches!(labels[1].0.as_str(), "Clear M/S" | "M/S"));
        assert!(labels[0].1.x < labels[1].1.x && labels[1].1.x < left - 4.);
        assert!(
            !h.labels
                .iter()
                .any(|(s, _)| s == "Curves" || s == "Routing")
        );
        let lane = h.labels.iter().find(|(s, _)| s == "a").unwrap().1;
        assert!(lane.y < body + 22.);
    }
}

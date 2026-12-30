use super::*;

#[test]
fn track_header_gain_follows_the_address_while_the_document_is_pending() {
    let mut h = Harness::new(false);
    h.desktop.workspace.track_header_width = Some(360.);
    let gain = crate::music_controls::Number::Track("track:keys:gain".into());
    let command = gain.write(&h.ctx, &h.doc, -4.5);
    let ticket = crate::preview::dispatch(&h.ctx, Some(&command)).unwrap();
    for _ in 0..12 {
        assert_eq!(h.frame(vec![]), None);
        assert_eq!(h.labels.iter().filter(|(s, _)| s == "-4.5 dB").count(), 1);
        assert_eq!(h.labels.iter().filter(|(s, _)| s == "0.0 dB").count(), 1);
    }
    crate::preview::reply(&h.ctx, ticket, &json!({"ok":false,"error":"conflict"}));
    assert_eq!(h.frame(vec![]), None);
    assert_eq!(h.labels.iter().filter(|(s, _)| s == "0.0 dB").count(), 2);
}

#[test]
fn track_header_drag_owns_the_ruler_and_first_clip_until_release() {
    for (tool, y) in [(Tool::Select, 10.), (Tool::Erase, 53.), (Tool::Draw, 113.)] {
        let mut h = Harness::new(false);
        h.canvas.tool = tool;
        h.doc.project.as_mut().unwrap().tracks[0].clips[0].start = 0.;
        h.frame(vec![]);
        let ruler = h.canvas.curve_ruler.unwrap();
        let grip = pos2(ruler.left + 2., h.viewport.top() + y);
        let moved = grip + vec2(85., 45.);
        assert_eq!(h.button(grip, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(moved)]), None);
        let preview = h.canvas.curve_ruler.unwrap();
        assert_eq!(preview.left, ruler.left + 85.);
        assert_eq!(preview.right, ruler.right);
        assert_eq!(h.desktop.workspace.track_header_width, None);
        assert_eq!(h.button(moved + vec2(10., 0.), false), None);
        let left = ruler.left + 95.;
        assert_eq!(h.canvas.curve_ruler.unwrap().left, left);
        assert_eq!(
            h.desktop.workspace.track_header_width,
            Some(left - h.viewport.left())
        );
        assert!(!h.menu_open);
        assert_eq!(h.doc.revision, 3);
        h.canvas.tool = Tool::Select;
        let clip = pos2(left + 12., h.viewport.top() + 53.);
        assert_eq!(h.button(clip, true), None);
        assert_eq!(
            h.button(clip, false),
            Some(json!({"op":"select","track":"keys","clip":"a"}))
        );
    }
}

#[test]
fn cancelling_track_header_resize_restores_zoom_and_scroll() {
    for cancel in [
        Event::PointerGone,
        Event::WindowFocused(false),
        Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        },
    ] {
        let mut h = Harness::in_window(false, true);
        h.desktop.workspace.track_header_width = Some(360.);
        h.frame(vec![]);
        h.canvas.tracks.zoom(1.25);
        h.frame(vec![]);
        let before = h.canvas.curve_ruler.unwrap();
        assert!(before.visible.start > 0.);
        let grip = pos2(before.left, h.viewport.top() + 52.);
        let moved = grip - vec2(240., 0.);
        assert_eq!(h.button(grip, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(moved)]), None);
        assert_eq!(h.canvas.curve_ruler.unwrap().left, moved.x);
        assert_eq!(h.frame(vec![cancel]), None);
        assert_eq!(h.canvas.curve_ruler.unwrap().left, before.left);
        assert_eq!(h.button(moved, false), None);
        assert_eq!(h.canvas.curve_ruler.unwrap().visible, before.visible);
        assert_eq!(h.desktop.workspace.track_header_width, Some(360.));
    }
}

#[test]
fn track_header_width_round_trips_clamps_temporarily_and_honors_reset_bindings() {
    for bound in [true, false] {
        let mut h = Harness::new(false);
        let automatic = h.canvas.curve_ruler.unwrap().left;
        let mut layout = h.desktop.workspace.clone();
        layout.track_header_width = Some(360.);
        h.desktop.layouts.insert("Wide".into(), layout);
        if !bound {
            h.desktop.mouse_bindings.clear();
        }
        h.desktop = crate::Desktop::load(serde_json::to_value(&h.desktop).unwrap()).unwrap();
        assert_eq!(h.desktop.workspace.track_header_width, None);
        h.desktop.workspace = h.desktop.layouts["Wide"].clone();
        assert_eq!(h.frame_at_width(220., vec![]), None);
        let narrow = h.canvas.curve_ruler.unwrap();
        assert!(narrow.right - narrow.left > 80.);
        assert_eq!(h.desktop.workspace.track_header_width, Some(360.));
        h.frame(vec![]);
        let left = h.canvas.curve_ruler.unwrap().left;
        assert_eq!(left, h.viewport.left() + 360.);
        let grip = pos2(left, h.viewport.top() + 100.);
        for _ in 0..2 {
            assert_eq!(h.button(grip, true), None);
            assert_eq!(h.button(grip, false), None);
        }
        assert_eq!(
            h.desktop.workspace.track_header_width,
            (!bound).then_some(360.)
        );
        assert_eq!(
            h.canvas.curve_ruler.unwrap().left,
            if bound { automatic } else { left }
        );
    }
}

//! In-memory pointer frames on the Arrangement track list and its neighbors.
use super::*;
use crate::zoom::{self, Command};

fn secondary(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn right_click(h: &mut Harness, pos: Pos2) {
    assert_eq!(h.frame(secondary(pos, true)), None);
    assert!(!h.menu_open);
    assert_eq!(h.frame(secondary(pos, false)), None);
    for _ in 0..2 {
        assert_eq!(h.frame(vec![]), None);
    }
}

fn label(h: &Harness, name: &str) -> Option<Pos2> {
    h.labels.iter().find(|(s, _)| s == name).map(|(_, p)| *p)
}

fn past_fit(h: &mut Harness) {
    h.theme.interface_animations = false;
    let panel = if h.piano { "piano" } else { "arrangement" };
    for command in [Command::Fit, Command::OutBoth] {
        zoom::queue(&h.ctx, panel, command);
        assert_eq!(h.frame(vec![]), None);
    }
}

fn add_once(h: &mut Harness, pos: Pos2) {
    right_click(h, pos);
    assert!(h.menu_open);
    assert!(h.canvas.mouse.is_null());
    for item in [
        "Duplicate track",
        "Delete track",
        "Add clip",
        "Reset loop range",
    ] {
        assert!(label(h, item).is_none(), "{item} at {pos:?}");
    }
    let add = label(h, "Add track").expect("Missing Add track in the blank track list");
    assert_eq!(h.frame(vec![Event::PointerMoved(add)]), None);
    assert_eq!(h.button(add, true), None);
    assert_eq!(
        h.button(add, false),
        Some(json!({"op":"edit_track","revision":h.doc.revision,"action":"add"}))
    );
    for _ in 0..3 {
        assert_eq!(h.frame(vec![]), None);
        assert!(!h.menu_open);
    }
}

#[test]
fn blank_headers_above_and_below_tracks_add_once_past_fit() {
    for above in [true, false] {
        let mut h = Harness::in_window(false, above);
        h.doc.revision = 17;
        h.desktop.workspace.track_header_width = Some(320.);
        past_fit(&mut h);
        let pos = h.viewport.min + vec2(240., if above { 35. } else { 290. });
        assert_eq!(h.button(pos, true), None);
        assert_eq!(h.button(pos, false), None);
        assert!(h.canvas.track_drag.is_none() && h.canvas.marquee.is_none());
        add_once(&mut h, pos);
    }
}

#[test]
fn default_space_below_tracks_and_a_project_without_tracks_add_once() {
    for empty in [false, true] {
        let mut h = Harness::new(false);
        if empty {
            h.doc.project.as_mut().unwrap().tracks.clear();
            h.status.track = None;
            h.status.clip = None;
            h.doc.revision += 1;
            assert_eq!(h.frame(vec![]), None);
        }
        let pos = h.viewport.min + vec2(65., if empty { 37. } else { 235. });
        add_once(&mut h, pos);
    }
}

#[test]
fn menu_uses_effective_shortcuts_and_preserves_selected_notes_on_cancel() {
    let mut h = Harness::new(false);
    h.canvas.select_all(&h.doc, &h.status);
    let bindings = serde_json::from_value(json!([
        {"key":"ctrl+k t","command":Action::AddTrack.id(),"when":"arrangementFocus"},
        {"key":"shift+x","command":Action::AddTrack.id(),"when":"pianoRollFocus"}
    ]))
    .unwrap();
    let view = json!({"arrangementFocus":true,"pianoRollFocus":false});
    h.hints = crate::actions::Shortcuts::new(vec![bindings], &view).hints();
    let pos = h.viewport.min + vec2(65., 235.);
    right_click(&mut h, pos);
    assert!(label(&h, "Add track").is_some());
    assert!(label(&h, "ctrl+k t").is_some());
    assert!(label(&h, "shift+x").is_none());
    h.hints = Hints::default();
    assert_eq!(h.frame(vec![]), None);
    assert!(label(&h, "Add track").is_some());
    assert!(label(&h, "ctrl+k t").is_none());
    let escape = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert_eq!(h.frame(vec![escape]), None);
    assert_eq!(h.frame(vec![]), None);
    assert!(!h.menu_open);
    assert_eq!(
        h.canvas.context(&h.doc, &h.status)["note_ids"],
        json!(["note-0", "note-1"])
    );
}

#[test]
fn cancelled_or_stale_secondary_press_cannot_open_the_menu() {
    for cancel in [
        Some(Event::WindowFocused(false)),
        Some(Event::PointerGone),
        None,
    ] {
        let mut h = Harness::new(false);
        let pos = h.viewport.min + vec2(65., 235.);
        assert_eq!(h.frame(secondary(pos, true)), None);
        if let Some(event) = cancel {
            assert_eq!(h.frame(vec![event]), None);
        } else {
            h.doc.revision += 1;
        }
        assert_eq!(h.frame(secondary(pos, false)), None);
        assert!(!h.menu_open);
    }
}

#[test]
fn grid_margins_scrollbars_divider_and_piano_margins_stay_inert() {
    let mut h = Harness::new(false);
    past_fit(&mut h);
    let divider = h.point(0., 35.);
    let center = h.viewport.center();
    for pos in [
        divider - vec2(2., 0.),
        pos2(center.x, divider.y),
        pos2(center.x, h.viewport.bottom() - 30.),
        pos2(divider.x + 20., center.y),
        pos2(divider.x + 20., h.viewport.top() + 12.),
        pos2(h.viewport.right() - zoom::BAR * 0.5, center.y),
        pos2(center.x, h.viewport.bottom() - zoom::BAR * 0.5),
    ] {
        right_click(&mut h, pos);
        assert!(!h.menu_open, "{pos:?}");
    }
    let mut piano = Harness::new(true);
    past_fit(&mut piano);
    for x in [12., 280.] {
        let pos = piano.viewport.min + vec2(x, 30.);
        right_click(&mut piano, pos);
        assert!(!piano.menu_open && piano.canvas.piano_input.is_none());
    }
}

#[test]
fn rebound_empty_lane_click_only_creates_a_clip_in_a_real_lane() {
    let mut h = Harness::new(false);
    h.desktop.mouse_bindings = serde_json::from_value(json!([
        {"id":"create","key":"right","command":"clip.create_at_pointer","when":"mouseTarget == empty_lane"}
    ]))
    .unwrap();
    let blank = h.viewport.min + vec2(65., 235.);
    add_once(&mut h, blank);
    let lane = h.point(9., 53.);
    assert_eq!(h.frame(secondary(lane, true)), None);
    let edit = h.frame(secondary(lane, false)).unwrap();
    assert_eq!(edit["op"], "edit_clip");
    assert_eq!(edit["action"], "add");
    assert_eq!(edit["track"], "keys");
    assert!(!h.menu_open);
}

#[test]
fn occupied_headers_and_the_ruler_keep_their_own_menus() {
    for (x, y, item) in [
        (65., 37., "Duplicate track"),
        (350., 12., "Reset loop range"),
    ] {
        let mut h = Harness::new(false);
        let pos = h.viewport.min + vec2(x, y);
        right_click(&mut h, pos);
        assert!(label(&h, item).is_some());
        if item == "Duplicate track" {
            assert!(label(&h, "Add track").is_none());
        }
    }
}

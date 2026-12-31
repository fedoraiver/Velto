//! Real timeline surfaces and context menus with in-memory pointer events.
use super::*;
use PointerButton::{Primary, Secondary};

mod popup_retarget;
mod ruler;

#[test]
fn ara_menu_targets_the_hit_media_uid_without_selecting_or_starting_a_device() {
    for detached in [false, true] {
        let mut h = editor(false, detached);
        let point = h.point(4.5, 53.);
        assert!(h.click(point, Secondary, Modifiers::NONE).is_none());
        h.frame(vec![]);
        assert!(h.menu_open && !h.labels.iter().any(|(s, _)| s == "ARA editor…"));

        let mut h = editor(false, detached);
        (h.doc, h.status) = crate::media::tests::document();
        h.status.clip = Some("right".into());
        h.frame(vec![]);
        let point = h.point(4.5, 53.);
        assert!(h.click(point, Secondary, Modifiers::NONE).is_none());
        for _ in 0..2 {
            assert!(h.frame(vec![]).is_none());
        }
        let pos = h.labels.iter().find(|(s, _)| s == "ARA editor…").unwrap().1;
        h.frame(vec![Event::PointerMoved(pos)]);
        assert!(h.click(pos, Primary, Modifiers::NONE).is_none());
        assert_eq!(
            crate::ara::take_target(&h.ctx, &h.doc).as_deref(),
            Some("original:take")
        );
        assert_eq!(h.status.clip.as_deref(), Some("right"));
    }
}

fn editor(piano: bool, detached: bool) -> Harness {
    let mut h = Harness::in_window(piano, detached);
    h.desktop.mouse_bindings = serde_json::from_value(json!([
        {"id":"create","key":"left","command":"note.create_at_pointer",
         "when":"mouseTarget == empty_roll && tool == select"},
        {"id":"erase","key":"right","command":"note.delete_at_pointer",
         "when":"mouseTarget == note && (tool == select || tool == draw)"}
    ]))
    .unwrap();
    h
}

fn button(pos: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        },
    ]
}

impl Harness {
    fn click(&mut self, pos: Pos2, which: PointerButton, modifiers: Modifiers) -> Option<Value> {
        assert!(self.frame(button(pos, which, true, modifiers)).is_none());
        self.frame(button(pos, which, false, modifiers))
    }

    fn choose(&mut self, label: &str) -> Value {
        assert!(self.menu_open);
        self.frame(vec![]);
        self.frame(vec![]);
        let (_, point) = self
            .labels
            .iter()
            .find(|(text, _)| text == label)
            .unwrap_or_else(|| panic!("Missing menu item {label} in {:?}", self.labels));
        let point = *point;
        self.frame(vec![Event::PointerMoved(point)]);
        self.click(point, Primary, Modifiers::NONE)
            .expect("The menu item should submit an edit")
    }
}

#[test]
fn roll_clicks_create_and_delete_only_the_hit_occurrence_in_both_windows() {
    for detached in [false, true] {
        for tool in [Tool::Select, Tool::Draw] {
            let mut h = editor(true, detached);
            assert!(!h.canvas.gestures.right_erase);
            assert_eq!(h.canvas.tool, Tool::Select);
            h.canvas.tool = tool;
            let empty = h.point(2.1, h.middle_c());
            let note = h.point(1.2, h.middle_c());
            let add = h.click(empty, Primary, Modifiers::NONE).unwrap();
            assert_eq!(add["op"], "edit_note");
            assert_eq!(add["action"], "add");
            assert_eq!(add["midi"], 60);
            assert_eq!(add["start"], 2.);
            assert!(h.frame(vec![]).is_none());
            assert!(h.click(note, Primary, Modifiers::NONE).is_none());
            assert!(h.canvas.selected_note(&h.doc, &h.status).is_none());
            assert!(h.frame(vec![Event::PointerMoved(empty)]).is_none());
            assert!(h.canvas.delete_notes(&h.doc, &h.status).is_none());
            h.canvas.select_all(&h.doc, &h.status);
            let remove = h.click(note, Secondary, Modifiers::NONE).unwrap();
            assert_eq!(
                remove,
                json!({"op":"edit_note","revision":3,"action":"delete",
                "track":"keys","clip":"a","note_id":"note-1"})
            );
            assert!(!h.menu_open);
            assert!(h.frame(vec![]).is_none());
            assert!(h.click(note, Secondary, Modifiers::NONE).is_none());
            assert!(!h.menu_open);
            let other = h.point(0.2, h.middle_c());
            assert_eq!(
                h.click(other, Secondary, Modifiers::NONE).unwrap()["note_id"],
                "note-0"
            );
        }
    }
}

#[test]
fn unbound_secondary_clicks_open_usable_menus_in_both_windows() {
    for detached in [false, true] {
        let mut h = editor(true, detached);
        let empty = h.point(2.2, h.middle_c());
        assert!(h.click(empty, Secondary, Modifiers::NONE).is_none());
        assert_eq!(h.choose("Add note")["action"], "add");

        let mut h = editor(true, detached);
        let note = h.point(0.2, h.middle_c());
        assert!(h.click(note, Secondary, Modifiers::SHIFT).is_none());
        assert_eq!(h.choose("Duplicate notes")["note_id"], "note-0");

        let mut h = editor(true, detached);
        h.desktop.mouse_bindings.clear();
        assert_eq!(
            h.click(empty, Primary, Modifiers::NONE).unwrap()["op"],
            "seek"
        );
        assert!(h.click(note, Secondary, Modifiers::NONE).is_none());
        assert_eq!(h.choose("Delete notes")["note_id"], "note-0");
    }
}

#[test]
fn piano_hover_menu_copy_and_cut_use_the_clicked_note_only_for_the_menu_action() {
    for action in [Action::CopyNotes, Action::CutNotes] {
        let mut h = Harness::new(true);
        h.desktop.mouse_bindings.clear();
        let note = h.point(0.2, h.middle_c());
        assert_eq!(h.click(note, Secondary, Modifiers::NONE), None);
        assert!(h.menu_open);
        h.frame(vec![]);
        h.frame(vec![]);
        let item = h
            .labels
            .iter()
            .find(|(text, _)| text == action.name())
            .unwrap()
            .1;
        assert_eq!(h.frame(vec![Event::PointerMoved(item)]), None);
        assert!(h.canvas.delete_notes(&h.doc, &h.status).is_none());
        assert_eq!(h.click(item, Primary, Modifiers::NONE), None);
        assert_eq!(h.canvas.note_action.take(), Some(action));
        let mut studio = crate::Studio {
            canvas: h.canvas,
            state: h.status.clone(),
            views: vec![json!({
                "window":"main","windowFocus":true,"textInputFocus":false,"terminalFocus":false,
                "panel":"piano","revision":h.doc.revision,"track":"keys","clip":"a","note_ids":[]
            })],
            ..Default::default()
        };
        let request = studio.execute(action, &h.doc, &h.ctx).unwrap();
        assert_eq!(request["id"], action.id());
        assert_eq!(request["selection"]["note_ids"], json!(["note-0"]));
        h.canvas = std::mem::take(&mut studio.canvas);
        h.frame(vec![Event::PointerGone]);
        assert!(h.canvas.clipboard_note(&h.doc, &h.status).is_none());
        assert!(h.canvas.delete_notes(&h.doc, &h.status).is_none());
    }
}

#[test]
fn rebound_double_right_waits_for_the_same_note_and_window() {
    for detached in [false, true] {
        let mut h = editor(true, detached);
        let row = &mut h.desktop.mouse_bindings[1];
        row.key = "alt+double_right".into();
        row.when = "mouseTarget == note && window == detached:piano".into();
        let note = h.point(0.2, h.middle_c());
        assert!(h.click(note, Secondary, Modifiers::ALT).is_none());
        assert_eq!(h.menu_open, !detached);
        if detached {
            assert_eq!(
                h.click(note, Secondary, Modifiers::ALT).unwrap()["note_id"],
                "note-0"
            );
            assert!(!h.menu_open);
        }
    }
}

#[test]
fn roll_click_bindings_leave_drags_cancellation_keys_and_velocity_alone() {
    let mut h = editor(true, false);
    let note = h.point(0.2, h.middle_c());
    let empty = h.point(2.1, h.middle_c());
    let end = h.point(2.95, h.middle_c());
    assert!(h.button(empty, true).is_none());
    h.frame(vec![Event::PointerMoved(end)]);
    assert!(h.button(end, false).is_none());
    h.canvas.tool = Tool::Draw;
    assert_eq!(h.drag(empty, end)["length"], 1.);
    assert_eq!(h.drag(note, h.point(0.7, h.middle_c()))["action"], "update");
    for event in [
        Event::PointerMoved(empty),
        Event::PointerGone,
        Event::WindowFocused(false),
    ] {
        assert!(
            h.frame(button(note, Secondary, true, Modifiers::NONE))
                .is_none()
        );
        assert!(h.frame(vec![event]).is_none());
        assert!(
            h.frame(button(note, Secondary, false, Modifiers::NONE))
                .is_none()
        );
        assert!(!h.menu_open);
    }
    h.frame(button(note, Secondary, true, Modifiers::NONE));
    h.doc.revision += 1;
    assert!(
        h.frame(button(note, Secondary, false, Modifiers::NONE))
            .is_none()
    );
    for p in [
        h.point(1., h.viewport.height() - 32.),
        h.viewport.min + vec2(12., h.middle_c()),
    ] {
        let mut h = editor(true, false);
        h.canvas.gestures.right_erase = true;
        assert!(h.click(p, Secondary, Modifiers::NONE).is_none());
        assert!(h.menu_open);
        assert!(h.canvas.piano_input.is_none());
    }
}

#[test]
fn arrangement_secondary_clicks_are_independent_of_roll_bindings() {
    let mut h = editor(false, false);
    let clip = h.point(4.5, 53.);
    assert!(h.click(clip, Secondary, Modifiers::NONE).is_none());
    assert_eq!(h.choose("Duplicate clip")["action"], "duplicate");

    let mut h = editor(false, false);
    h.canvas.gestures.right_erase = true;
    assert_eq!(
        h.click(clip, Secondary, Modifiers::NONE).unwrap()["action"],
        "delete"
    );
    h.desktop.mouse_bindings.push(crate::actions::Binding {
        key: "right".into(),
        command: "clip.open_piano".into(),
        when: "mouseTarget == midi_clip".into(),
        ..Default::default()
    });
    assert_eq!(
        h.click(clip, Secondary, Modifiers::NONE).unwrap()["op"],
        "select"
    );
    assert!(!h.menu_open);
}

#[test]
fn shipped_preset_gestures_reach_the_roll_after_settings_reload() {
    use Modifiers as M;
    use Tool::{Draw, Select};
    for detached in [false, true] {
        for (preset, tool, mods, button, double, action) in [
            ("fl_studio", Select, M::NONE, Primary, false, "add"),
            ("fl_studio", Select, M::NONE, Secondary, false, "delete"),
            ("cubase", Select, M::ALT, Primary, false, "add"),
            ("live", Draw, M::NONE, Primary, false, "delete"),
            ("reaper", Select, M::NONE, Primary, true, "delete"),
            ("studio_one", Select, M::NONE, Primary, true, "delete"),
            ("pro_tools", Draw, M::ALT, Primary, false, "delete"),
            ("logic_pro", Select, M::CTRL, Primary, false, "add"),
            ("bitwig", Select, M::NONE, Primary, true, "add"),
        ] {
            let mut h = Harness::in_window(true, detached);
            h.desktop.mouse_bindings = h.desktop.keymaps.switch_mouse(preset).unwrap();
            h.desktop = crate::Desktop::load(json!(h.desktop)).unwrap();
            assert!(!h.canvas.gestures.right_erase);
            h.canvas.tool = tool;
            let p = h.point(if action == "delete" { 1.2 } else { 2.1 }, h.middle_c());
            if double {
                let first = h.click(p, button, mods);
                assert!(first.is_none_or(|v| v["op"] == "seek"), "{preset}");
            }
            let edit = h
                .click(p, button, mods)
                .unwrap_or_else(|| panic!("Missing {action} for {preset}, detached={detached}"));
            assert_eq!(edit["op"], "edit_note", "{preset}");
            assert_eq!(edit["action"], action, "{preset}");
            if action == "delete" {
                assert_eq!(edit["note_id"], "note-1", "{preset}");
            } else {
                assert_eq!(edit["midi"], 60, "{preset}");
            }
            assert!(!h.menu_open && h.frame(vec![]).is_none(), "{preset}");
        }
    }
}

#[test]
fn fl_empty_click_clears_explicit_notes_before_creation() {
    for detached in [true, false] {
        for boxed in [false, true] {
            let mut h = Harness::in_window(true, detached);
            h.desktop.mouse_bindings = h.desktop.keymaps.switch_mouse("fl_studio").unwrap();
            h.desktop = crate::Desktop::load(json!(h.desktop)).unwrap();
            let y = h.middle_c();
            if boxed {
                let a = h.point(0.1, y - 20.);
                let b = h.point(2.1, y + 20.);
                assert_eq!(h.button(a, true), None);
                assert_eq!(h.frame(vec![Event::PointerMoved(b)]), None);
                assert_eq!(h.button(b, false), None);
            } else {
                h.canvas.select_all(&h.doc, &h.status);
            }
            assert!(h.canvas.selected_note(&h.doc, &h.status).is_some());
            let empty = h.point(2.65, y);
            assert_eq!(h.click(empty, Primary, Modifiers::NONE), None);
            assert!(h.canvas.selected_note(&h.doc, &h.status).is_none());
            for _ in 0..40 {
                assert_eq!(h.frame(vec![]), None);
            }
            assert_eq!(
                h.click(empty, Primary, Modifiers::NONE).unwrap()["action"],
                "add"
            );
        }
    }
}

#[test]
fn roll_menu_select_all_and_deselect_leave_the_open_clip_untouched() {
    for detached in [false, true] {
        let mut h = Harness::in_window(true, detached);
        let empty = h.point(2.7, h.middle_c());
        for (label, selected) in [("Select all notes", true), ("Deselect notes", false)] {
            assert_eq!(h.click(empty, Secondary, Modifiers::NONE), None);
            h.frame(vec![]);
            h.frame(vec![]);
            let point = h.labels.iter().find(|(text, _)| text == label).unwrap().1;
            h.frame(vec![Event::PointerMoved(point)]);
            assert_eq!(h.click(point, Primary, Modifiers::NONE), None);
            h.frame(vec![Event::PointerMoved(empty)]);
            assert_eq!(
                h.canvas.selected_note(&h.doc, &h.status).is_some(),
                selected
            );
            assert!(h.status.clip.is_some());
        }
    }
}

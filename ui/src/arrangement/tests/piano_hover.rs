//! Local egui events, paint commands and outgoing requests only.
use super::*;
use crate::layout::{Op, Panel};

mod handoff;

fn note_paint(h: &Harness, pos: Pos2) -> (Color32, Stroke) {
    let mut fill = None;
    let mut stroke = Stroke::NONE;
    for shape in &h.shapes {
        if let Shape::Rect(r) = &shape.shape
            && r.rect.contains(pos)
            && (r.rect.height() - (h.theme.piano_row - h.theme.canvas.note_gap)).abs() < 0.1
        {
            if r.fill != Color32::TRANSPARENT {
                fill = Some(r.fill);
            }
            if r.stroke.width > 0. {
                stroke = r.stroke;
            }
        }
    }
    (fill.expect("The note should be visible"), stroke)
}

#[test]
fn hover_tracks_the_current_note_without_painting_selecting_or_editing() {
    for detached in [false, true] {
        let mut h = Harness::in_window(true, detached);
        h.canvas.gestures.audition_edits = true;
        let a = h.point(0.2, h.middle_c());
        let b = h.point(1.2, h.middle_c());
        let edge = h.point(2., h.middle_c()) - vec2(3., 0.);
        let before = [a, b].map(|p| note_paint(&h, p));
        for tool in [Tool::Select, Tool::Draw, Tool::Erase] {
            h.canvas.tool = tool;
            for (pos, id) in [(a, "note-0"), (b, "note-1"), (edge, "note-1")] {
                assert_eq!(h.frame(vec![Event::PointerMoved(pos)]), None);
                assert_eq!(h.frame(vec![]), None);
                assert!(h.canvas.piano_input.is_none());
                assert_eq!([a, b].map(|p| note_paint(&h, p)), before);
                assert!(h.canvas.selected_note(&h.doc, &h.status).is_none());
                let context = h.canvas.context(&h.doc, &h.status);
                assert_eq!(context["mouse"]["note_id"], id);
                assert_eq!(context["note_ids"], json!([id]));
                assert!(context["range"].is_null());
                for cmd in [
                    h.canvas.delete(&h.doc, &h.status),
                    h.canvas.duplicate(&h.doc, &h.status),
                    h.canvas.transpose(&h.doc, &h.status, 1),
                    h.canvas.quantize(&h.doc, &h.status, 0.25),
                ] {
                    let cmd = cmd.unwrap();
                    assert_eq!(cmd["op"], "edit_note");
                    assert_eq!(cmd["revision"], h.doc.revision);
                    assert_eq!(cmd["note_id"], id);
                }
                let split = h.canvas.split_notes(&h.doc, &h.status, 0.25).unwrap();
                assert_eq!(split["edits"][0]["note_ids"], json!([id]));
            }
            for event in [
                Event::PointerMoved(h.point(2.7, h.middle_c())),
                Event::PointerGone,
                Event::WindowFocused(false),
            ] {
                assert_eq!(h.frame(vec![Event::PointerMoved(a)]), None);
                assert_eq!(h.frame(vec![event]), None);
                let context = h.canvas.context(&h.doc, &h.status);
                assert_eq!(context["note_ids"], json!([]));
                assert!(context["mouse"]["note_id"].is_null());
                assert!(h.canvas.delete(&h.doc, &h.status).is_none());
                assert!(h.canvas.duplicate(&h.doc, &h.status).is_none());
                assert!(h.canvas.transpose(&h.doc, &h.status, 1).is_none());
            }
        }
    }
}

#[test]
fn explicit_selections_highlight_notes_and_outside_hover_cannot_replace_the_group() {
    let mut h = Harness::new(true);
    let clip = &mut h.doc.project.as_mut().unwrap().tracks[0].clips[0];
    let mut third = clip.notes[0].clone();
    third.id = "note-2".into();
    third.start = 2.5;
    clip.notes.push(third);
    h.frame(vec![]);
    let y = h.middle_c();
    let a = h.point(0.2, y);
    let b = h.point(1.2, y);
    let c = h.point(2.7, y);
    let before = [a, b, c].map(|p| note_paint(&h, p));
    assert_eq!(h.button(a, true), None);
    assert_eq!(h.button(a, false), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(c)]), None);
    assert_eq!(
        h.canvas.delete_notes(&h.doc, &h.status).unwrap()["note_id"],
        "note-2"
    );
    assert_eq!([a, b, c].map(|p| note_paint(&h, p)), before);
    h.canvas.select_all(&h.doc, &h.status);
    h.frame(vec![Event::PointerGone]);
    for pos in [a, b, c] {
        assert_eq!(
            note_paint(&h, pos),
            (h.theme.feedback(), Stroke::new(1., h.theme.text))
        );
    }
    assert_eq!(
        h.canvas.delete(&h.doc, &h.status).unwrap()["note_ids"],
        json!(["note-0", "note-1", "note-2"])
    );
    let from = h.point(0.1, y - 20.);
    let to = h.point(2.1, y + 20.);
    assert_eq!(h.button(from, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    assert_eq!(h.button(to, false), None);
    let group = json!(["note-0", "note-1"]);
    let range = h.canvas.context(&h.doc, &h.status)["range"].clone();
    assert!(range.is_object());
    for event in [
        Event::PointerMoved(b),
        Event::PointerMoved(c),
        Event::PointerGone,
        Event::WindowFocused(false),
    ] {
        assert_eq!(h.frame(vec![event]), None);
        for pos in [a, b] {
            assert_eq!(
                note_paint(&h, pos),
                (h.theme.feedback(), Stroke::new(1., h.theme.text))
            );
        }
        assert_eq!(note_paint(&h, c), before[2]);
        let view = h.canvas.context(&h.doc, &h.status);
        assert_eq!(view["range"], range);
        assert_eq!(view["note_ids"], group);
        assert_eq!(
            h.canvas.delete(&h.doc, &h.status).unwrap()["note_ids"],
            group
        );
        assert_eq!(
            h.canvas.duplicate(&h.doc, &h.status).unwrap()["note_ids"],
            group
        );
        assert_eq!(
            h.canvas.transpose(&h.doc, &h.status, 1).unwrap()["note_ids"],
            group
        );
    }
    // Previewing a different note and cancelling must preserve the group.
    assert_eq!(h.button(c, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(b)]), None);
    assert_eq!(h.frame(vec![Event::PointerGone]), None);
    assert_eq!(h.button(b, false), None);
    assert_eq!(h.canvas.context(&h.doc, &h.status)["range"], range);
    let edit = h.drag(b, b + vec2(0., -h.theme.piano_row));
    assert_eq!(edit["note_ids"], json!(["note-1", "note-0"]));
    assert_eq!(edit["midi"], 61);
    assert_eq!(h.canvas.context(&h.doc, &h.status)["note_ids"], group);
}

#[test]
fn revision_and_placement_changes_invalidate_hover_and_cancel_drag() {
    let mut h = Harness::new(true);
    let a = h.point(0.2, h.middle_c());
    let b = h.point(1.2, h.middle_c());
    assert_eq!(h.frame(vec![Event::PointerMoved(a)]), None);
    assert_eq!(
        h.canvas.delete_notes(&h.doc, &h.status).unwrap()["note_id"],
        "note-0"
    );
    let mut other = h.status.clone();
    other.clip = None;
    assert!(h.canvas.delete_notes(&h.doc, &other).is_none());
    let clip = &mut h.doc.project.as_mut().unwrap().tracks[0].clips[0];
    clip.uid = "replacement".into();
    assert!(h.canvas.delete_notes(&h.doc, &h.status).is_none());
    assert_eq!(h.frame(vec![Event::PointerMoved(b)]), None);
    h.doc.revision += 1;
    assert!(h.canvas.delete_notes(&h.doc, &h.status).is_none());
    assert_eq!(h.button(a, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(b)]), None);
    h.doc.revision += 1;
    h.doc.project.as_mut().unwrap().tracks[0].clips[0]
        .notes
        .clear();
    assert_eq!(h.button(b, false), None);
    assert!(h.canvas.delete_notes(&h.doc, &h.status).is_none());
}

#[test]
fn bindings_and_clipboard_use_the_current_pointer_before_the_panel_draws() {
    for detached in [false, true] {
        let h = Harness::in_window(true, detached);
        let a = h.point(0.2, h.middle_c());
        let b = h.point(1.2, h.middle_c());
        let empty = h.point(3., h.middle_c());
        let mut studio = crate::Studio {
            canvas: h.canvas,
            state: h.status,
            ..Default::default()
        };
        let (panel, window) = if detached {
            studio.desktop.workspace.apply(Op::Detach(Panel::Piano));
            (Panel::Piano, "detached:piano")
        } else {
            // The user last clicked in Arrangement. No press in the roll is required.
            (Panel::Arrangement, "main")
        };
        let frame = |studio: &mut crate::Studio, events| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 330.))),
                events,
                ..Default::default()
            };
            if detached {
                input.viewport_id = panel.viewport();
                input
                    .viewports
                    .insert(input.viewport_id, Default::default());
            }
            let mut request = None;
            let mut output = h.ctx.run_ui(input, |ui| {
                studio.views.clear();
                let action = studio.shortcut(ui.ctx(), &h.doc, panel, window);
                assert_eq!(
                    studio.canvas.piano(
                        ui,
                        &h.doc,
                        &studio.state,
                        false,
                        &mut Theme::default(),
                        0.25,
                        &studio.extensions.hints
                    ),
                    None
                );
                request = action.and_then(|a| studio.execute(a, &h.doc, ui.ctx()));
            });
            output.textures_delta.clear();
            request
        };
        let press = |pos, key| {
            let key_event = |pressed| Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            vec![Event::PointerMoved(pos), key_event(true), key_event(false)]
        };
        let copy = |pos| {
            vec![
                Event::PointerMoved(pos),
                Event::ModifiersChanged(Modifiers::CTRL),
                Event::Copy,
            ]
        };
        let deleted = frame(&mut studio, press(a, Key::Delete)).unwrap();
        assert_eq!(deleted["op"], "edit_note");
        assert_eq!(deleted["note_id"], "note-0");
        let copied = frame(&mut studio, copy(b)).unwrap();
        assert_eq!(copied["id"], "note.copy");
        assert_eq!(copied["selection"]["note_ids"], json!(["note-1"]));
        assert_eq!(studio.views[0]["mouse"]["note_id"], "note-1");
        assert_eq!(frame(&mut studio, copy(empty)), None);
        assert_eq!(studio.views[0]["notesSelected"], false);
        assert_eq!(frame(&mut studio, press(empty, Key::Delete)), None);
        let mut lost = press(a, Key::Delete);
        lost[0] = Event::PointerGone;
        assert_eq!(frame(&mut studio, lost), None);
        assert_eq!(studio.views[0]["note_ids"], json!([]));
        studio.desktop.keys = vec![crate::actions::Binding {
            key: "f9".into(),
            command: "velto.up".into(),
            when: "pianoRollFocus && notesSelected".into(),
            ..Default::default()
        }];
        assert_eq!(frame(&mut studio, press(b, Key::Delete)), None);
        let transpose = frame(&mut studio, press(a, Key::F9)).unwrap();
        assert_eq!(transpose["note_id"], "note-0");
        assert_eq!(transpose["midi"], 61);
        studio.canvas.select_all(&h.doc, &studio.state);
        let batch = frame(&mut studio, press(b, Key::F9)).unwrap();
        assert_eq!(batch["note_ids"], json!(["note-0", "note-1"]));
        studio.desktop.keys.clear();
        assert_eq!(frame(&mut studio, press(a, Key::F9)), None);
    }
}

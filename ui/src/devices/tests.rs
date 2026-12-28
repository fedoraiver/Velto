//! In-memory controls only. No Remote, WebSocket or hardware.
use super::*;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

fn click(editor: &mut Editor, status: &Status, label: &str) -> Value {
    let ctx = Context::default();
    let mut request = None;
    let mut frame = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(740., 850.))),
                ..Default::default()
            },
            |ui| {
                let cmd = editor.draw(ui, status, None, false);
                if cmd.is_some() {
                    request = cmd;
                }
            },
        );
        output.textures_delta.clear();
        output.shapes
    };
    frame(vec![]);
    let pos = frame(vec![])
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing '{label}'"));
    for pressed in [true, false] {
        frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    request.unwrap_or_default()
}

#[test]
fn refresh_and_apply_are_explicit_and_preserve_draft_edits() {
    let mut editor = Editor::default();
    let mut status = Status::default();
    assert_eq!(
        click(&mut editor, &status, "Refresh devices"),
        json!({"op":"list_audio_devices"})
    );
    editor.receive(
        "list_audio_devices",
        &json!({"ok":true,"result":{"outputs":[],"inputs":[],"warnings":["Unavailable"]}}),
    );
    assert_eq!(editor.list.as_ref().unwrap().warnings, ["Unavailable"]);
    assert!(click(&mut editor, &status, "Buffer size").is_null());
    assert_eq!(editor.draft.buffer_frames, Some(256));
    assert_eq!(
        click(&mut editor, &status, "Apply devices"),
        json!({"op":"configure_audio","settings":editor.draft})
    );
    editor.receive(
        "configure_audio",
        &json!({"ok":false,"error":"Changed on disk"}),
    );
    assert_eq!(editor.error.as_deref(), Some("Changed on disk"));
    status.devices.settings.output = Some("different".into());
    editor.sync(&status.devices.settings);
    assert_eq!(editor.draft, status.devices.settings);
}

#[test]
fn armed_controls_only_send_the_displayed_track_and_input() {
    let mut editor = Editor::default();
    let mut status = Status::default();
    status.devices.input_allowed = true;
    status.devices.settings.input = Some("selected".into());
    status.devices.armed_track = Some("track-2".into());
    assert_eq!(
        click(&mut editor, &status, "Monitor through track"),
        json!({"op":"set_audio_input","armed":true,"monitor":true,"input":"selected","track":"track-2"})
    );
    status.devices.monitoring = true;
    assert_eq!(
        click(&mut editor, &status, "Disarm"),
        json!({"op":"set_audio_input","armed":false})
    );
    assert_ne!(tr(true, "Arm input"), "Arm input");
}

//! In-memory controls only. No Remote, WebSocket or hardware.
use super::*;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

fn click(editor: &mut Editor, status: &Status, project: Option<&Project>, label: &str) -> Value {
    let ctx = Context::default();
    let mut frame = |events| {
        let mut request = None;
        let mut output = ctx.run_ui(
            RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(740., 850.))),
                ..Default::default()
            },
            |ui| request = editor.draw(ui, status, project, false),
        );
        output.textures_delta.clear();
        (output.shapes, request)
    };
    assert!(frame(vec![]).1.is_none());
    let (shapes, request) = frame(vec![]);
    assert!(request.is_none());
    let pos = shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing '{label}'"));
    let button = |pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    assert!(frame(button(true)).1.is_none());
    frame(button(false)).1.unwrap_or_default()
}

#[test]
fn refresh_and_apply_are_explicit_and_preserve_draft_edits() {
    let mut editor = Editor::default();
    let mut status = Status::default();
    assert_eq!(
        click(&mut editor, &status, None, "Refresh devices"),
        json!({"op":"list_audio_devices"})
    );
    editor.receive(
        "list_audio_devices",
        &json!({"ok":true,"result":{"outputs":[],"inputs":[],"warnings":["Unavailable"]}}),
    );
    assert_eq!(editor.list.as_ref().unwrap().warnings, ["Unavailable"]);
    assert!(click(&mut editor, &status, None, "Buffer size").is_null());
    assert_eq!(editor.draft.buffer_frames, Some(256));
    assert_eq!(
        click(&mut editor, &status, None, "Apply devices"),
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
fn permitted_input_arms_without_recording_permission() {
    let mut editor = Editor::default();
    let project: Project = serde_json::from_value(json!({
        "id":"demo","id_persisted":true,"title":"Demo","tempo":120,"meter":[4,4],"bars":4,"sections":[],
        "tracks":[{"id":"keys","name":"Keys","color":[80,90,100],"line":1,"sound":"sine",
            "gain_db":-6.0,"pan":0.0,"mute":false,"solo":false,"clips":[]}]
    }))
    .unwrap();
    let mut status = Status {
        track: Some("keys".into()),
        ..Default::default()
    };
    status.devices.settings.input = Some("sample-input".into());
    assert!(
        click(
            &mut editor,
            &status,
            Some(&project),
            "Audio input is unavailable for this connection.",
        )
        .is_null()
    );
    status.devices.input_allowed = true;
    assert_eq!(
        click(&mut editor, &status, Some(&project), "Arm input"),
        json!({"op":"set_audio_input","input":"sample-input","channels":[1],"track":"keys","armed":true,"monitor":false})
    );
}

#[test]
fn desktop_can_monitor_shared_input_without_owning_the_recording() {
    let mut editor = Editor::default();
    let mut status = Status::default();
    status.devices.input_allowed = true;
    status.devices.recording_allowed = true;
    status.devices.settings.input = Some("selected".into());
    status.devices.armed_track = Some("keys".into());
    let toggle =
        |editor: &mut Editor, status: &Status| click(editor, status, None, "Monitor through track");
    assert!(toggle(&mut editor, &status).is_null());
    status.devices.monitoring_shared = true;
    for enabled in [true, false] {
        assert_eq!(
            toggle(&mut editor, &status),
            json!({"op":"set_audio_input","armed":true,"monitor":enabled,"input":"selected","channels":[1],"track":"keys"})
        );
        status.devices.monitoring = enabled;
    }
    assert!(!status.devices.owns_input);
}

#[test]
fn armed_controls_only_send_the_displayed_track_and_input() {
    let mut editor = Editor::default();
    let mut status = Status::default();
    status.devices.input_allowed = true;
    status.devices.settings.input = Some("selected".into());
    status.devices.settings.input_channels = vec![6, 3];
    status.devices.armed_track = Some("track-2".into());
    assert_eq!(
        click(&mut editor, &status, None, "Monitor through track"),
        json!({"op":"set_audio_input","armed":true,"monitor":true,"input":"selected","channels":[6,3],"track":"track-2"})
    );
    status.devices.monitoring = true;
    assert_eq!(
        click(&mut editor, &status, None, "Disarm"),
        json!({"op":"set_audio_input","armed":false})
    );
    assert_ne!(tr(true, "Arm input"), "Arm input");
}

#[test]
fn physical_output_drafts_survive_rate_rejection_disconnect_and_cancel() {
    let mut editor = Editor::default();
    let mut status = Status::default();
    let project: Project = serde_json::from_value(json!({
        "id":"p_live","id_persisted":true,"title":"Silent","tempo":120,"meter":[4,4],"bars":4,"sections":[],
        "tracks":[{"id":"bus","name":"Drums","color":[80,90,100],"line":1,"sound":"sine",
            "gain_db":-6.0,"pan":0.0,"mute":false,"solo":false,"clips":[]}]
    })).unwrap();
    status.devices.settings = serde_json::from_value(json!({
        "output":"usb","output_channels":[1,2],"sample_rate":48000,
        "bus_outputs":[{"project_id":"p_live","track":"bus","channels":[7,8]}]
    }))
    .unwrap();
    editor.sync(&status.devices.settings);
    editor.receive(
        "list_audio_devices",
        &json!({"ok":true,"result":{
            "outputs":[{"id":"usb","name":"Studio","is_default":true,"default_rate":48000,
                "formats":[
                    {"channels":8,"sample_format":"f32","min_rate":48000,"max_rate":48000},
                    {"channels":4,"sample_format":"f32","min_rate":96000,"max_rate":96000}
                ]}],"inputs":[],"warnings":[]
        }}),
    );
    let apply = |editor: &mut Editor| click(editor, &status, Some(&project), "Apply devices");
    editor.draft.sample_rate = Some(96000);
    assert!(apply(&mut editor).is_null());
    assert_eq!(editor.draft.bus_outputs[0].channels, [7, 8]);
    editor.draft.bus_outputs[0].channels = vec![2];
    assert!(apply(&mut editor).is_null());
    editor.draft.bus_outputs[0].channels = vec![4, 3];
    assert_eq!(
        apply(&mut editor),
        json!({"op":"configure_audio","settings":editor.draft})
    );
    editor.receive(
        "configure_audio",
        &json!({"ok":false,"error":"Input refused"}),
    );
    editor.receive(
        "list_audio_devices",
        &json!({"ok":true,"result":{
            "outputs":[],"inputs":[],"warnings":[]
        }}),
    );
    assert!(apply(&mut editor).is_null());
    assert_eq!(editor.draft.bus_outputs[0].channels, [4, 3]);
    assert!(click(&mut editor, &status, Some(&project), "Revert").is_null());
    assert_eq!(editor.draft, status.devices.settings);
}

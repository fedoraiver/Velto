use super::*;
use egui::emath::TSTransform;
use std::collections::HashMap;

fn document() -> Document {
    let (mut doc, _) = crate::arrangement::tests::document();
    let patch = &mut doc.project.as_mut().unwrap().modulation;
    patch.nodes = vec![
        Node {
            id: "env".into(),
            source: Source::Envelope {
                track: "other".into(),
                tap: Tap::Pre,
                attack_ms: 2.,
                release_ms: 100.,
                sensitivity: 2.,
            },
        },
        Node {
            id: "osc".into(),
            source: Source::Lfo {
                waveform: Waveform::Sine,
                rate_hz: 1.,
                phase: 0.,
                amplitude: 1.,
            },
        },
    ];
    doc
}

#[test]
fn modulation_cable_uses_revision_and_does_not_commit_a_feedback_loop() {
    let mut doc = document();
    let mut editor = Editor::default();
    let command = editor
        .connect(&doc, "env", "modulator:osc:rate_hz")
        .unwrap();
    assert_eq!(command["op"], "edit_modulation");
    assert_eq!(command["revision"], doc.revision);
    doc.project.as_mut().unwrap().modulation =
        serde_json::from_value(command["modulation"].clone()).unwrap();
    assert!(
        editor
            .connect(&doc, "osc", "modulator:env:sensitivity")
            .is_none()
    );
    assert_eq!(
        editor.error.as_deref(),
        Some(velto_protocol::modulation::FEEDBACK)
    );
    let request = editor.connect(&doc, "osc", "track:keys:pan").unwrap();
    let patch: Modulation = serde_json::from_value(request["modulation"].clone()).unwrap();
    assert_eq!(patch.connections[1].target, "track:keys:pan");
    assert_eq!(
        doc.project.as_ref().unwrap().modulation.connections.len(),
        1
    );
    doc.error = Some("Invalid external edit".into());
    assert!(editor.connect(&doc, "osc", "track:keys:pan").is_none());
}

#[test]
fn modulation_drag_commits_only_on_an_enabled_matching_snapshot() {
    let rects = HashMap::from([
        (
            "modulator:env".into(),
            Rect::from_min_size(pos2(20., 40.), vec2(150., 116.)),
        ),
        (
            "modulator:osc".into(),
            Rect::from_min_size(pos2(260., 40.), vec2(150., 116.)),
        ),
        (
            "keys".into(),
            Rect::from_min_size(pos2(480., 40.), vec2(150., 240.)),
        ),
        (
            "other".into(),
            Rect::from_min_size(pos2(680., 40.), vec2(150., 240.)),
        ),
    ]);
    let from = rects["modulator:env"].right_center();
    let to = pos2(260., 86.);
    let press = |pos, pressed| Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    };
    for (edit, enabled) in [(false, true), (true, true), (false, false)] {
        let ctx = Context::default();
        let mut editor = Editor::default();
        let mut doc = document();
        let mut frame = |doc: &Document, events: Vec<Event>| {
            let mut request = None;
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 480.))),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    if !enabled {
                        ui.disable();
                    }
                    request = editor.draw(
                        ui,
                        doc,
                        &Status::default(),
                        false,
                        &rects,
                        &rects,
                        TSTransform::IDENTITY,
                        |_, _, _| false,
                    );
                },
            );
            output.textures_delta.clear();
            request
        };
        assert!(frame(&doc, vec![Event::PointerMoved(from)]).is_none());
        assert!(frame(&doc, vec![press(from, true)]).is_none());
        assert!(frame(&doc, vec![Event::PointerMoved(to)]).is_none());
        if edit {
            doc.revision += 1;
        }
        let command = frame(&doc, vec![press(to, false)]);
        if !edit && enabled {
            let command = command.unwrap();
            let link = &command["modulation"]["connections"][0];
            assert_eq!(link["source"], "env");
            assert_eq!(link["target"], "modulator:osc:rate_hz");
        } else {
            assert!(command.is_none());
        }
    }
}

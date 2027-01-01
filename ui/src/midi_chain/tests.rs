//! Headless pointer gestures over an in-memory inspection snapshot.
use super::*;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};

fn frame(ctx: &Context, doc: &Document, events: Vec<Event>) -> (egui::FullOutput, Option<Value>) {
    let mut request = None;
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 760.))),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            let track = &doc.project.as_ref().unwrap().tracks[0];
            request = inspector(ui, doc, track, false, 1.);
        },
    );
    output.textures_delta.clear();
    (output, request)
}

fn locate(output: &egui::FullOutput, text: &str) -> Option<Pos2> {
    output.shapes.iter().find_map(|s| match &s.shape {
        Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.rect.center().to_vec2()),
        _ => None,
    })
}

fn click(ctx: &Context, doc: &Document, text: &str) -> Option<Value> {
    frame(ctx, doc, vec![]);
    let (view, _) = frame(ctx, doc, vec![]);
    let pos = locate(&view, text).unwrap_or_else(|| panic!("Missing {text}"));
    let pointer = |pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    assert!(frame(ctx, doc, pointer(true)).1.is_none());
    frame(ctx, doc, pointer(false)).1
}

fn accept(doc: &mut Document, request: Value) {
    assert_eq!(request["op"], "set_midi_chain");
    assert_eq!(request["revision"], doc.revision);
    assert_eq!(request["track"], "keys");
    let rows = serde_json::from_value(request["processors"].clone()).unwrap();
    doc.project.as_mut().unwrap().tracks[0].midi_chain = rows;
    doc.revision += 1;
}

#[test]
fn midi_chain_inspector_commits_one_ordered_edit_per_click() {
    let (mut doc, _) = crate::arrangement::tests::document();
    let ctx = Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    assert!(click(&ctx, &doc, "MIDI chain").is_none());
    for option in ["Transpose", "Scale CC"] {
        assert!(click(&ctx, &doc, "Add MIDI processor").is_none());
        let request = click(&ctx, &doc, option).unwrap();
        accept(&mut doc, request);
    }
    let (view, _) = frame(&ctx, &doc, vec![]);
    assert!(locate(&view, "Pitch 60 → 72").is_some());
    assert!(locate(&view, "CC 11   100 → 50").is_some());
    let request = click(&ctx, &doc, "Later").unwrap();
    let first = &doc.project.as_ref().unwrap().tracks[0].midi_chain[0];
    assert_eq!(request["processors"][1]["id"], first.id);
    assert_eq!(request["processors"][0]["operation"]["kind"], "scale_cc");
    accept(&mut doc, request);
    let request = click(&ctx, &doc, "Bypass").unwrap();
    assert_eq!(request["processors"][0]["bypassed"], true);
    accept(&mut doc, request);
    assert!(locate(&frame(&ctx, &doc, vec![]).0, "CC 11   100 → 100").is_some());
    let request = click(&ctx, &doc, "Remove").unwrap();
    assert_eq!(request["processors"].as_array().unwrap().len(), 1);
    accept(&mut doc, request);
    let request = click(&ctx, &doc, "Clear").unwrap();
    assert_eq!(request["processors"], json!([]));
    doc.error = Some("Invalid source".into());
    assert!(click(&ctx, &doc, "Clear").is_none());
}

#[test]
fn midi_chain_motion_is_visual_only_and_stops_immediately_when_disabled() {
    let ctx = Context::default();
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        let id = Id::new("processor");
        ui.style_mut().animation_time = 0.12;
        assert_eq!(shift(ui, id, 0.).translation.y, 0.);
        assert!(shift(ui, id, 50.).translation.y < 0.);
        ui.style_mut().animation_time = 0.;
        assert_eq!(shift(ui, id, 50.).translation.y, 0.);
    });
    output.textures_delta.clear();
}

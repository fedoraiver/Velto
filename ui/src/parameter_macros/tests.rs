use super::*;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        },
    ]
}

#[test]
fn macro_slider_commits_only_the_release_and_discards_cancelled_gestures() {
    let ctx = Context::default();
    let frame = |revision: u64, events| {
        let mut result = None;
        let mut rect = Rect::NOTHING;
        let mut output = ctx.run_ui(
            RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                rect = ui
                    .push_id(revision, |ui| {
                        let (_, edit) = slider(ui, 0.25);
                        if edit.is_some() {
                            result = edit;
                        }
                    })
                    .response
                    .rect;
            },
        );
        output.textures_delta.clear();
        (rect.center(), result)
    };
    let start = frame(1, vec![]).0;
    let end = start + vec2(30., 0.);
    assert_eq!(frame(1, pointer(start, true)).1, None);
    assert_eq!(frame(1, vec![Event::PointerMoved(end)]).1, None);
    assert!(frame(1, pointer(end, false)).1.is_some_and(|v| v > 0.5));
    assert_eq!(frame(1, vec![]).1, None);
    assert_eq!(frame(1, pointer(start, true)).1, None);
    assert_eq!(frame(1, vec![Event::PointerMoved(end)]).1, None);
    assert_eq!(frame(2, pointer(end, false)).1, None);
    assert_eq!(frame(2, pointer(start, true)).1, None);
    assert_eq!(frame(2, vec![Event::PointerGone]).1, None);
    assert_eq!(frame(2, pointer(end, false)).1, None);
}

#[test]
fn binding_requests_preserve_the_descriptor_pin_and_never_claim_authority() {
    let (doc, _) = crate::arrangement::tests::document();
    let control = ParameterMacro {
        id: "space".into(),
        name: "Space".into(),
        value: 0.5,
        targets: vec![],
    };
    let field = Parameter::Gain.definition();
    let track = bind(&doc, &control, "track:keys:gain", &field, None).unwrap();
    assert_eq!(track["op"], "edit_parameter_macro");
    assert_eq!(track["revision"], doc.revision);
    assert_eq!(track["change"]["min"], -90.);
    assert!(track["change"].get("binding_id").is_none());
    let mut plugin = field;
    plugin.provider = velto_protocol::parameters::Provider::Macro;
    let pin = "a".repeat(64);
    let request = bind(&doc, &control, "plugin:fx:level", &plugin, Some(&pin)).unwrap();
    assert_eq!(request["change"]["binding_id"], pin);
    assert_eq!(request["change"]["address"], "plugin:fx:level");
    assert!(request.get("permissions").is_none());
    plugin.writable = false;
    assert!(bind(&doc, &control, "plugin:fx:level", &plugin, Some(&pin)).is_none());
}

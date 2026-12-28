use super::*;
use egui::Event;

fn studio() -> Studio {
    let mut studio = Studio {
        doc: Some(Box::new(Document {
            file: "example.velto".into(),
            revision: 7,
            source: String::new(),
            error: None,
            project: Some(velto_protocol::Project {
                media: vec![],
                id: "example".into(),
                id_persisted: false,
                time_map: Default::default(),
                curves: Default::default(),
                title: "Example".into(),
                tempo: 108.,
                meter: (4, 4),
                bars: 4,
                sections: vec![],
                tracks: vec![],
            }),
        })),
        ..Default::default()
    };
    studio
        .extensions
        .registry
        .push(json!({"id":TAP_TEMPO,"kind":"builtin","when":"hasProject"}));
    studio
}

fn frame(
    ctx: &Context,
    studio: &mut Studio,
    time: f64,
    events: Vec<Event>,
) -> (FullOutput, Option<Value>) {
    let mut request = None;
    let mut output = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1500., 840.))),
            time: Some(time),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            if let Some(cmd) = studio.draw(ui, 0) {
                request = Some(cmd);
            }
        },
    );
    output.textures_delta.clear();
    (output, request)
}

fn position(output: &FullOutput, label: &str) -> Pos2 {
    output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing control {label}"))
}

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        },
    ]
}

fn key(pressed: bool) -> Vec<Event> {
    vec![Event::Key {
        key: Key::T,
        physical_key: Some(Key::T),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]
}

#[test]
fn button_shortcut_and_toolbar_use_the_same_input_clock() {
    let ctx = Context::default();
    let mut s = studio();
    s.desktop.toolbar = vec![Action::TapTempo];
    frame(&ctx, &mut s, 0., vec![]);
    let (out, _) = frame(&ctx, &mut s, 0.1, vec![]);
    let button = position(&out, "TAP");
    let toolbar = position(&out, "Tap tempo");
    let (_, press) = frame(&ctx, &mut s, 1., pointer(button, true));
    let press = press.unwrap();
    assert_eq!(press["id"], TAP_TEMPO);
    assert_eq!(press["op"], "execute_action");
    assert_eq!(
        press["input"],
        json!({"time_us":1_000_000,"source":"pointer"})
    );
    assert_eq!(press["window"], "main");
    assert_eq!(press["ui"]["revision"], 7);
    assert!(
        frame(&ctx, &mut s, 1.15, pointer(button, false))
            .1
            .is_none()
    );
    let key_down = frame(&ctx, &mut s, 1.5, key(true)).1.unwrap();
    assert_eq!(key_down["id"], TAP_TEMPO);
    assert_eq!(
        key_down["input"],
        json!({"time_us":1_500_000,"source":"keyboard"})
    );
    assert!(frame(&ctx, &mut s, 1.55, key(false)).1.is_none());
    frame(&ctx, &mut s, 2., pointer(toolbar, true));
    let toolbar = frame(&ctx, &mut s, 2.18, pointer(toolbar, false))
        .1
        .unwrap();
    assert_eq!(toolbar["id"], TAP_TEMPO);
    assert_eq!(
        toolbar["input"],
        json!({"time_us":2_000_000,"source":"pointer"})
    );
    s.extensions.registry[0]["when"] = json!("false");
    assert!(frame(&ctx, &mut s, 2.5, key(true)).1.is_none());
}

#[test]
fn queued_action_keeps_the_view_from_pointer_down() {
    let ctx = Context::default();
    let mut s = studio();
    let doc = s.doc.take().unwrap();
    let window = "detached:piano";
    for (pressed, time) in [(true, 2.0), (false, 2.2)] {
        let input = RawInput {
            events: pointer(pos2(12., 12.), pressed),
            time: Some(time),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            s.views.clear();
            s.state.beat = if pressed { 4. } else { 9. };
            s.shortcut(ui.ctx(), &doc, Panel::Piano, window);
            if !pressed {
                s.extensions.queue(TAP_TEMPO);
                s.stamp_pending(ui.ctx(), window);
                s.stamp_pending(ui.ctx(), "main");
            }
        });
        output.textures_delta.clear();
    }
    let request = s.extension_request().unwrap();
    assert_eq!(request["id"], TAP_TEMPO);
    assert_eq!(request["input"]["time_us"], 2_000_000);
    assert_eq!(request["ui"]["cursor"]["beat"], 4.);
    assert_eq!(request["window"], window);
    assert_eq!(request["ui"]["window"], window);
}

#[test]
fn preview_confirms_the_displayed_window_and_sample() {
    let ctx = Context::default();
    let mut s = studio();
    s.tap
        .receive(&json!({"mode":"tap","id":TAP_TEMPO,"count":5,"revision":7,
        "bpm":120.0,"window":"detached:piano","last_time_us":2_000_000}));
    frame(&ctx, &mut s, 0., vec![]);
    let (out, _) = frame(&ctx, &mut s, 0.1, vec![]);
    position(&out, "120.00 BPM");
    for (i, (label, mode)) in [("Apply", "apply"), ("Restart tapping", "reset")]
        .into_iter()
        .enumerate()
    {
        let pos = position(&out, label);
        frame(&ctx, &mut s, i as f64 + 1., pointer(pos, true));
        let cmd = frame(&ctx, &mut s, i as f64 + 1.1, pointer(pos, false))
            .1
            .unwrap_or_else(|| panic!("Missing {label} request at {pos:?}"));
        assert_eq!(cmd["id"], TAP_TEMPO);
        assert_eq!(cmd["window"], "detached:piano");
        assert_eq!(cmd["revision"], 7);
        assert_eq!(cmd["arguments"]["mode"], mode);
        if mode == "apply" {
            assert_eq!(cmd["arguments"]["last_time_us"], 2_000_000);
        }
    }
}

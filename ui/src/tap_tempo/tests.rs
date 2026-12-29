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
                instrument_parts: Vec::new(),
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

fn strip(
    ctx: &Context,
    s: &mut Studio,
    width: f32,
    events: Vec<Event>,
) -> (FullOutput, Option<Action>) {
    strip_at_height(ctx, s, width, 42., events)
}

fn strip_at_height(
    ctx: &Context,
    s: &mut Studio,
    width: f32,
    height: f32,
    events: Vec<Event>,
) -> (FullOutput, Option<Action>) {
    let doc = s.doc.take().unwrap();
    let mut action = None;
    let mut out = ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 680.))),
            focused: true,
            events,
            ..Default::default()
        },
        |ui| {
            s.views.clear();
            s.shortcut(ui.ctx(), &doc, Panel::Transport, "main");
            let mut bounds = ui.available_rect_before_wrap();
            bounds.set_height(height);
            let mut row = layout::child(
                ui,
                bounds,
                Id::new("test-transport"),
                Layout::top_down(Align::Min),
            );
            assert!(s.transport(&mut row, &doc, &mut action).is_none());
        },
    );
    s.doc = Some(doc);
    out.textures_delta.clear();
    (out, action)
}

fn more_position(out: &FullOutput) -> Pos2 {
    out.shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Circle(dot) => Some(dot.center),
            _ => None,
        })
        .expect("Missing overflow menu")
}

#[test]
fn transport_timecode_frame_keeps_its_size_and_stays_centered_as_the_strip_grows() {
    let ctx = Context::default();
    let mut s = studio();
    let base = &mut s.desktop.theme.base;
    base.typography.timecode = Some(22.);
    base.components.timecode.fill = Some(Color32::from_rgb(54, 21, 92));
    base.components.timecode.radius = Some(7);
    base.components.timecode.stroke = Some(2.5);
    base.apply(&ctx);
    let style = s
        .desktop
        .theme
        .for_panel(Panel::Transport)
        .component(crate::theme::Component::Timecode);
    for height in [42., 600.] {
        let (out, _) = strip_at_height(&ctx, &mut s, 1450., height, vec![]);
        let (frame, strip_bounds) = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Rect(rect) if rect.fill == style.fill => Some((rect, s.clip_rect)),
                _ => None,
            })
            .expect("Missing timecode background");
        assert_eq!(frame.stroke, style.stroke);
        assert_eq!(frame.corner_radius, CornerRadius::same(style.radius));
        let text = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(text) if text.galley.text() == "001.01.00" => Some(text),
                _ => None,
            })
            .expect("Missing timecode text");
        assert_eq!(text.galley.rows.len(), 1);
        let padding = vec2(16., 6.) + Vec2::splat(2. * style.stroke.width);
        assert!((frame.rect.size() - text.galley.size() - padding).length() < 1.);
        assert!((frame.rect.center().y - strip_bounds.center().y).abs() < 1.);
        assert!((frame.rect.center().y - position(&out, "Loop").y).abs() < 1.);
    }
}

#[test]
fn compact_transport_keeps_tap_still_and_exposes_the_estimate_and_toolbar() {
    for zh in [false, true] {
        let mut s = studio();
        let ctx = Context::default();
        s.settings.zh = zh;
        s.desktop.toolbar = vec![Action::Draw, Action::Undo];
        s.desktop.theme.base.font = 17.;
        s.desktop.theme.base.apply(&ctx);
        let width = 246.;
        strip(&ctx, &mut s, width, vec![]);
        let (out, _) = strip(&ctx, &mut s, width, vec![]);
        let tap = position(&out, &tr(zh, "TAP"));
        s.tap
            .receive(&json!({"id":TAP_TEMPO,"count":3,"revision":7,"bpm":114.0,
            "last_time_us":3000000,"window":"main"}));
        let (out, _) = strip(&ctx, &mut s, width, vec![]);
        assert_eq!(position(&out, &tr(zh, "TAP")), tap);
        let more = more_position(&out);
        assert!(more.x > tap.x && more.x < width - 8.);
        assert!(
            !out.shapes.iter().any(
                |s| matches!(&s.shape, Shape::Text(text) if text.galley.text() == "001.01.00")
            )
        );
        for pressed in [true, false] {
            strip(&ctx, &mut s, width, pointer(more, pressed));
        }
        for _ in 0..3 {
            strip(&ctx, &mut s, width, vec![]);
        }
        let out = strip(&ctx, &mut s, width, vec![]).0;
        position(&out, "114.00 BPM");
        position(&out, &tr(zh, "Apply"));
        position(&out, "001.01.00");
        let draw = position(&out, &tr(zh, "Draw"));
        assert!(draw.x < width && draw.y < 680.);
        assert_eq!(strip(&ctx, &mut s, width, pointer(draw, true)).1, None);
        assert_eq!(
            strip(&ctx, &mut s, width, pointer(draw, false)).1,
            Some(Action::Draw)
        );
    }
}

#[test]
fn wide_transport_respects_empty_bindings_and_live_script_permissions() {
    let ctx = Context::default();
    let mut s = studio();
    s.desktop.toolbar.clear();
    s.desktop.keys.clear();
    s.desktop.layers.clear();
    s.desktop.placements.insert(
        "user.check".into(),
        crate::extensions::Placement {
            toolbar: true,
            ..Default::default()
        },
    );
    s.extensions
        .registry
        .push(json!({"id":"user.check","kind":"script","trusted":true,
        "name":"Check","when":"false"}));
    let frame = |s: &mut Studio, events| strip(&ctx, s, 1450., events).0;
    frame(&mut s, vec![]);
    let out = frame(&mut s, key(true));
    assert!(s.extensions.pending.is_none());
    assert_eq!(
        s.extensions.hints.tooltip(TAP_TEMPO, "Tap tempo"),
        "Tap tempo"
    );
    position(&out, "Time map");
    assert!(
        !out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(v) if v.galley.text() == "Undo"))
    );
    let script = position(&out, "Check");
    for pressed in [true, false] {
        frame(&mut s, pointer(script, pressed));
    }
    assert!(s.extensions.pending.is_none());
    s.extensions.registry[1]["when"] = json!("hasProject");
    frame(&mut s, vec![]);
    for pressed in [true, false] {
        frame(&mut s, pointer(script, pressed));
    }
    assert_eq!(s.extensions.pending.take().unwrap()["id"], "user.check");
    s.extensions.registry[1]["trusted"] = json!(false);
    let out = frame(&mut s, vec![]);
    assert!(
        !out.shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Text(v) if v.galley.text() == "Check"))
    );
    assert!(
        s.desktop.toolbar.is_empty() && s.desktop.keys.is_empty() && s.desktop.layers.is_empty()
    );
}

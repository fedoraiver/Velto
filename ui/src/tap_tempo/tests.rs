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
                track_groups: Vec::new(),
                instrument_parts: Vec::new(),
                mix_snapshots: Vec::new(),
                parameter_macros: Vec::new(),
                modulation: Default::default(),
                vcas: Vec::new(),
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
    positions(output, label)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("Missing control {label}"))
}

fn positions(output: &FullOutput, label: &str) -> Vec<Pos2> {
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == label => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .collect()
}

fn pointer(pos: Pos2, pressed: bool) -> Vec<Event> {
    button_event(pos, PointerButton::Primary, pressed)
}

fn button_event(pos: Pos2, button: PointerButton, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            button,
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
    let launcher = position(&out, "TAP");
    let toolbar = position(&out, "Tap tempo");
    for (time, pressed) in [(0.2, true), (0.25, false), (0.5, true), (0.55, false)] {
        assert!(
            frame(&ctx, &mut s, time, pointer(launcher, pressed))
                .1
                .is_none()
        );
    }
    let (out, _) = frame(&ctx, &mut s, 0.8, vec![]);
    let targets = positions(&out, "TAP");
    assert_eq!(targets.len(), 2, "one launcher and one floating tap button");
    let button = targets.into_iter().find(|&p| p != launcher).unwrap();
    position(&out, "Tap once per quarter note");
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
    s.tap.open();
    s.tap
        .track(&json!({"id":TAP_TEMPO,"window":"detached:piano","input":{"time_us":1_000_000}}));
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

#[test]
fn closing_tap_tempo_resets_the_stream_and_rejects_late_replies() {
    let ctx = Context::default();
    let mut s = studio();
    let sample = json!({"id":TAP_TEMPO,"window":"main","mode":"tap","revision":7,
        "count":2,"last_time_us":1_500_000,"bpm":120.0});
    s.tap.open();
    s.tap
        .track(&json!({"id":TAP_TEMPO,"window":"main","input":{"time_us":1_000_000}}));
    s.tap.receive(&sample);
    frame(&ctx, &mut s, 1.5, vec![]);
    let (out, _) = frame(&ctx, &mut s, 1.55, vec![]);
    let rect = ctx.memory(|m| m.area_rect(Id::new("tap_tempo"))).unwrap();
    let close = out
        .shapes
        .iter()
        .rev()
        .find_map(|s| {
            if let Shape::LineSegment { points: [a, b], .. } = &s.shape
                && a.x < b.x
                && a.y < b.y
                && rect.contains(*a)
                && rect.contains(*b)
                && rect.right() - b.x < 30.
                && a.y - rect.top() < 30.
            {
                return Some(a.lerp(*b, 0.5));
            }
            None
        })
        .expect("Missing window close button");
    assert!(frame(&ctx, &mut s, 1.6, pointer(close, true)).1.is_none());
    let (_, cmd) = frame(&ctx, &mut s, 1.65, pointer(close, false));
    assert!(!s.tap.open);
    assert_eq!(
        cmd.unwrap(),
        json!({"op":"execute_action","origin":"gui","id":TAP_TEMPO,
        "window":"main","arguments":{"mode":"reset"}})
    );
    let (out, cmd) = frame(&ctx, &mut s, 1.7, vec![]);
    assert!(cmd.is_none());
    assert!(positions(&out, "120.00 BPM").is_empty());
    let cmd = frame(&ctx, &mut s, 2., key(true)).1.unwrap();
    assert_eq!(cmd["id"], TAP_TEMPO);
    assert!(s.tap.open);
    s.tap.receive(&sample);
    assert!(s.tap.latest(7).is_none());
    s.tap.receive(
        &json!({"id":TAP_TEMPO,"window":"main","mode":"tap","revision":7,
        "count":1,"last_time_us":2_000_000,"bpm":null}),
    );
    let (out, _) = frame(&ctx, &mut s, 2.1, key(false));
    position(&out, "Tap again");
    let apply = position(&out, "Apply");
    for (time, pressed) in [(2.2, true), (2.25, false)] {
        assert!(
            frame(&ctx, &mut s, time, pointer(apply, pressed))
                .1
                .is_none()
        );
    }
    s.extensions.pending = Some(tap());
    s.tap.project_changed(&mut s.extensions.pending);
    s.tap.receive(&sample);
    assert!(!s.tap.open);
    assert!(s.extensions.pending.is_none());
    assert!(s.tap.latest(7).is_none());
    assert!(s.tap.next_reset(None).is_none());
}

#[test]
fn a_new_tap_waits_for_its_own_reset_and_keeps_the_press_time() {
    let mut s = studio();
    for window in ["main", "detached:piano"] {
        s.tap
            .track(&json!({"id":TAP_TEMPO,"window":window,"input":{"time_us":1_000_000}}));
    }
    s.tap.close();
    s.extensions.pending =
        Some(json!({"id":TAP_TEMPO,"window":"main","input":{"time_us":1_500_000}}));
    let reset = s.extension_request().unwrap();
    assert_eq!(reset["window"], "main");
    assert_eq!(reset["arguments"]["mode"], "reset");
    let tap = s.extension_request().unwrap();
    assert_eq!(tap["input"]["time_us"], 1_500_000);
    let other = s.extension_request().unwrap();
    assert_eq!(other["window"], "detached:piano");
    assert_eq!(other["arguments"]["mode"], "reset");
    assert!(s.extension_request().is_none());
}

#[test]
fn apply_status_follows_the_engine_reply_and_revision() {
    let ctx = Context::default();
    let mut s = studio();
    s.tap.open();
    s.tap
        .track(&json!({"id":TAP_TEMPO,"window":"main","input":{"time_us":1_000_000}}));
    s.tap.receive(
        &json!({"id":TAP_TEMPO,"window":"main","mode":"tap","revision":7,
        "count":2,"last_time_us":1_500_000,"bpm":120.0}),
    );
    frame(&ctx, &mut s, 1.6, vec![]);
    let (out, _) = frame(&ctx, &mut s, 1.7, vec![]);
    let pos = position(&out, "Apply");
    assert!(frame(&ctx, &mut s, 1.8, pointer(pos, true)).1.is_none());
    let (out, cmd) = frame(&ctx, &mut s, 1.9, pointer(pos, false));
    assert_eq!(
        cmd.unwrap(),
        json!({"op":"execute_action","origin":"gui","id":TAP_TEMPO,
        "window":"main","revision":7,"arguments":{"mode":"apply","last_time_us":1_500_000}})
    );
    assert!(positions(&out, "Tempo applied").is_empty());
    s.tap.receive(
        &json!({"id":TAP_TEMPO,"window":"main","mode":"apply","revision":8,
        "count":2,"last_time_us":1_500_000,"bpm":120.0}),
    );
    let doc = s.doc.as_mut().unwrap();
    doc.revision = 8;
    doc.project.as_mut().unwrap().tempo = 120.;
    let (out, _) = frame(&ctx, &mut s, 2., vec![]);
    position(&out, "Tempo applied");
    position(&out, "Initial tempo   120.00 BPM");
    assert!(positions(&out, "Apply").is_empty());
    s.doc.as_mut().unwrap().revision = 9;
    let (out, _) = frame(&ctx, &mut s, 2.1, vec![]);
    assert!(positions(&out, "Tempo applied").is_empty());
}

fn strip(
    ctx: &Context,
    s: &mut Studio,
    width: f32,
    events: Vec<Event>,
) -> (FullOutput, Option<Action>) {
    let (out, action, command) = strip_at_height(ctx, s, width, 42., events);
    assert!(command.is_none());
    (out, action)
}

fn strip_at_height(
    ctx: &Context,
    s: &mut Studio,
    width: f32,
    height: f32,
    events: Vec<Event>,
) -> (FullOutput, Option<Action>, Option<Value>) {
    let doc = s.doc.take().unwrap();
    let mut action = None;
    let mut command = None;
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
            command = s.transport(&mut row, &doc, &mut action).or(command.take());
        },
    );
    s.doc = Some(doc);
    out.textures_delta.clear();
    (out, action, command)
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

fn open_loop_menu(ctx: &Context, s: &mut Studio, width: f32) -> FullOutput {
    let mut draw = |events| {
        let (out, action) = strip(ctx, s, width, events);
        assert!(action.is_none());
        out
    };
    draw(vec![]);
    let mut out = draw(vec![]);
    if positions(&out, "Loop").is_empty() {
        let more = more_position(&out);
        draw(pointer(more, true));
        draw(pointer(more, false));
        for _ in 0..3 {
            out = draw(vec![]);
        }
    }
    let button = position(&out, "Loop");
    draw(button_event(button, PointerButton::Secondary, true));
    draw(button_event(button, PointerButton::Secondary, false));
    for _ in 0..3 {
        out = draw(vec![]);
    }
    position(&out, "Loop range");
    out
}

#[test]
fn transport_play_stop_and_silence_send_distinct_requests_without_seeking_locally() {
    let ctx = Context::default();
    let mut s = studio();
    s.state.beat = 3.25;
    s.state.can_undo = true;
    s.state.can_redo = true;
    let width = 246.;
    for playing in [true, false] {
        s.state.playing = playing;
        let before = json!(s.state);
        strip(&ctx, &mut s, width, vec![]);
        let (out, _) = strip(&ctx, &mut s, width, vec![]);
        let buttons: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                Shape::Rect(r) if r.rect.width() == r.rect.height() && r.rect.width() >= 24. => {
                    Some(r.rect)
                }
                _ => None,
            })
            .take(3)
            .collect();
        assert_eq!(buttons.len(), 3);
        assert!(
            buttons
                .windows(2)
                .all(|pair| pair[0].right() < pair[1].left())
        );
        assert!(buttons[2].right() < position(&out, "TAP").x);
        for (button, action, op) in [
            (buttons[2], Action::StopSounds, "stop_sounds"),
            (
                buttons[0],
                Action::Play,
                if playing { "pause" } else { "play" },
            ),
            (buttons[1], Action::Stop, "stop"),
        ] {
            assert_eq!(
                strip(&ctx, &mut s, width, pointer(button.center(), true)).1,
                None
            );
            let click = strip(&ctx, &mut s, width, pointer(button.center(), false)).1;
            assert_eq!(click, Some(action));
            let doc = s.doc.take().unwrap();
            assert_eq!(s.execute(action, &doc, &ctx), Some(json!({"op":op})));
            s.doc = Some(doc);
            assert_eq!(json!(s.state), before);
            assert!(s.extensions.pending.is_none());
        }
    }
}

#[test]
fn narrow_transport_keeps_silence_reachable_in_more_controls() {
    let ctx = Context::default();
    let mut s = studio();
    s.desktop.theme.base.typography.icon = Some(32.);
    let width = 168.;
    strip(&ctx, &mut s, width, vec![]);
    let out = strip(&ctx, &mut s, width, vec![]).0;
    let more = more_position(&out);
    assert!(more.x < width);
    for pressed in [true, false] {
        strip(&ctx, &mut s, width, pointer(more, pressed));
    }
    for _ in 0..3 {
        strip(&ctx, &mut s, width, vec![]);
    }
    let out = strip(&ctx, &mut s, width, vec![]).0;
    let silence = position(&out, Action::StopSounds.name());
    assert!(silence.x < width);
    strip(&ctx, &mut s, width, pointer(silence, true));
    assert_eq!(
        strip(&ctx, &mut s, width, pointer(silence, false)).1,
        Some(Action::StopSounds)
    );
}

#[test]
fn loop_primary_click_toggles_and_secondary_click_edits_shared_bounds() {
    let ctx = Context::default();
    let mut s = studio();
    s.state.looping = true;
    s.state.loop_start = 2.;
    let width = 1450.;
    strip(&ctx, &mut s, width, vec![]);
    let out = strip(&ctx, &mut s, width, vec![]).0;
    let button = position(&out, "Loop");
    strip(&ctx, &mut s, width, pointer(button, true));
    let (out, toggle) = strip(&ctx, &mut s, width, pointer(button, false));
    assert!(positions(&out, "Loop range").is_empty());
    assert_eq!(toggle, Some(Action::Loop));
    let doc = s.doc.take().unwrap();
    assert_eq!(
        s.execute(toggle.unwrap(), &doc, &ctx),
        Some(json!({"op":"loop","enabled":false}))
    );
    s.doc = Some(doc);
    let mut out = open_loop_menu(&ctx, &mut s, width);
    assert!(positions(&out, "Use clip").is_empty());
    for (label, key, from, distance) in [
        ("From", "loop_start", 2., 12.),
        ("To", "loop_end", 16., -12.),
    ] {
        let label = position(&out, label);
        let field = out
            .shapes
            .iter()
            .find_map(|s| {
                if let Shape::Text(t) = &s.shape {
                    let p = t.pos + t.galley.rect.center().to_vec2();
                    if p.x < label.x
                        && (p.y - label.y).abs() < 3.
                        && t.galley.text().parse::<f64>().ok() == Some(from)
                    {
                        return Some(p);
                    }
                }
                None
            })
            .expect("Missing loop boundary");
        let target = field + vec2(distance, 0.);
        strip(&ctx, &mut s, width, pointer(field, true));
        strip(&ctx, &mut s, width, vec![Event::PointerMoved(target)]);
        let (next, action, cmd) = strip_at_height(&ctx, &mut s, width, 42., pointer(target, false));
        assert!(action.is_none());
        let cmd = cmd.unwrap();
        let value = cmd[key].as_f64().unwrap();
        assert!(value > 2. && value < 16.);
        assert_eq!(cmd, json!({"op":"set_transport",(key):value}));
        let ticket = crate::preview::dispatch(&ctx, Some(&cmd)).unwrap();
        let visible = |out: &FullOutput| {
            out.shapes.iter().any(|s| {
                matches!(&s.shape, Shape::Text(t)
                if (t.pos.y + t.galley.rect.center().y - label.y).abs() < 3.
                    && t.galley.text().parse::<f64>().ok() == Some(value))
            })
        };
        assert!(visible(&next));
        crate::preview::status(&ctx);
        for i in 0..12 {
            if i == 5 {
                crate::preview::reply(
                    &ctx,
                    ticket,
                    &json!({"ok":true,"result":{"status":{(key):value}}}),
                );
            }
            out = strip(&ctx, &mut s, width, vec![]).0;
            assert!(visible(&out));
        }
        if key == "loop_start" {
            s.state.loop_start = value;
        } else {
            s.state.loop_end = value;
        }
        crate::preview::status(&ctx);
        out = strip(&ctx, &mut s, width, vec![]).0;
        assert!(visible(&out));
    }
    let reset = position(&out, "Entire song");
    strip(&ctx, &mut s, width, pointer(reset, true));
    let (_, action, cmd) = strip_at_height(&ctx, &mut s, width, 42., pointer(reset, false));
    assert!(action.is_none());
    assert_eq!(
        cmd,
        Some(json!({"op":"set_transport","loop_start":0,"loop_end":0}))
    );
    assert!(s.state.looping);
}

#[test]
fn overflow_loop_menu_retains_use_clip_without_toggling() {
    let ctx = Context::default();
    let mut s = studio();
    let (doc, status) = crate::arrangement::tests::document();
    s.doc = Some(Box::new(doc));
    s.state = status;
    let width = 158.;
    let out = strip(&ctx, &mut s, width, vec![]).0;
    assert!(positions(&out, "Loop").is_empty());
    let out = open_loop_menu(&ctx, &mut s, width);
    let clip = position(&out, "Use clip");
    strip(&ctx, &mut s, width, pointer(clip, true));
    let (_, action, cmd) = strip_at_height(&ctx, &mut s, width, 42., pointer(clip, false));
    assert!(action.is_none());
    assert_eq!(
        cmd,
        Some(json!({"op":"set_transport","loop_start":4.0,"loop_end":8.0}))
    );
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
        let (out, _, _) = strip_at_height(&ctx, &mut s, 1450., height, vec![]);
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
fn compact_transport_keeps_tap_still_and_leaves_confirmation_to_the_window() {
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
            .track(&json!({"id":TAP_TEMPO,"window":"main","input":{"time_us":1_000_000}}));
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
        assert!(positions(&out, "114.00 BPM").is_empty());
        assert!(positions(&out, &tr(zh, "Apply")).is_empty());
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

use super::*;
use egui::{RawInput, pos2, vec2};
use velto_protocol::editor_surface::{Occlusion, Occlusions};

fn surface() -> EditorSurface {
    EditorSurface {
        x: 10,
        y: 20,
        width: 100,
        height: 50,
        scale: 1.,
        scroll_x: 0,
        scroll_y: 0,
        visible: true,
        stream: None,
        occlusions: Occlusions::EMPTY,
    }
}
fn rect() -> Rect {
    Rect::from_min_size(pos2(10., 20.), vec2(100., 50.))
}
fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

struct Harness {
    ctx: Context,
    client: Client,
    worker: Mailbox,
    id: Id,
}

impl Harness {
    fn new() -> Self {
        let live = Live::create([200, 100]).unwrap();
        let worker = Mailbox::connect(live.key.nonce, [200, 100], std::process::id()).unwrap();
        let result = Self {
            ctx: Context::default(),
            client: Client {
                live: Some(live),
                ..Default::default()
            },
            worker,
            id: Id::new("test-view"),
        };
        assert!(result.worker.publish(&vec![127; 200 * 100 * 4], 800));
        result
    }
    fn pass(
        &mut self,
        s: &mut EditorSurface,
        pointer: Pos2,
        events: Vec<Event>,
        focus: bool,
    ) -> Vec<Option<Input>> {
        let ctx = &self.ctx;
        let mut forwarded = vec![];
        ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 240.))),
                focused: focus,
                ..Default::default()
            },
            |ui| {
                ui.painter().rect_filled(rect(), 0., Color32::GRAY);
                if focus {
                    ctx.memory_mut(|m| m.request_focus(self.id));
                }
                self.client.pass = Some(Pass {
                    layer: ui.layer_id(),
                    rect: rect(),
                    id: self.id,
                    hover: rect().contains(pointer),
                    events: events.clone(),
                    pointer: Some(pointer),
                    modifiers: Modifiers::NONE,
                    time: 1.,
                });
                assert!(self.client.finish(ctx, Some(s), true));
            },
        )
        .drop_without_applying_deltas();
        self.worker.drain(|e| forwarded.push(e));
        forwarded
    }
}

#[test]
fn texture_input_follows_drag_outside_and_drops_late_presses_under_panels() {
    let mut h = Harness::new();
    let mut s = surface();
    let p = pos2(40., 35.);
    s.occlusions
        .push(Occlusion {
            left: 39,
            top: 30,
            right: 78,
            bottom: 42,
        })
        .unwrap();
    assert!(
        h.pass(&mut s, p, vec![button(p, true), button(p, false)], true)
            .is_empty()
    );
    let a = pos2(20., 25.);
    let down = h.pass(&mut s, a, vec![button(a, true)], true);
    assert_eq!(down.len(), 1);
    let d = down[0].unwrap();
    assert_eq!((d.kind, d.x, d.y), (Input::DOWN, 20, 10));
    let b = pos2(-8., 65.);
    let motion = h.pass(
        &mut s,
        b,
        vec![Event::PointerMoved(b), button(b, false)],
        true,
    );
    assert_eq!(
        (motion[0].unwrap().kind, motion[0].unwrap().x),
        (Input::MOVE, -36)
    );
    assert_eq!(motion[1].unwrap().kind, Input::UP);
    assert!(h.pass(&mut s, p, vec![button(p, false)], true).is_empty());
}

#[test]
fn texture_input_routes_focused_keys_text_and_wheel_and_cancels_on_blur() {
    let mut h = Harness::new();
    let mut s = surface();
    let p = pos2(60., 50.);
    let key = Event::Key {
        key: Key::ArrowLeft,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::CTRL,
    };
    assert!(h.pass(&mut s, p, vec![key.clone()], true).is_empty());
    let list = h.pass(
        &mut s,
        p,
        vec![
            button(p, true),
            button(p, false),
            key,
            Event::Text("a".into()),
            Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0., -1.),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
            },
        ],
        true,
    );
    let result = list
        .into_iter()
        .flatten()
        .map(|v| (v.kind, v.code))
        .collect::<Vec<_>>();
    assert_eq!(
        result,
        [
            (Input::DOWN, 0),
            (Input::UP, 0),
            (Input::KEY_DOWN, 37),
            (Input::CHAR, 97),
            (Input::WHEEL, (-120i16) as u16)
        ]
    );
    assert_eq!(
        h.pass(&mut s, p, vec![Event::Text("z".into())], false),
        [None]
    );
    assert!(
        h.pass(&mut s, p, vec![Event::Text("z".into())], true)
            .is_empty()
    );
}

#[test]
fn texture_mapping_preserves_the_full_client_origin_after_scroll_and_fractional_dpi() {
    let r = Rect::from_min_size(pos2(-100., -50.), vec2(800., 400.));
    assert_eq!(coordinates(r, pos2(0., 0.), [1200, 600]), Some([150, 75]));
    assert_eq!(
        coordinates(r, pos2(100., 50.), [1200, 600]),
        Some([300, 150])
    );
    assert_eq!(
        coordinates(Rect::NOTHING, pos2(100., 50.), [1200, 600]),
        None
    );
}

#[test]
fn texture_frame_is_a_clipped_egui_image_with_one_reused_handle_and_no_native_surface_overlay() {
    let mut h = Harness::new();
    let mut first = None;
    for step in 0..3 {
        if step == 2 {
            assert!(h.worker.publish(&[1, 2, 3, 0].repeat(200 * 100), 800));
        }
        let out = h.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 240.))),
                ..Default::default()
            },
            |ui| {
                ui.set_clip_rect(rect().shrink(4.));
                let response = ui.interact(rect(), h.id, egui::Sense::click_and_drag());
                h.client.paint(ui, rect(), &response, [200, 100]);
                ui.painter()
                    .rect_filled(rect().shrink(8.), 0., Color32::RED);
            },
        );
        let tex = h
            .client
            .live
            .as_ref()
            .unwrap()
            .texture
            .as_ref()
            .unwrap()
            .id();
        assert_eq!(*first.get_or_insert(tex), tex);
        let at = out
            .shapes
            .iter()
            .position(|s| {
                s.clip_rect == rect().shrink(4.)
                    && matches!(&s.shape,egui::Shape::Mesh(m) if m.texture_id==tex)
            })
            .unwrap();
        assert!(
            out.shapes[at + 1..]
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Rect(r) if r.fill==Color32::RED))
        );
        let update = out.textures_delta.set.get(&tex).and_then(|v| v.last());
        assert_eq!(update.is_some(), step != 1);
        if step == 2 {
            let egui::ImageData::Color(color) = &update.unwrap().image;
            assert_eq!(color.pixels[10], Color32::from_rgb(3, 2, 1));
        }
        out.drop_without_applying_deltas();
    }
    h.client = Client::default();
    assert!(h.worker.closed());
}

#[test]
fn texture_views_and_resizes_isolate_late_frames_and_input() {
    let mut h = Harness::new();
    let another = Harness::new();
    let mut s = surface();
    let p = pos2(50., 42.);
    h.pass(&mut s, p, vec![button(p, true)], true);
    another.worker.drain(|_| panic!("wrong instance"));
    let old = s.stream.unwrap();
    h.client.live = Live::create([20, 50]);
    assert!(h.worker.closed());
    assert!(!h.worker.publish(&vec![0; 80000], 800));
    assert_ne!(old.nonce, h.client.live.as_ref().unwrap().key.nonce);
    assert_ne!(old.nonce, another.client.live.as_ref().unwrap().key.nonce);
}

#[test]
fn texture_real_widget_keeps_focus_for_text_then_releases_it_to_another_control() {
    let mut h = Harness::new();
    let mut area = surface();
    let mut draw = |events: Vec<Event>| {
        let mut forwarded = vec![];
        h.ctx
            .run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 240.))),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    let r = ui.interact(rect(), h.id, egui::Sense::click_and_drag());
                    h.client.paint(ui, rect(), &r, [200, 100]);
                    let other = ui.interact(
                        Rect::from_min_size(pos2(150., 10.), vec2(100., 100.)),
                        Id::new("other-widget"),
                        egui::Sense::click(),
                    );
                    if other.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
                        other.request_focus();
                    }
                    assert!(h.client.finish(ui.ctx(), Some(&mut area), true));
                    assert!(area.ready_for_worker());
                },
            )
            .drop_without_applying_deltas();
        h.worker.drain(|ev| forwarded.push(ev.map(|v| v.kind)));
        forwarded
    };
    let p = pos2(34., 45.);
    draw(vec![]);
    draw(vec![Event::PointerMoved(p)]);
    assert_eq!(draw(vec![button(p, true)]), [Some(Input::DOWN)]);
    assert_eq!(draw(vec![button(p, false)]), [Some(Input::UP)]);
    assert_eq!(
        draw(vec![
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::Text("A".into()),
            Event::ModifiersChanged(Modifiers::NONE)
        ]),
        [
            Some(Input::MODIFIERS),
            Some(Input::CHAR),
            Some(Input::MODIFIERS)
        ]
    );
    assert_eq!(draw(vec![Event::Text("a".repeat(CAPACITY + 1))]), [None]);
    assert!(draw(vec![Event::Text("late".into())]).is_empty());
    assert_eq!(draw(vec![button(p, true)]), [Some(Input::DOWN)]);
    assert_eq!(draw(vec![button(p, false)]), [Some(Input::UP)]);
    let outside = pos2(160., 50.);
    assert_eq!(
        draw(vec![Event::PointerMoved(outside), button(outside, true)]),
        [None]
    );
    assert!(draw(vec![button(outside, false), Event::Text("x".into())]).is_empty());
}

#[test]
fn texture_private_placement_binds_the_same_widget_that_displays_the_response_to_a_click() {
    use crate::wrapper::{Mode, View, frame::NativeFit, geometry::Geometry, native};
    use velto_protocol::editor_surface::{EditorMetrics, ScaleStatus};
    let mut view = View {
        open: true,
        generation: 17,
        mode: Mode::Native,
        ..Default::default()
    };
    let ctx = Context::default();
    let metrics = EditorMetrics {
        width: 200,
        height: 100,
        dpi: 96,
        scale: 1.,
        scale_status: ScaleStatus::Applied,
    };
    let mut worker: Option<Mailbox> = None;
    let mut placement = None;
    let mut presses = 0;
    let mut image = None;
    let mut updates = vec![];
    let mut click = Pos2::ZERO;
    for tick in 0..6 {
        let events = match tick {
            2 => vec![Event::PointerMoved(click)],
            3 => vec![button(click, true)],
            4 => vec![button(click, false)],
            _ => vec![],
        };
        let out = ctx.run_ui(
            RawInput {
                focused: true,
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 360.))),
                ..Default::default()
            },
            |ui| {
                let mut geometry = Geometry::default();
                let fit = NativeFit::measure(ui, metrics, 1.);
                native::show(ui, &mut geometry, "fx", 1., fit, |ui, rect, r| {
                    click = rect.center();
                    view.texture.paint(ui, rect, r, [200, 100]);
                });
                let mut surfaces = geometry.finish(&ctx);
                assert!(view.texture.finish(&ctx, surfaces.get_mut("fx"), true));
                view.dispatch("fx", 8, surfaces.remove("fx"), |cmd| {
                    assert_eq!(cmd["generation"], 17);
                    assert_eq!(cmd["op"], "place_plugin_editor");
                    let surface: EditorSurface =
                        serde_json::from_value(cmd["surface"].clone()).unwrap();
                    assert!(surface.ready_for_worker());
                    if surface.visible {
                        let key = surface.stream.unwrap();
                        if let Some(original) = placement {
                            assert_eq!(original, key);
                        } else {
                            placement = Some(key);
                        }
                    }
                    Ok(23)
                });
            },
        );
        if let Some(key) = placement
            && worker.is_none()
        {
            let w =
                Mailbox::connect(key.nonce, [key.width, key.height], std::process::id()).unwrap();
            assert!(w.publish(&[1, 2, 3, 255].repeat(200 * 100), 800));
            worker = Some(w);
        }
        if let Some(w) = &worker {
            w.drain(|e| {
                if let Some(Input {
                    kind: Input::DOWN,
                    x,
                    y,
                    ..
                }) = e
                {
                    assert_eq!((x, y), (100, 50));
                    presses += 1;
                    assert!(w.publish(&[5, 6, 7, 255].repeat(200 * 100), 800));
                }
            });
        }
        if let Some(tex) = view.texture.live.as_ref().and_then(|l| l.texture.as_ref()) {
            assert_eq!(*image.get_or_insert(tex.id()), tex.id());
            if let Some(delta) = out.textures_delta.set.get(&tex.id()).and_then(|v| v.last()) {
                let egui::ImageData::Color(color) = &delta.image;
                updates.push((tick, color.pixels[0]));
            }
        }
        out.drop_without_applying_deltas();
    }
    assert_eq!(presses, 1);
    assert_eq!(
        updates,
        [
            (1, Color32::from_rgb(3, 2, 1)),
            (4, Color32::from_rgb(7, 6, 5))
        ]
    );
    drop(view);
    assert!(worker.unwrap().closed());
}

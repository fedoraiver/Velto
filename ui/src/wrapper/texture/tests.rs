use super::*;
use crate::wrapper::{Mode, Wrapper, frame::NativeFit, native};
use egui::{RawInput, TextureId, ViewportId, pos2, vec2};
use velto_protocol::editor_surface::{EditorMetrics, Occlusion, Occlusions, ScaleStatus};

mod interaction;

#[cfg(windows)]
#[test]
fn native_child_needs_the_exact_confirmed_layout_and_never_relays_egui_events() {
    use crate::wrapper::View;
    let ctx = Context::default();
    let size = [200, 100];
    let live = Live::create(size, 1.).unwrap();
    let worker = Mailbox::connect(live.key.nonce, size, std::process::id()).unwrap();
    assert!(worker.request_native());
    let mut s = surface();
    s.stream = Some(live.key);
    let mut view = View {
        mode: Mode::Native,
        open: true,
        texture: Client {
            live: Some(live),
            ..Default::default()
        },
        ..Default::default()
    };
    let draw = |view: &mut View, mut area: EditorSurface, preview: bool| {
        let p = rect().center();
        ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
                focused: true,
                events: vec![Event::PointerMoved(p), button(p, true), button(p, false)],
                ..Default::default()
            },
            |ui| {
                let r = ui.interact(rect(), Id::new("native"), egui::Sense::click_and_drag());
                if preview {
                    view.texture.preview(ui, rect(), size);
                } else {
                    view.texture.paint(ui, rect(), &r, size);
                }
                assert!(view.texture.finish(&ctx, Some(&mut area), true));
                view.permit_native(&ctx, 7, Some(area), false);
            },
        )
        .drop_without_applying_deltas();
        assert!(inputs(&worker).is_empty());
        assert_eq!(worker.sequence(), 0);
        worker.native_permitted()
    };
    assert!(!draw(&mut view, s, false));
    assert!(!worker.preview_requested());
    view.applied = Some(view.target(7, Some(s)));
    view.confirmed = true;
    assert!(draw(&mut view, s, false));
    assert!(!worker.preview_requested());
    assert!(!draw(&mut view, s, true));
    assert!(draw(&mut view, s, false));
    s.occlusions
        .push(Occlusion {
            left: 10,
            top: 20,
            right: 40,
            bottom: 50,
        })
        .unwrap();
    assert!(!draw(&mut view, s, false));
    assert!(worker.preview_requested());
    view.applied = Some(view.target(7, Some(s)));
    assert!(draw(&mut view, s, false));
    assert!(!worker.preview_requested());
    s.scroll_x = 8;
    assert!(!draw(&mut view, s, false));
    assert!(worker.preview_requested());
    // A delayed GPU completion must not keep a retired request alive.
    let retained = view.texture.live.as_ref().unwrap().channel.clone();
    view.texture.reset_input();
    assert!(!worker.closed() && !worker.preview_requested());
    drop(retained);
    assert!(worker.closed());
}

#[cfg(windows)]
#[test]
fn hybrid_preview_keeps_fresh_images_but_never_routes_input_or_reuses_an_old_grant() {
    let ctx = Context::default();
    let size = [200, 100];
    let live = Live::create(size, 1.).unwrap();
    let key = live.key;
    let worker = Mailbox::connect(key.nonce, size, std::process::id()).unwrap();
    assert!(worker.request_native());
    let mut client = Client {
        live: Some(live),
        ..Default::default()
    };
    let mut area = surface();
    let pointer = rect().center();
    for (tick, (moving, confirmed, grant)) in [
        (false, true, true),
        (true, true, false),
        (true, true, false),
        (false, false, false),
        (false, true, true),
    ]
    .into_iter()
    .enumerate()
    {
        let red = 11 + tick as u8;
        publish(&worker, red);
        let out = ctx.run_ui(
            RawInput {
                focused: true,
                events: vec![
                    Event::PointerMoved(pointer),
                    button(pointer, true),
                    Event::Text("a".into()),
                    button(pointer, false),
                ],
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420., 320.))),
                ..Default::default()
            },
            |ui| {
                let r = ui.interact(rect(), Id::new("hybrid"), egui::Sense::click_and_drag());
                if tick == 2 {
                    client.preview(ui, rect(), size);
                } else {
                    client.paint(ui, rect(), &r, size);
                }
                if !ctx.will_discard() {
                    assert!(client.finish(&ctx, Some(&mut area), true));
                    client.permit_native(confirmed, moving);
                }
            },
        );
        assert_eq!(area.stream, Some(key));
        assert_eq!(worker.preview_requested(), moving);
        assert_eq!(worker.native_permitted(), grant);
        assert_eq!(worker.can_composite(), !grant);
        assert_eq!(worker.presented_native(true), grant);
        assert_eq!(
            client.live.as_ref().unwrap().channel.native_visible(),
            grant
        );
        assert!(inputs(&worker).is_empty());
        assert!(client.pass.is_none());
        let (id, dims) = client.snapshot().unwrap();
        assert_eq!(dims, size);
        let delta = out.textures_delta.set[&id].last().unwrap();
        let egui::ImageData::Color(image) = &delta.image;
        assert_eq!(image.pixels[0].r(), red);
        assert!(
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == id))
        );
        out.drop_without_applying_deltas();
    }
    let image = client.snapshot();
    client.retire_for_fold();
    assert_eq!(client.snapshot(), image);
    assert!(worker.closed());
    assert!(!worker.native_visible() && !worker.can_composite());
    client.reset_input();
    assert!(client.snapshot().is_none());
}

#[cfg(windows)]
#[test]
fn shared_texture_failure_rebinds_cpu_before_the_next_click_even_at_the_same_size() {
    use velto_local::editor::shared::Slot;

    let ctx = Context::default();
    let size = [200, 100];
    let mut live = Live::create(size, 1.).unwrap();
    let old = live.key;
    assert!(live.channel.offer_texture(1));
    let worker = Mailbox::connect(old.nonce, size, std::process::id()).unwrap();
    assert!(worker.accept_texture(1));
    assert!(worker.publish_texture());
    assert!(!live.has_frame());
    assert!(live.channel.begin_texture_read());
    live.gpu_frame = true;
    live.presented = true;
    live.input.buttons = 1;
    assert!(live.has_frame());
    live.restart_on_cpu();
    assert!(!live.has_frame() && !live.presented);
    assert!(!live.channel.finish_texture_read());
    assert_eq!(live.input.buttons, 0);
    let mut cancelled = vec![];
    worker.drain(|event| cancelled.push(event));
    assert_eq!(cancelled, [None]);
    let mut client = Client {
        live: Some(live),
        requested: Some(size),
        ..Default::default()
    };
    let mut surface = surface();
    assert!(client.finish(&ctx, Some(&mut surface), true));
    assert!(worker.closed());
    let fresh = surface.stream.unwrap();
    assert_ne!(old.nonce, fresh.nonce);
    let cpu = Mailbox::connect(fresh.nonce, size, std::process::id()).unwrap();
    assert_eq!(cpu.texture_slot(), Slot::Cpu);
    assert!(!client.presented(size, 1.));
    publish(&cpu, 11);
    let p = rect().center();
    ctx.run_ui(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
            focused: true,
            events: vec![Event::PointerMoved(p), button(p, true)],
            ..Default::default()
        },
        |ui| {
            let r = ui.interact(
                rect(),
                Id::new("CPU fallback"),
                egui::Sense::click_and_drag(),
            );
            client.paint(ui, rect(), &r, size);
            assert!(client.finish(&ctx, Some(&mut surface), true));
        },
    )
    .drop_without_applying_deltas();
    assert!(client.presented(size, 1.));
    assert_eq!(client.image_size(), Some(size));
    assert_eq!(surface.stream, Some(fresh));
    assert!(inputs(&cpu).is_empty());
}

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
        let live = Live::create([200, 100], 1.).unwrap();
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
                self.client.requested = Some(self.worker.size());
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
fn editor_timeline_only_consumes_the_visible_focused_pass_without_a_drag() {
    let mut h = Harness::new();
    let p = pos2(40., 35.);
    let mut s = surface();
    // A disabled trace still consumes painted at the final readiness check.
    h.client.timeline.painted = true;
    h.pass(&mut s, p, vec![], false);
    assert!(h.client.timeline.painted);
    s.occlusions
        .push(Occlusion {
            left: 35,
            top: 30,
            right: 50,
            bottom: 42,
        })
        .unwrap();
    h.pass(&mut s, p, vec![], true);
    assert!(h.client.timeline.painted);
    s.occlusions = Occlusions::EMPTY;
    h.pass(&mut s, pos2(120., 26.), vec![], true);
    assert!(h.client.timeline.painted);
    egui::DragAndDrop::set_payload(&h.ctx, 7u32);
    h.pass(&mut s, p, vec![], true);
    assert!(h.client.timeline.painted);
    egui::DragAndDrop::clear_payload(&h.ctx);
    h.pass(&mut s, p, vec![], true);
    assert!(!h.client.timeline.painted);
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
        let tex = h.client.image.as_ref().unwrap().id();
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
fn texture_transfer_uploads_only_changed_client_pixels_on_the_same_clipped_mesh() {
    let mut h = Harness::new();
    let mut s = surface();
    let mut frame = vec![127; 200 * 100 * 4];
    let mut texture = None;
    let mut uploads = Vec::new();
    let clip = rect().shrink(5.);
    for pass in 0..5 {
        match pass {
            0 => {} // Harness published the first complete image.
            1 => assert!(h.worker.publish(&frame, 800)),
            2 => {
                // Two changes before layout, including one outside the clip.
                for (x, y, red) in [(0usize, 0usize, 30), (10, 5, 40)] {
                    let start = (y * 200 + x) * 4;
                    frame[start..start + 4].copy_from_slice(&[1, 2, red, 0]);
                    assert!(h.worker.publish(&frame, 800));
                }
            }
            3 => {
                frame[79_996..].copy_from_slice(&[5, 6, 7, 255]);
                assert!(h.worker.publish(&frame, 800));
            }
            _ => assert!(h.worker.publish(&frame, 800)),
        }
        let out = h.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 240.))),
                ..Default::default()
            },
            |ui| {
                ui.set_clip_rect(clip);
                let r = ui.interact(rect(), h.id, egui::Sense::click_and_drag());
                h.client.paint(ui, rect(), &r, [200, 100]);
                assert!(h.client.finish(ui.ctx(), Some(&mut s), true));
            },
        );
        let id = h.client.image.as_ref().unwrap().id();
        assert_eq!(*texture.get_or_insert(id), id);
        assert_eq!(h.client.image_size(), Some([200, 100]));
        assert!(out.shapes.iter().any(|shape| {
            shape.clip_rect == clip
                && matches!(&shape.shape, egui::Shape::Mesh(m) if m.texture_id == id && m.calc_bounds() == rect())
        }));
        if let Some(deltas) = out.textures_delta.set.get(&id) {
            assert_eq!(deltas.len(), 1);
            let delta = &deltas[0];
            let egui::ImageData::Color(image) = &delta.image;
            uploads.push((pass, delta.pos, image.size, image.pixels.len()));
            if pass == 2 {
                assert_eq!(image.pixels[0], Color32::from_rgb(30, 2, 1));
                assert_eq!(image.pixels[1], Color32::from_rgb(127, 127, 127));
                assert_eq!(image.pixels[65], Color32::from_rgb(40, 2, 1));
            } else if pass == 3 {
                assert_eq!(image.pixels[0], Color32::from_rgb(7, 6, 5));
            }
        }
        out.drop_without_applying_deltas();
    }
    assert_eq!(
        uploads,
        [
            (0, None, [200, 100], 20_000),
            (2, Some([0, 0]), [11, 6], 66),
            (3, Some([199, 99]), [1, 1], 1),
        ]
    );
    // The previous path uploaded one full image per pass with a publication.
    let pixels: usize = uploads.iter().map(|u| u.3).sum();
    assert_eq!(pixels, 20_067);
    assert!(pixels < 5 * 20_000);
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
    h.client.live = Live::create([20, 50], 1.);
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
    let mut wrapper = Wrapper::default();
    wrapper.open("fx", 17, true);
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
        let mut commits = 0;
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
                wrapper.geometry.begin();
                let view = wrapper.views.get_mut("fx").unwrap();
                let fit = NativeFit::measure(ui, metrics, 1.);
                native::show(ui, &mut wrapper.geometry, "fx", 1., fit, |ui, rect, r| {
                    click = rect.center();
                    view.texture.paint(ui, rect, r, [200, 100]);
                });
                // Use the desktop's final-pass guard and replace only the transport.
                let committed = wrapper.dispatch_placements(&ctx, 8, |_, cmd| {
                    assert!(!ctx.will_discard());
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
                    Ok(())
                });
                assert_eq!(committed, !ctx.will_discard());
                if committed {
                    commits += 1;
                } else {
                    assert!(!ui.is_visible());
                    if let Some(w) = &worker {
                        assert!(!w.closed());
                        w.drain(|_| panic!("Discarded layout sent or cancelled input"));
                    }
                }
                let view = &wrapper.views["fx"];
                assert_eq!(view.mode, Mode::Native);
                let live = view.texture.live.as_ref();
                if committed {
                    assert!(live.is_some());
                }
                assert_eq!(live.map(|stream| stream.key), placement);
            },
        );
        assert_eq!(commits, 1);
        let view = &wrapper.views["fx"];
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
        if tick == 1 {
            assert!(
                view.texture.timeline.painted,
                "first upload cannot certify input"
            );
        } else if tick == 3 {
            assert!(out.platform_output.num_completed_passes > 1);
            assert!(
                !view.texture.timeline.painted,
                "the click reached the final pass"
            );
        }
        if let Some(tex) = &view.texture.image {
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
    drop(wrapper);
    assert!(worker.unwrap().closed());
}

/// Run the real scroll area, editor widget, Settings and final placement in
/// one egui pass. The test supplies pixels through the worker end of the mailbox.
struct Scene {
    ctx: Context,
    wrapper: Wrapper,
    viewport: Rect,
    size: [u32; 2],
    zoom: f32,
    pixels: f32,
    scroll: Option<Vec2>,
    settings: crate::preferences::Preferences,
    desktop: crate::Desktop,
    extensions: crate::extensions::Extensions,
}

struct Frame {
    surface: EditorSurface,
    rect: Rect,
    clip: Rect,
    image: Option<TextureId>,
    upload: Option<Color32>,
    settings_above: bool,
}

impl Frame {
    fn connect(&self) -> Mailbox {
        let key = self.surface.stream.unwrap();
        Mailbox::connect(key.nonce, [key.width, key.height], std::process::id()).unwrap()
    }
}

impl Scene {
    fn new() -> Self {
        let ctx = Context::default();
        ctx.global_style_mut(|s| s.animation_time = 0.);
        let mut wrapper = Wrapper::default();
        wrapper.open("fx", 7, true);
        Self {
            ctx,
            wrapper,
            viewport: Rect::from_min_size(pos2(24., 160.), vec2(360., 240.)),
            size: [320, 180],
            zoom: 1.,
            pixels: 1.25,
            scroll: None,
            settings: Default::default(),
            desktop: Default::default(),
            extensions: Default::default(),
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> Frame {
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1560., 900.))),
            focused: true,
            events,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(self.pixels);
        let ctx = &self.ctx;
        let view = self.wrapper.views.get_mut("fx").unwrap();
        let geometry = &mut self.wrapper.geometry;
        let mut rect = Rect::NOTHING;
        let mut surface = None;
        let out = ctx.run_ui(raw, |root| {
            geometry.begin();
            let active = view.mode == Mode::Native;
            if active {
                let mut ui = crate::layout::child(
                    root,
                    self.viewport,
                    Id::new("editor-body"),
                    egui::Layout::top_down(egui::Align::Min),
                );
                if let Some(offset) = self.scroll {
                    let id = ui.make_persistent_id(egui::IdSalt::new(("native-editor", "fx")));
                    let mut state = egui::scroll_area::State::load(ctx, id).unwrap();
                    state.offset = offset;
                    state.store(ctx, id);
                }
                let metrics = EditorMetrics {
                    width: self.size[0],
                    height: self.size[1],
                    dpi: (96. * self.pixels).round() as u32,
                    scale: self.zoom,
                    scale_status: ScaleStatus::Applied,
                };
                let fit = NativeFit::measure(&ui, metrics, self.zoom);
                native::show(&mut ui, geometry, "fx", self.zoom, fit, |ui, image, r| {
                    rect = image;
                    view.texture.paint(ui, image, r, self.size);
                });
            }
            assert!(
                self.settings
                    .draw(
                        ctx,
                        &mut self.desktop,
                        &mut self.extensions,
                        &Default::default(),
                        None,
                        false
                    )
                    .is_none()
            );
            if !ctx.will_discard() {
                let mut slot = geometry.finish(ctx).remove("fx");
                assert!(view.texture.finish(ctx, slot.as_mut(), active));
                surface = view.target(1, slot).surface;
            }
        });
        let surface = surface.unwrap();
        assert!(surface.ready_for_worker());
        let image = view.texture.image.as_ref().map(TextureHandle::id);
        let mut clip = Rect::NOTHING;
        let mut settings_above = false;
        let mut upload = None;
        if let Some(id) = image {
            let at = out
                .shapes
                .iter()
                .position(|s| matches!(&s.shape, egui::Shape::Mesh(m) if m.texture_id == id))
                .expect("The retained client must still be painted");
            clip = out.shapes[at].clip_rect;
            settings_above = out.shapes[at + 1..]
                .iter()
                .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Settings"));
            if let Some(delta) = out.textures_delta.set.get(&id).and_then(|v| v.last()) {
                let egui::ImageData::Color(color) = &delta.image;
                assert_eq!(color.size, self.size.map(|n| n as usize));
                upload = Some(color.pixels[0]);
            }
        }
        out.drop_without_applying_deltas();
        Frame {
            surface,
            rect,
            clip,
            image,
            upload,
            settings_above,
        }
    }
}

fn publish(worker: &Mailbox, red: u8) {
    let [w, h] = worker.size().map(|n| n as usize);
    assert!(worker.publish(&[0, 0, red, 255].repeat(w * h), w * 4));
}

fn inputs(worker: &Mailbox) -> Vec<Input> {
    let mut events = vec![];
    worker.drain(|event| events.extend(event));
    events
}

#[test]
fn texture_preview_tracks_real_frames_and_cancels_input_without_resizing_the_stream() {
    let mut h = Harness::new();
    let mut s = surface();
    let p = rect().center();
    assert_eq!(h.client.image_size(), None);
    assert!(!h.client.presented([200, 100], 1.));
    for events in [vec![], vec![Event::PointerMoved(p), button(p, true)]] {
        h.ctx
            .run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    let r = ui.interact(rect(), h.id, egui::Sense::click_and_drag());
                    h.client.paint(ui, rect(), &r, [200, 100]);
                    assert!(h.client.finish(ui.ctx(), Some(&mut s), true));
                },
            )
            .drop_without_applying_deltas();
    }
    assert!(inputs(&h.worker).iter().any(|e| e.kind == Input::DOWN));
    let original = s.stream;
    let preview = |client: &mut Client, s: &mut EditorSurface, width: f32, size| {
        let destination = Rect::from_min_size(rect().min, vec2(width, width * 0.5));
        let out = h.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
                focused: true,
                events: vec![Event::PointerMoved(p), button(p, true), button(p, false)],
                ..Default::default()
            },
            |ui| {
                client.preview(ui, destination, size);
                assert!(client.pass.is_none());
                assert!(client.finish(ui.ctx(), Some(s), true));
            },
        );
        let tex = client.image.as_ref().unwrap().id();
        let expected = match client.image_size().unwrap() {
            [200, 100] => destination,
            [300, 200] => destination.shrink2(vec2(width / 8., 0.)),
            other => panic!("Unexpected image size {other:?}"),
        };
        assert!(out.shapes.iter().any(|s| matches!(&s.shape,
            egui::Shape::Mesh(m) if m.texture_id == tex && m.calc_bounds() == expected
        )));
        out.drop_without_applying_deltas();
    };
    preview(&mut h.client, &mut s, 155., [200, 100]);
    assert_eq!(s.stream, original);
    assert_eq!(h.client.image_size(), Some([200, 100]));
    assert!(h.client.presented([200, 100], 1.));
    assert!(!h.client.presented([200, 100], 1.5));
    let mut cancelled = vec![];
    h.worker.drain(|e| cancelled.push(e));
    assert_eq!(cancelled, [None]);
    publish(&h.worker, 25);
    preview(&mut h.client, &mut s, 230., [200, 100]);
    assert_eq!(s.stream, original);
    assert_eq!(h.client.live.as_ref().unwrap().sequence, 2);
    h.worker
        .drain(|_| panic!("A preview sent input or repeated the reset"));

    s.scale = 1.5;
    let size = [300, 200];
    preview(&mut h.client, &mut s, 250., size);
    assert!(h.worker.closed());
    assert_ne!(s.stream, original);
    assert!(!h.client.presented(size, s.scale));
    assert_eq!(h.client.image_size(), Some([200, 100]));
    let key = s.stream.unwrap();
    let worker = Mailbox::connect(key.nonce, size, std::process::id()).unwrap();
    publish(&worker, 50);
    preview(&mut h.client, &mut s, 280., size);
    assert_eq!(s.stream, Some(key));
    assert!(h.client.presented(size, s.scale));
    assert!(!h.client.presented([200, 100], s.scale));
    assert_eq!(h.client.image_size(), Some(size));
    worker.drain(|_| panic!("The first image cannot authorize a preview click"));
}

#[test]
fn texture_resize_keeps_only_the_displayed_frame_until_the_new_stream_is_presented() {
    let mut scene = Scene::new();
    let first = scene.frame(vec![]);
    let a = first.connect();
    assert!(first.image.is_none());
    publish(&a, 11);
    let shown = scene.frame(vec![]);
    let original = shown.image.unwrap();
    assert_eq!(shown.upload, Some(Color32::from_rgb(11, 0, 0)));
    let p = shown.rect.center();
    scene.frame(vec![Event::PointerMoved(p), button(p, true)]);
    assert!(inputs(&a).iter().any(|e| e.kind == Input::DOWN));

    // The unread frame is obsolete as soon as the observed size changes.
    publish(&a, 12);
    scene.size = [400, 225];
    let larger = scene.frame(vec![button(p, false)]);
    assert!(a.closed());
    assert_eq!(larger.image, Some(original));
    assert_eq!(larger.upload, None);
    assert!(larger.rect.width() > shown.rect.width());
    let b = larger.connect();
    let waiting = scene.frame(vec![
        button(p, true),
        Event::Text("waiting".into()),
        Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0., 1.),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
        },
        button(p, false),
    ]);
    assert_eq!(waiting.surface.stream, larger.surface.stream);
    assert_eq!(waiting.image, Some(original));
    assert!(inputs(&b).is_empty());

    // A -> B -> A must never revive A's input, or upload B's delayed frame.
    publish(&b, 22);
    scene.size = [320, 180];
    let back = scene.frame(vec![]);
    assert!(b.closed());
    assert_ne!(back.surface.stream, first.surface.stream);
    assert_eq!(back.image, Some(original));
    assert_eq!(back.upload, None);
    let fresh = back.connect();
    publish(&fresh, 33);
    let ready = scene.frame(vec![button(p, true), button(p, false)]);
    assert_ne!(ready.image, Some(original));
    assert_eq!(ready.upload, Some(Color32::from_rgb(33, 0, 0)));
    assert!(inputs(&fresh).is_empty());
    scene.frame(vec![button(p, true), button(p, false)]);
    let sent = inputs(&fresh);
    assert_eq!(sent.len(), 2);
    assert_eq!((sent[0].kind, sent[0].x, sent[0].y), (Input::DOWN, 160, 90));
    assert_eq!(sent[1].kind, Input::UP);

    scene.size = [400, 225];
    let resized = scene.frame(vec![]);
    assert_eq!(resized.image, ready.image);
    let final_worker = resized.connect();
    publish(&final_worker, 44);
    let applied = scene.frame(vec![]);
    assert_ne!(applied.image, ready.image);
    assert_eq!(applied.upload, Some(Color32::from_rgb(44, 0, 0)));
    let center = applied.rect.center();
    scene.frame(vec![Event::PointerMoved(center), button(center, true)]);
    let hits = inputs(&final_worker);
    let down = hits.iter().find(|e| e.kind == Input::DOWN).unwrap();
    assert_eq!((down.x, down.y), (200, 112));
}

#[test]
fn texture_zoom_and_view_changes_revoke_input_even_at_the_same_client_size() {
    let mut scene = Scene::new();
    let worker = scene.frame(vec![]).connect();
    publish(&worker, 10);
    let original = scene.frame(vec![]);
    let p = original.rect.center();
    scene.frame(vec![Event::PointerMoved(p)]);
    let _ = inputs(&worker);
    scene.zoom = 1.5;
    let zoomed = scene.frame(vec![button(p, true)]);
    assert!(worker.closed());
    assert_eq!(zoomed.surface.scale, 1.5);
    assert_eq!(zoomed.image, original.image);
    let waiting = zoomed.connect();
    scene.frame(vec![button(p, false), Event::Text("late".into())]);
    assert!(inputs(&waiting).is_empty());
    publish(&waiting, 20);
    scene
        .wrapper
        .views
        .get_mut("fx")
        .unwrap()
        .set_mode(Mode::Parameters);
    let parameters = scene.frame(vec![]);
    assert!(waiting.closed());
    assert!(!parameters.surface.visible && parameters.image.is_none());
    scene
        .wrapper
        .views
        .get_mut("fx")
        .unwrap()
        .set_mode(Mode::Native);
    let reopened = scene.frame(vec![]);
    assert!(reopened.image.is_none());
    assert_ne!(reopened.surface.stream, zoomed.surface.stream);
    let second = reopened.connect();
    publish(&second, 30);
    assert_eq!(
        scene.frame(vec![]).upload,
        Some(Color32::from_rgb(30, 0, 0))
    );

    scene.size = [380, 210];
    let resizing = scene.frame(vec![]);
    assert!(resizing.image.is_some() && second.closed());
    let pending = resizing.connect();
    publish(&pending, 40);
    scene.wrapper.open("fx", 8, true);
    let replaced = scene.frame(vec![Event::PointerMoved(p), button(p, true)]);
    assert!(pending.closed());
    assert_ne!(replaced.surface.stream, resizing.surface.stream);
    assert!(replaced.image.is_none());
    assert!(inputs(&replaced.connect()).is_empty());
}

#[test]
fn texture_settings_drag_updates_every_frame_and_blocks_hits_only_under_the_window() {
    let mut scene = Scene::new();
    scene.settings.open = true;
    let ctx = scene.ctx.clone();
    let settings = || ctx.memory(|m| m.area_rect(Id::new("preferences"))).unwrap();
    let first = scene.frame(vec![]);
    let worker = first.connect();
    publish(&worker, 1);
    let shown = scene.frame(vec![]);
    let image = shown.image.unwrap();
    let mut tick = 1;
    let mut frame = |events, overlap| {
        tick += 1;
        publish(&worker, tick);
        let current = scene.frame(events);
        assert_eq!(current.surface.stream, first.surface.stream);
        assert_eq!(current.image, Some(image));
        assert_eq!(current.upload, Some(Color32::from_rgb(tick, 0, 0)));
        assert!(current.settings_above);
        assert_eq!(!current.surface.occlusions.is_empty(), overlap);
        assert_eq!(current.rect, shown.rect);
        current
    };
    frame(vec![], false);
    let before = settings();
    let title = before.center_top() + vec2(0., 15.);
    frame(vec![Event::PointerMoved(title), button(title, true)], false);
    let away = title + vec2(40., 16.);
    frame(vec![Event::PointerMoved(away)], false);
    assert!(ctx.dragged_id().is_some());
    assert!(settings().left() > before.left());
    let end = title + (shown.rect.center() - before.min);
    frame(vec![Event::PointerMoved(end)], true);
    let covered = frame(vec![button(end, false)], true);
    let overlap = settings().intersect(shown.rect);
    assert!(overlap.is_positive() && overlap.width() < shown.rect.width());
    assert_eq!(covered.surface.occlusions.as_slice().len(), 1);
    let under = overlap.center();
    frame(vec![Event::PointerMoved(under), button(under, true)], true);
    frame(vec![button(under, false)], true);
    assert!(inputs(&worker).is_empty());
    let visible = shown.rect.min + vec2(20., 20.);
    frame(
        vec![Event::PointerMoved(visible), button(visible, true)],
        true,
    );
    frame(vec![button(visible, false)], true);
    let hits = inputs(&worker);
    let down = hits.iter().find(|e| e.kind == Input::DOWN).unwrap();
    assert_eq!((down.x, down.y), (25, 25));
    assert_eq!(hits.last().unwrap().kind, Input::UP);
}

#[test]
fn texture_scroll_and_viewport_resize_keep_the_full_client_at_fractional_dpi() {
    let mut scene = Scene::new();
    scene.viewport = Rect::from_min_size(pos2(24., 160.), vec2(240., 150.));
    scene.size = [640, 360];
    let first = scene.frame(vec![]);
    let worker = first.connect();
    publish(&worker, 55);
    let shown = scene.frame(vec![]);
    scene.frame(vec![]);
    scene.scroll = Some(vec2(60., 24.));
    let scrolled = scene.frame(vec![]);
    let s = scrolled.surface;
    assert_eq!((s.scroll_x, s.scroll_y), (75, 30));
    assert_eq!(scrolled.image, shown.image);
    assert_eq!(s.stream, first.surface.stream);
    assert!(scrolled.clip.right() < scene.viewport.right());
    assert!(scrolled.clip.bottom() < scene.viewport.bottom());
    let p = scene.viewport.min + vec2(16., 8.);
    scene.frame(vec![Event::PointerMoved(p), button(p, true)]);
    scene.frame(vec![button(p, false)]);
    let hits = inputs(&worker);
    let down = hits.iter().find(|e| e.kind == Input::DOWN).unwrap();
    assert_eq!((down.x, down.y), (95, 40));

    scene.scroll = None;
    scene.pixels = 1.75;
    scene.viewport = Rect::from_min_size(pos2(24.25, 160.75), vec2(420., 300.));
    let full = scene.frame(vec![]);
    assert_eq!(full.surface.stream, first.surface.stream);
    assert_eq!(full.image, shown.image);
    assert!(full.upload.is_none());
    assert_eq!((full.surface.width, full.surface.height), (640, 360));
    assert_eq!((full.surface.scroll_x, full.surface.scroll_y), (0, 0));
    assert_eq!(full.rect.min, pos2(43. / scene.pixels, 282. / scene.pixels));
}

#[cfg(target_os = "macos")]
#[test]
fn cocoa_command_is_distinct_from_control_in_focused_input() {
    let mut h = Harness::new();
    let p = pos2(60., 50.);
    let events = [Modifiers::MAC_CMD, Modifiers::CTRL].map(|modifiers| Event::Key {
        key: Key::ArrowLeft,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    });
    let mut batch = vec![button(p, true), button(p, false)];
    batch.extend(events);
    let got = h.pass(&mut surface(), p, batch, true);
    assert_eq!(got[2].unwrap().modifiers, Input::COMMAND);
    assert_eq!(got[3].unwrap().modifiers, Input::CTRL);
}

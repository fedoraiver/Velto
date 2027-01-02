//! Drive the same floating frame, toolbar, final geometry and texture as the
//! desktop. The worker end of the mailbox belongs to two synthetic controls.
use super::*;
use serde_json::json;

const PIXELS: f32 = 1.25;

struct Window {
    ctx: Context,
    studio: crate::Studio,
    doc: crate::Document,
    surface: Option<EditorSurface>,
    tabs: [Pos2; 2],
}

impl Window {
    fn new() -> Self {
        let ctx = Context::default();
        ctx.global_style_mut(|s| s.animation_time = 0.);
        let doc = serde_json::from_value(json!({
            "file":"mock.velto","revision":42,"source":"",
            "project":{"id":"mock","id_persisted":true,"title":"Mock","tempo":120.,
                "meter":[4,4],"bars":1,"sections":[],"tracks":[{"id":"keys","name":"Keys",
                "sound":"sine","color":[0,0,0],"line":1,"gain_db":0.,"pan":0.,
                "mute":false,"solo":false,"clips":[],"inserts":[{"id":"slot",
                "latency_frames":0,"device":{"instance_id":"fx","format":"vst3",
                "class_id":"demo","bypassed":false}}]}]}
        }))
        .unwrap();
        let mut studio = crate::Studio::default();
        studio.wrapper.open("fx", 7, true);
        Self {
            ctx,
            studio,
            doc,
            surface: None,
            tabs: [Pos2::ZERO; 2],
        }
    }

    fn metrics(&mut self, percent: u16, [width, height]: [u32; 2]) {
        self.studio.desktop.wrapper_layout = serde_json::from_value(json!({
            "windows":{"fx":{"zoom":percent}}
        }))
        .unwrap();
        self.studio.settings.plugins.observe_wrapper_hosts(&json!({
            "ok":true,"result":{"revision":42,"failed":[],"hosts":[{"generation":7,
            "instances":[{"instance":"fx","editor_supported":true,"editor_open":true,
            "editor_metrics":{"width":width,"height":height,"dpi":120,
            "scale":f32::from(percent)/100.,"scale_status":"applied"}}]}]}
        }));
        self.studio.settings.plugins.parameters.sync(&self.doc);
    }

    fn frame(&mut self, events: Vec<Event>, focused: bool) -> Option<u8> {
        self.frame_with(events, focused, |_, _, _| {})
    }

    fn frame_with(
        &mut self,
        events: Vec<Event>,
        focused: bool,
        mut after: impl FnMut(&mut Ui, &mut crate::Studio, &crate::Document),
    ) -> Option<u8> {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1300., 850.));
        let mut raw = RawInput {
            screen_rect: Some(screen),
            events,
            focused,
            ..Default::default()
        };
        raw.viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(PIXELS);
        let out = self.ctx.run_ui(raw, |ui| {
            let mut work = screen;
            assert!(self.studio.wrappers(ui, &mut work, &self.doc).is_none());
            after(ui, &mut self.studio, &self.doc);
            if !ui.ctx().will_discard() {
                let wrapper = &mut self.studio.wrapper;
                #[cfg(windows)]
                {
                    assert!(wrapper.dispatch_placements(
                        ui.ctx(),
                        self.doc.revision,
                        |_, _| Ok(())
                    ));
                    self.surface = wrapper.views["fx"].visible_target().copied();
                }
                #[cfg(not(windows))]
                {
                    self.surface = wrapper.geometry.finish(ui.ctx()).remove("fx");
                    let view = wrapper.views.get_mut("fx").unwrap();
                    assert!(view.texture.finish(
                        ui.ctx(),
                        self.surface.as_mut(),
                        view.mode == Mode::Native
                    ));
                }
            }
        });
        self.tabs = ["Parameters", "Native"].map(|label| {
            out.shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .unwrap_or(Pos2::ZERO)
        });
        let upload = self.studio.wrapper.views["fx"]
            .texture
            .image
            .as_ref()
            .and_then(|tex| {
                let delta = out.textures_delta.set.get(&tex.id())?.last()?;
                let egui::ImageData::Color(image) = &delta.image;
                Some(image.pixels[0].r())
            });
        out.drop_without_applying_deltas();
        upload
    }

    fn ready() -> (Self, Mailbox, Pos2) {
        let mut w = Self::new();
        let size = [640, 320];
        w.metrics(100, size);
        for _ in 0..5 {
            w.frame(vec![], true);
        }
        let s = w.surface.unwrap();
        let peer = Mailbox::connect(s.stream.unwrap().nonce, size, std::process::id()).unwrap();
        #[cfg(windows)]
        assert!(peer.request_native());
        publish(&peer, 1);
        assert_eq!(w.frame(vec![], true), Some(1));
        let p = pos2((s.x as f32 + 160.) / PIXELS, (s.y as f32 + 160.) / PIXELS);
        w.frame(vec![Event::PointerMoved(p)], true);
        inputs(&peer);
        (w, peer, p)
    }

    fn tab(&mut self, index: usize) {
        let p = self.tabs[index];
        assert_ne!(p, Pos2::ZERO);
        self.frame(vec![Event::PointerMoved(p), button(p, true)], true);
        self.frame(vec![button(p, false)], true);
    }
}

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn codes(peer: &Mailbox) -> Vec<(u8, u16)> {
    inputs(peer).iter().map(|e| (e.kind, e.code)).collect()
}

#[cfg(windows)]
#[test]
fn hybrid_shared_gpu_frame_never_routes_drag_or_keys_even_with_no_cpu_upload() {
    let mut scene = Scene::new();
    scene.pixels = 1.5;
    let first = scene.frame(vec![]);
    let peer = first.connect();
    let client = &mut scene.wrapper.views.get_mut("fx").unwrap().texture;
    let live = client.live.as_mut().unwrap();
    assert!(live.channel.offer_texture(1));
    assert!(peer.request_native());
    assert!(peer.accept_texture(1));
    assert!(peer.publish_texture());
    assert!(live.channel.begin_texture_read());
    // Stand in for the private DX12 image and its completed copy. Keep the
    // actual widget, final layout checks and mailbox on the GPU path.
    client.image = Some(scene.ctx.load_texture(
        "Simulated shared editor",
        egui::ColorImage::filled([320, 180], Color32::GRAY),
        TextureOptions::LINEAR,
    ));
    live.gpu_frame = true;
    live.publication = 1;
    assert!(live.channel.finish_texture_read());
    let p = first.rect.min + vec2(80., 60.);
    scene.frame(vec![
        Event::PointerMoved(p),
        button(p, true),
        button(p, false),
    ]);
    assert!(inputs(&peer).is_empty());
    scene.frame(vec![Event::PointerMoved(p)]);
    inputs(&peer);
    scene.frame(vec![button(p, true)]);
    let end = p - vec2(0., 20.);
    scene.frame(vec![Event::PointerMoved(end), button(end, false)]);
    assert!(inputs(&peer).is_empty());
    scene.frame(vec![
        key(Key::A, true),
        Event::Text("a".into()),
        key(Key::A, false),
    ]);
    assert!(codes(&peer).is_empty());
    assert_eq!(peer.sequence(), 0);
}

#[cfg(not(windows))]
#[test]
fn texture_native_click_owns_navigation_and_text_until_another_widget_takes_focus() {
    let (mut w, peer, p) = Window::ready();
    w.studio.desktop.keys.push(crate::actions::Binding {
        key: "f12".into(),
        command: crate::Action::Source.id().into(),
        priority: 10,
        ..Default::default()
    });
    let shortcut = |ui: &mut Ui, studio: &mut crate::Studio, doc: &crate::Document| {
        studio.shortcut(ui.ctx(), doc, crate::layout::Panel::Arrangement, "main")
    };
    w.frame_with(vec![key(Key::F12, true)], true, |ui, studio, doc| {
        assert_eq!(shortcut(ui, studio, doc), Some(crate::Action::Source));
    });
    w.frame_with(vec![key(Key::F12, false)], true, |ui, studio, doc| {
        assert_eq!(shortcut(ui, studio, doc), None);
    });
    assert!(inputs(&peer).is_empty());
    w.frame(vec![button(p, true), button(p, false)], true);
    assert_eq!(codes(&peer), [(Input::DOWN, 0), (Input::UP, 0)]);
    let owner = w.ctx.memory(|m| m.focused()).unwrap();
    for (k, vk) in [
        (Key::Tab, 9),
        (Key::ArrowUp, 38),
        (Key::ArrowLeft, 37),
        (Key::Escape, 27),
        (Key::F12, 123),
    ] {
        w.frame_with(
            vec![key(k, true), key(k, false)],
            true,
            |ui, studio, doc| {
                assert!(!ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { .. }))));
                assert_eq!(shortcut(ui, studio, doc), None);
                assert!(studio.extensions.pending.is_none());
            },
        );
        assert_eq!(codes(&peer), [(Input::KEY_DOWN, vk), (Input::KEY_UP, vk)]);
        assert!(w.ctx.memory(|m| m.has_focus(owner)));
    }
    let outside = pos2(4., 4.);
    w.frame(
        vec![Event::PointerMoved(outside), Event::Text("a".into())],
        true,
    );
    assert!(codes(&peer).contains(&(Input::CHAR, 97)));

    let mut text = String::new();
    let mut field = |ui: &mut Ui, _: &mut crate::Studio, _: &crate::Document| {
        ui.text_edit_singleline(&mut text).request_focus();
    };
    w.frame_with(vec![], true, &mut field);
    let mut cancelled = Vec::new();
    peer.drain(|e| cancelled.push(e));
    assert_eq!(cancelled, [None]);
    w.frame_with(vec![Event::Text("b".into())], true, &mut field);
    assert_eq!(text, "b");
    assert!(inputs(&peer).is_empty());
}

#[cfg(not(windows))]
#[test]
fn texture_native_relayout_delivers_each_click_key_and_drag_release_once() {
    let (mut w, peer, p) = Window::ready();
    let end = p + vec2(20., -20.);
    let mut redraw = |events| {
        let mut passes = 0;
        w.frame_with(events, true, |ui, _, _| {
            passes += 1;
            if passes == 1 {
                ui.ctx()
                    .request_discard("Repeat layout after collecting editor input");
            }
        });
        assert!(passes > 1);
        inputs(&peer)
    };
    let down = redraw(vec![button(p, true), key(Key::A, true)]);
    assert_eq!(
        down.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [Input::DOWN, Input::KEY_DOWN]
    );
    let up = redraw(vec![
        Event::PointerMoved(end),
        button(end, false),
        key(Key::A, false),
    ]);
    assert_eq!(
        up.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [Input::MOVE, Input::UP, Input::KEY_UP]
    );
    assert_eq!((up[1].x, up[1].y), (185, 135));
    assert!(redraw(vec![]).is_empty());
}

#[test]
fn texture_native_relayout_rechecks_a_late_cover_before_forwarding_the_press() {
    let mut h = Harness::new();
    let mut s = surface();
    let p = rect().center();
    for events in [
        vec![],
        vec![Event::PointerMoved(p), button(p, true), key(Key::A, true)],
    ] {
        let mut passes = 0;
        h.ctx
            .run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 240.))),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    passes += 1;
                    let r = ui.interact(rect(), h.id, egui::Sense::click_and_drag());
                    h.client.paint(ui, rect(), &r, h.worker.size());
                    if passes == 1 {
                        ui.ctx()
                            .request_discard("Recheck the final editor occlusion");
                    } else {
                        s.occlusions = Occlusions::EMPTY;
                        s.occlusions
                            .push(Occlusion {
                                left: 40,
                                top: 30,
                                right: 80,
                                bottom: 60,
                            })
                            .unwrap();
                        assert!(h.client.finish(ui.ctx(), Some(&mut s), true));
                    }
                },
            )
            .drop_without_applying_deltas();
        assert!(passes > 1);
    }
    assert!(inputs(&h.worker).is_empty());
    assert!(!h.ctx.egui_wants_keyboard_input());
}

#[cfg(not(windows))]
#[test]
fn texture_native_dense_motion_preserves_buttons_key_order_and_final_coordinates() {
    let (mut w, peer, p) = Window::ready();
    let mut events = vec![button(p, true)];
    for k in [true, false] {
        let direction = if k { 1. } else { -1. };
        events.extend((0..=CAPACITY).map(|i| {
            Event::PointerMoved(p + vec2(direction * 16. * i as f32 / CAPACITY as f32, 0.))
        }));
        events.push(key(Key::B, k));
    }
    events.push(button(p - vec2(16., 0.), false));
    w.frame(events, true);
    let batch = inputs(&peer);
    assert_eq!(
        batch.iter().map(|e| e.kind).collect::<Vec<_>>(),
        [
            Input::DOWN,
            Input::MOVE,
            Input::KEY_DOWN,
            Input::MOVE,
            Input::KEY_UP,
            Input::UP
        ]
    );
    assert_eq!((batch[1].x, batch[3].x, batch[5].x), (180, 140, 140));
}

#[cfg(not(windows))]
#[test]
fn texture_native_focus_loss_in_one_batch_cancels_and_requires_a_new_click() {
    let (mut w, peer, p) = Window::ready();
    w.frame(vec![button(p, true), key(Key::A, true)], true);
    assert!(codes(&peer).contains(&(Input::KEY_DOWN, 65)));
    w.frame(
        vec![
            Event::WindowFocused(false),
            Event::WindowFocused(true),
            button(p, false),
            Event::Text("stale".into()),
        ],
        true,
    );
    let mut cancelled = Vec::new();
    peer.drain(|e| cancelled.push(e));
    assert_eq!(cancelled, [None]);
    assert!(!w.ctx.egui_wants_keyboard_input());
    w.frame(vec![Event::Text("late".into())], true);
    assert!(inputs(&peer).is_empty());
    w.frame(
        vec![button(p, true), button(p, false), Event::Text("x".into())],
        true,
    );
    assert!(codes(&peer).contains(&(Input::CHAR, 120)));
}

#[test]
fn texture_native_fast_drag_uses_the_pressed_pixel_and_keeps_the_release_outside() {
    let mut scene = Scene::new();
    let peer = scene.frame(vec![]).connect();
    publish(&peer, 1);
    let rect = scene.frame(vec![]).rect;
    let p = rect.center();
    let outside = rect.right_center() + vec2(16., 0.);
    scene.frame(vec![Event::PointerMoved(p)]);
    inputs(&peer);
    scene.frame(vec![
        button(p, true),
        Event::PointerMoved(outside),
        button(outside, false),
    ]);
    let batch = inputs(&peer);
    let drag = batch
        .iter()
        .filter(|e| e.kind != Input::LEAVE)
        .map(|e| (e.kind, e.x, e.y))
        .collect::<Vec<_>>();
    assert_eq!(
        drag,
        [
            (Input::DOWN, 160, 90),
            (Input::MOVE, 340, 90),
            (Input::UP, 340, 90)
        ]
    );

    scene.frame(vec![
        button(outside, true),
        Event::PointerMoved(p),
        button(p, false),
    ]);
    assert!(
        !inputs(&peer)
            .iter()
            .any(|e| matches!(e.kind, Input::DOWN | Input::DOUBLE | Input::UP))
    );
    assert!(!scene.ctx.egui_wants_keyboard_input());
}

#[test]
fn texture_native_wheel_does_not_scroll_the_wrapper_on_later_frames() {
    let mut scene = Scene::new();
    scene.size = [800, 600];
    let peer = scene.frame(vec![]).connect();
    publish(&peer, 1);
    scene.frame(vec![]);
    let p = scene.viewport.min + vec2(40., 40.);
    scene.frame(vec![Event::PointerMoved(p)]);
    inputs(&peer);
    scene.frame(vec![Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: vec2(0., -3.),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
    }]);
    assert_eq!(codes(&peer), [(Input::WHEEL, (-360i16) as u16)]);
    for _ in 0..8 {
        assert_eq!(scene.frame(vec![]).surface.scroll_y, 0);
    }
    assert!(inputs(&peer).is_empty());
}

#[cfg(not(windows))]
#[test]
fn texture_native_clipboard_strokes_and_committed_text_stay_with_the_clicked_widget() {
    let (mut w, peer, p) = Window::ready();
    w.frame(vec![button(p, true), button(p, false)], true);
    inputs(&peer);
    let mut batch = vec![Event::ModifiersChanged(Modifiers::CTRL)];
    for (event, k) in [
        (Event::Copy, Key::C),
        (Event::Cut, Key::X),
        (Event::Paste("private".into()), Key::V),
    ] {
        batch.push(event);
        batch.push(Event::Key {
            key: k,
            physical_key: Some(k),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::CTRL,
        });
    }
    batch.push(Event::ModifiersChanged(Modifiers::NONE));
    batch.push(Event::Ime(egui::ImeEvent::Commit("é".into())));
    w.frame_with(batch, true, |ui, _, _| {
        assert!(!ui.input(|i| i.events.iter().any(|e| matches!(
            e,
            Event::Copy | Event::Cut | Event::Paste(_) | Event::Key { .. } | Event::Ime(_)
        ))));
    });
    let received = inputs(&peer);
    let mut expected = vec![(Input::MODIFIERS, 0, Input::CTRL)];
    for vk in [67, 88, 86] {
        expected.push((Input::KEY_DOWN, vk, Input::CTRL));
        expected.push((Input::KEY_UP, vk, Input::CTRL));
    }
    expected.extend([(Input::MODIFIERS, 0, 0), (Input::CHAR, 233, 0)]);
    assert_eq!(
        received
            .iter()
            .map(|e| (e.kind, e.code, e.modifiers))
            .collect::<Vec<_>>(),
        expected
    );
}

#[derive(Default)]
struct Controls {
    lit: bool,
    level: u8,
    held: Option<(i16, i16)>,
}

impl Controls {
    fn pump(&mut self, worker: &Mailbox) {
        let [width, height] = worker.size().map(|v| v as i16);
        let before = (self.lit, self.level);
        worker.drain(|event| {
            let Some(Input {
                kind, x, y, code, ..
            }) = event
            else {
                self.held = None;
                return;
            };
            let button = (width / 4, height / 2);
            let knob = (width * 3 / 4, height / 2);
            match kind {
                Input::DOWN => {
                    assert!((x, y) == button || (x, y) == knob);
                    self.held = Some((x, y));
                }
                Input::UP => {
                    if self.held.take() == Some(button) && (x, y) == button {
                        self.lit = !self.lit;
                    }
                }
                Input::MOVE if self.held == Some(knob) => self.level = (knob.1 - y) as u8,
                Input::WHEEL if (x, y) == knob => self.level += (code / 120) as u8,
                _ => {}
            }
        });
        if before != (self.lit, self.level) {
            publish(worker, 1 + u8::from(self.lit) * 100 + self.level);
        }
    }
}

#[test]
fn editor_launch_first_frame_to_interactive_benchmark() {
    use std::time::Instant;
    let mut scene = Scene::new();
    let start = Instant::now();
    let first = scene.frame(vec![]);
    let worker = first.connect();
    let placed = Instant::now();
    let mut controls = Controls::default();
    let [width, height] = scene.size;
    let at = pos2(
        (first.surface.x as f32 + (width / 4) as f32) / scene.pixels,
        (first.surface.y as f32 + (height / 2) as f32) / scene.pixels,
    );
    let press = || vec![Event::PointerMoved(at), button(at, true)];
    publish(&worker, 1);
    let published = Instant::now();
    let upload = scene.frame(press());
    assert_eq!(upload.upload, Some(Color32::from_rgb(1, 0, 0)));
    assert!(inputs(&worker).is_empty());
    let presented = Instant::now();
    scene.frame(vec![button(at, false)]);
    assert!(inputs(&worker).iter().all(|e| e.kind != Input::UP));
    scene.frame(press());
    controls.pump(&worker);
    assert!(controls.held.is_some());
    let interactive = Instant::now();
    scene.frame(vec![button(at, false)]);
    controls.pump(&worker);
    assert!(controls.lit && controls.held.is_none());
    let feedback = scene.frame(vec![]);
    assert_eq!(first.surface.stream, feedback.surface.stream);
    assert_eq!(feedback.upload, Some(Color32::from_rgb(101, 0, 0)));
    eprintln!(
        "headless layout+mailbox={:?} synthetic publish={:?} upload={:?} release+accepted press={:?} response={:?}",
        placed - start,
        published - placed,
        presented - published,
        interactive - presented,
        interactive.elapsed()
    );
}

#[cfg(not(windows))]
#[test]
fn texture_floating_controls_change_the_next_frame_at_open_zoom_and_tab_return() {
    let mut w = Window::new();
    let mut previous: Option<Mailbox> = None;
    for (percent, size, reopen) in [
        (100, [640, 320], false),
        (150, [960, 480], false),
        (150, [960, 480], true),
    ] {
        if reopen {
            w.tab(0);
            assert!(w.surface.is_none() && previous.as_ref().unwrap().closed());
            w.tab(1);
        } else {
            w.metrics(percent, size);
        }
        for _ in 0..5 {
            w.frame(vec![], true);
        }
        assert!(previous.as_ref().is_none_or(Mailbox::closed));
        let s = w.surface.unwrap();
        assert!(s.visible && s.occlusions.is_empty());
        assert_eq!(s.scale, f32::from(percent) / 100.);
        let key = s.stream.unwrap();
        let worker = Mailbox::connect(key.nonce, size, std::process::id()).unwrap();
        let mut controls = Controls::default();
        publish(&worker, 1);
        assert_eq!(w.frame(vec![], true), Some(1));
        w.frame(vec![], true);
        let s = w.surface.unwrap();
        assert_eq!(s.stream, Some(key));
        assert_eq!((s.scroll_x, s.scroll_y), (0, 0));
        let at = |x: u32, y: u32| {
            pos2(
                (s.x as f32 + x as f32) / PIXELS,
                (s.y as f32 + y as f32) / PIXELS,
            )
        };
        let [width, height] = size;
        let a = at(width / 4, height / 2);
        let b = at(width * 3 / 4, height / 2);
        w.frame(vec![Event::PointerMoved(a), button(a, true)], true);
        controls.pump(&worker);
        assert!(controls.held.is_some());
        w.frame(vec![button(a, false)], true);
        controls.pump(&worker);
        assert!(controls.lit && controls.held.is_none());
        assert_eq!(w.frame(vec![], true), Some(101));

        w.frame(vec![Event::PointerMoved(b), button(b, true)], true);
        controls.pump(&worker);
        let end = at(width / 4, height / 2 - 20);
        w.frame(vec![Event::PointerMoved(end)], true);
        controls.pump(&worker);
        assert_eq!(controls.level, 20);
        assert_eq!(w.frame(vec![button(end, false)], true), Some(121));
        controls.pump(&worker);
        assert!(controls.held.is_none());
        w.frame(
            vec![
                Event::PointerMoved(b),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta: vec2(0., 1.),
                    modifiers: Modifiers::NONE,
                    phase: egui::TouchPhase::Move,
                },
            ],
            true,
        );
        controls.pump(&worker);
        assert_eq!(controls.level, 21);
        assert_eq!(w.frame(vec![], true), Some(122));
        w.frame(vec![Event::PointerMoved(a), button(a, true)], true);
        controls.pump(&worker);
        assert!(controls.held.is_some());
        w.frame(vec![], false);
        controls.pump(&worker);
        assert!(controls.held.is_none());
        w.frame(vec![button(a, false)], true);
        controls.pump(&worker);
        assert!(controls.lit);
        previous = Some(worker);
    }
}

// Full Studio passes with an actual window-owner binding. These exercise the
// Windows replacement for the synthetic texture input tests on other platforms.
#[cfg(windows)]
mod hybrid {
    use super::*;

    fn confirm(w: &mut Window, peer: &Mailbox) {
        let view = w.studio.wrapper.views.get_mut("fx").unwrap();
        view.applied = Some(view.pending.take().unwrap().1);
        view.confirmed = true;
        w.frame(vec![], true);
        assert!(peer.presented_native(true));
        w.frame(vec![], true);
        w.frame(vec![], true);
        assert!(peer.native_visible() && !peer.preview_requested());
    }

    fn without_preview() -> (Window, Mailbox, Rect) {
        let mut w = Window::new();
        let size = [640, 320];
        w.metrics(100, size);
        for _ in 0..5 {
            w.frame(vec![], true);
        }
        let key = w.surface.unwrap().stream.unwrap();
        let peer = Mailbox::connect(key.nonce, size, std::process::id()).unwrap();
        assert!(peer.request_native() && !peer.preview_requested());
        confirm(&mut w, &peer);
        assert_eq!(peer.sequence(), 0);
        let rect = w
            .ctx
            .memory(|m| m.area_rect(Id::new(("wrapper-window", "fx"))))
            .unwrap();
        (w, peer, rect)
    }

    #[test]
    fn only_a_wrapper_gesture_requests_capture_and_release_stops_it_before_confirmation() {
        let (mut w, peer, rect) = without_preview();
        let s = w.surface.unwrap();
        let p = pos2((s.x as f32 + 80.) / PIXELS, (s.y as f32 + 80.) / PIXELS);
        w.frame(vec![Event::PointerMoved(p), button(p, true)], true);
        w.frame(vec![Event::PointerMoved(p + vec2(20., 0.))], true);
        assert!(w.ctx.dragged_id().is_some());
        assert!(!peer.preview_requested() && peer.native_visible());
        w.frame(vec![button(p, false)], true);
        let title = rect.center_top() + vec2(0., 18.);
        w.frame(vec![Event::PointerMoved(title), button(title, true)], true);
        assert!(peer.preview_requested() && peer.native_visible());
        let moved = title + vec2(56., 28.);
        w.frame(vec![Event::PointerMoved(moved)], true);
        assert!(peer.preview_requested() && !peer.native_permitted());
        publish(&peer, 9);
        assert_eq!(w.frame(vec![], true), Some(9));
        assert!(peer.preview_requested() && peer.can_composite());
        let image = w.studio.wrapper.views["fx"].texture.snapshot().unwrap();
        w.frame(vec![button(moved, false)], true);
        assert!(!peer.preview_requested() && !peer.native_permitted());
        confirm(&mut w, &peer);
        assert_eq!(w.studio.wrapper.views["fx"].texture.snapshot(), Some(image));
        assert!(inputs(&peer).is_empty());
    }

    #[test]
    fn drag_payload_only_requests_capture_inside_the_client() {
        let (mut w, peer, _) = without_preview();
        let s = w.surface.unwrap();
        let inside = pos2((s.x as f32 + 20.) / PIXELS, (s.y as f32 + 20.) / PIXELS);
        w.frame(
            vec![Event::PointerMoved(Pos2::ZERO), button(Pos2::ZERO, true)],
            true,
        );
        for (p, expected) in [(Pos2::ZERO, false), (inside, true), (Pos2::ZERO, false)] {
            w.frame_with(vec![Event::PointerMoved(p)], true, |ui, _, _| {
                egui::DragAndDrop::set_payload(ui.ctx(), 1_u32);
            });
            assert_eq!(peer.preview_requested(), expected);
        }
        egui::DragAndDrop::clear_payload(&w.ctx);
    }

    #[test]
    fn cancelled_drag_cannot_renew_capture_on_pointer_reentry() {
        let (mut w, peer, _) = without_preview();
        let s = w.surface.unwrap();
        let p = pos2((s.x as f32 + 30.) / PIXELS, (s.y as f32 + 30.) / PIXELS);
        w.frame(vec![Event::PointerMoved(p), button(p, true)], true);
        egui::DragAndDrop::set_payload(&w.ctx, 1_u32);
        w.frame(vec![Event::PointerMoved(p)], true);
        assert!(peer.preview_requested());
        w.frame(vec![Event::PointerGone], true);
        assert!(!peer.preview_requested());
        for _ in 0..40 {
            w.frame(vec![Event::PointerMoved(p)], true);
            assert!(egui::DragAndDrop::has_any_payload(&w.ctx));
            assert!(!peer.preview_requested() && peer.native_visible());
        }
        w.frame(vec![button(p, false)], true);
        egui::DragAndDrop::set_payload(&w.ctx, 1_u32);
        w.frame(vec![Event::PointerMoved(p)], true);
        assert!(!peer.preview_requested());
        w.frame(vec![button(p, true)], true);
        assert!(peer.preview_requested());
    }

    #[test]
    fn animated_fold_requests_a_preview_then_retires_its_source() {
        let (mut w, peer, _) = without_preview();
        w.ctx.global_style_mut(|style| style.animation_time = 0.2);
        let p = w
            .ctx
            .read_response(Id::new(("wrapper-fold", "fx")))
            .unwrap()
            .rect
            .center();
        w.frame(vec![Event::PointerMoved(p), button(p, true)], true);
        assert!(peer.preview_requested());
        publish(&peer, 15);
        assert_eq!(w.frame(vec![], true), Some(15));
        let image = w.studio.wrapper.views["fx"].texture.snapshot().unwrap();
        w.frame(vec![button(p, false)], true);
        assert!(peer.closed() && !peer.preview_requested());
        assert!(w.surface.is_none());
        assert_eq!(w.studio.wrapper.views["fx"].texture.snapshot(), Some(image));
    }

    #[test]
    fn preview_never_takes_navigation_or_clipboard_from_studio() {
        let (mut w, peer, p) = Window::ready();
        w.frame(vec![button(p, true), button(p, false)], true);
        w.frame_with(
            vec![key(Key::F12, true), Event::Copy, Event::Paste("abc".into())],
            true,
            |ui, _, _| {
                if ui.input(|i| i.key_pressed(Key::F12)) {
                    assert!(ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Paste(_)))));
                }
            },
        );
        assert!(!w.ctx.egui_wants_keyboard_input());
        assert!(inputs(&peer).is_empty());
    }

    #[test]
    fn relayout_during_a_preview_never_replays_a_click() {
        let (mut w, peer, p) = Window::ready();
        let mut passes = 0;
        w.frame_with(
            vec![button(p, true), key(Key::A, true)],
            true,
            |ui, _, _| {
                passes += 1;
                if passes == 1 {
                    ui.ctx().request_discard("Recalculate bounds");
                }
            },
        );
        assert!(passes >= 2);
        w.frame(vec![key(Key::A, false), button(p, false)], true);
        assert!(inputs(&peer).is_empty());
    }

    #[test]
    fn dense_motion_cannot_fill_the_queue_behind_a_preview() {
        let (mut w, peer, p) = Window::ready();
        let mut events = vec![button(p, true)];
        for k in 0..512 {
            events.push(Event::PointerMoved(p + vec2((k % 20) as f32, 1.)));
        }
        events.push(button(p, false));
        w.frame(events, true);
        peer.drain(|_| panic!("no input or overflow cancellation expected"));
    }

    #[test]
    fn changing_focus_during_preview_does_not_send_stale_text() {
        let (mut w, peer, p) = Window::ready();
        w.frame(vec![button(p, true)], true);
        w.frame(
            vec![Event::WindowFocused(false), Event::Text("old".into())],
            false,
        );
        w.frame(vec![Event::WindowFocused(true), button(p, false)], true);
        assert!(!w.ctx.egui_wants_keyboard_input());
        assert!(inputs(&peer).is_empty());
    }

    #[test]
    fn unbound_image_never_acquires_window_input() {
        let mut w = Window::new();
        let size = [640, 320];
        w.metrics(100, size);
        for _ in 0..5 {
            w.frame(vec![], true);
        }
        let s = w.surface.unwrap();
        let peer = Mailbox::connect(s.stream.unwrap().nonce, size, std::process::id()).unwrap();
        publish(&peer, 1);
        assert!(!peer.request_native());
        let p = pos2((s.x as f32 + 160.) / PIXELS, (s.y as f32 + 160.) / PIXELS);
        for _ in 0..3 {
            w.frame(
                vec![
                    Event::PointerMoved(p),
                    button(p, true),
                    button(p, false),
                    key(Key::B, true),
                ],
                true,
            );
        }
        assert!(!peer.native_permitted() && inputs(&peer).is_empty());
    }

    #[test]
    fn resizing_and_switching_tabs_require_a_new_native_binding() {
        let (mut w, peer, _) = Window::ready();
        let size = [960, 480];
        w.metrics(150, size);
        for _ in 0..5 {
            w.frame(vec![], true);
        }
        assert!(peer.closed());
        let key = w.surface.unwrap().stream.unwrap();
        let next = Mailbox::connect(key.nonce, size, std::process::id()).unwrap();
        assert!(next.request_native() && !next.native_permitted());
        publish(&next, 43);
        assert_eq!(w.frame(vec![], true), Some(43));
        w.tab(0);
        assert!(next.closed() && w.surface.is_none());
        w.tab(1);
        for _ in 0..5 {
            w.frame(vec![], true);
        }
        let reopened = w.surface.unwrap().stream.unwrap();
        assert_ne!(key.nonce, reopened.nonce);
        let next = Mailbox::connect(reopened.nonce, size, std::process::id()).unwrap();
        assert!(next.request_native() && !next.native_permitted());
    }
}

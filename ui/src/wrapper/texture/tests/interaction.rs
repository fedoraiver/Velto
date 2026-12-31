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
            if !ui.ctx().will_discard() {
                let wrapper = &mut self.studio.wrapper;
                self.surface = wrapper.geometry.finish(ui.ctx()).remove("fx");
                let view = wrapper.views.get_mut("fx").unwrap();
                assert!(view.texture.finish(
                    ui.ctx(),
                    self.surface.as_mut(),
                    view.mode == Mode::Native
                ));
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

    fn tab(&mut self, index: usize) {
        let p = self.tabs[index];
        assert_ne!(p, Pos2::ZERO);
        self.frame(vec![Event::PointerMoved(p), button(p, true)], true);
        self.frame(vec![button(p, false)], true);
    }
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

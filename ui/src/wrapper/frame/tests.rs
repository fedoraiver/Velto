use super::*;
use egui::{
    Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Shape, ViewportId, pos2,
};
use velto_protocol::editor_surface::ScaleStatus;

mod fold;
#[cfg(all(windows, target_arch = "x86_64"))]
mod zoom;

struct Rig {
    ctx: Context,
    frames: Frames,
    layout: Layout,
    work: Rect,
    remaining: Rect,
    seen: BTreeMap<String, (Id, f32)>,
    closed: Vec<String>,
    dialog: bool,
    zh: bool,
    metrics: Option<EditorMetrics>,
    #[cfg(all(windows, target_arch = "x86_64"))]
    waiting_for_native: bool,
    time: Option<f64>,
    pixels: f32,
    registered: Vec<String>,
    surfaces: std::collections::HashMap<String, velto_protocol::editor_surface::EditorSurface>,
}

impl Rig {
    fn new() -> Self {
        Self {
            ctx: Context::default(),
            frames: Frames::default(),
            layout: Layout::default(),
            work: Rect::from_min_size(pos2(0., 40.), vec2(1200., 720.)),
            remaining: Rect::NOTHING,
            seen: BTreeMap::new(),
            closed: Vec::new(),
            dialog: false,
            zh: false,
            metrics: None,
            #[cfg(all(windows, target_arch = "x86_64"))]
            waiting_for_native: false,
            time: None,
            pixels: 1.,
            registered: Vec::new(),
            surfaces: Default::default(),
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
            focused: true,
            events,
            time: self.time,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(self.pixels);
        let mut output = self.ctx.run_ui(input, |ui| {
            self.seen.clear();
            self.registered.clear();
            let mut geometry = crate::wrapper::geometry::Geometry::default();
            let mut work = ui.new_child(UiBuilder::new().max_rect(self.work));
            #[cfg(all(windows, target_arch = "x86_64"))]
            self.frames.refresh_zoom(&self.layout, |_, scale| {
                if self.metrics.is_none() && !self.waiting_for_native {
                    return true; // Parameter view.
                }
                let presented = self
                    .metrics
                    .filter(|_| !self.waiting_for_native)
                    .map(|m| [m.width, m.height]);
                crate::wrapper::native::can_zoom(
                    self.metrics,
                    scale,
                    (96. * self.pixels).round() as u32,
                    presented,
                )
            });
            self.closed.extend(self.frames.show(
                &mut work,
                &mut self.layout,
                self.zh,
                |ui, id, zoom| {
                    assert_eq!(ui.ctx().viewport_id(), ViewportId::ROOT);
                    assert!(self.seen.insert(id.to_owned(), (ui.id(), zoom)).is_none());
                    let metrics = self.metrics?;
                    ui.horizontal_wrapped(|ui| {
                        for _ in 0..5 {
                            ui.allocate_space(vec2(118., 22.));
                        }
                    });
                    let fit = NativeFit::measure(ui, metrics, zoom);
                    if ui.is_enabled() && ui.is_visible() {
                        crate::wrapper::native::show(
                            ui,
                            &mut geometry,
                            id,
                            zoom,
                            fit,
                            |_, _, _| {},
                        );
                    }
                    Some(fit)
                },
            ));
            self.surfaces = geometry.finish(ui.ctx());
            for (id, surface) in &self.surfaces {
                if surface.visible {
                    self.registered.push(id.clone());
                }
            }
            self.remaining = work.available_rect_before_wrap();
            if self.dialog {
                egui::Window::new("Dialog")
                    .fixed_pos(pos2(180., 180.))
                    .show(ui.ctx(), |ui| {
                        ui.set_min_size(vec2(320., 260.));
                    });
            }
            crate::cursor::finish(ui.ctx(), &crate::cursor::Settings::default());
        });
        output.textures_delta.clear();
        assert_eq!(output.viewport_output.len(), 1);
        output
    }

    fn settle(&mut self) -> FullOutput {
        self.frame(vec![]);
        self.frame(vec![]);
        self.frame(vec![])
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn drag(&mut self, pos: Pos2, delta: Vec2) {
        self.button(pos, true);
        self.frame(vec![Event::PointerMoved(pos + delta)]);
        self.frame(vec![]);
        self.button(pos + delta, false);
        self.settle();
    }

    fn click_label(&mut self, label: &str) {
        let output = self.settle();
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing label {label}"));
        self.button(pos, true);
        self.button(pos, false);
        self.settle();
    }
}

#[test]
fn same_title_windows_focus_by_instance_and_pins_stay_below_dialogs() {
    let mut r = Rig::new();
    r.frames.open("a", "Effect");
    r.frames.open("b", "Effect");
    r.settle();
    assert_ne!(r.seen["a"].0, r.seen["b"].0);
    let overlap = pos2(300., 300.);
    let a = r.frames.opened[0].layer();
    let b = r.frames.opened[1].layer();
    assert_eq!(r.ctx.layer_id_at(overlap), Some(b));
    r.frames.open("a", "Renamed");
    r.settle();
    assert_eq!(r.frames.opened.len(), 2);
    assert_eq!(r.frames.opened[0].title, "Renamed");
    assert_eq!(r.ctx.layer_id_at(overlap), Some(a));
    r.layout.windows.get_mut("b").unwrap().pinned = true;
    r.frames.open("a", "Renamed");
    r.settle();
    assert_eq!(r.ctx.layer_id_at(overlap), Some(b));
    r.dialog = true;
    r.settle();
    assert_eq!(r.ctx.layer_id_at(overlap).unwrap().order, Order::Middle);
}

#[test]
fn wrapper_move_corners_and_docks_use_themed_cursors() {
    use egui::CursorIcon;
    let mut r = Rig::new();
    r.frames.open("a", "Effect");
    r.settle();
    let rect = r.layout.windows["a"].rect;
    let mut hover = |at, icon| {
        let out = r.frame(vec![Event::PointerMoved(at)]).platform_output;
        assert_eq!(out.cursor_icon, icon);
        out.cursor_image.unwrap()
    };
    let diagonal = hover(
        rect.right_bottom() - Vec2::splat(2.),
        CursorIcon::ResizeNwSe,
    );
    let opposite = hover(rect.right_top() + vec2(-2., 2.), CursorIcon::ResizeNeSw);
    assert_ne!(diagonal, opposite);
    let title = rect.center_top() + vec2(0., 18.);
    r.button(title, true);
    let moving = r
        .frame(vec![Event::PointerMoved(title + vec2(48., 32.))])
        .platform_output;
    assert_eq!(moving.cursor_icon, CursorIcon::Grabbing);
    let image = moving.cursor_image.unwrap();
    assert_ne!(image, diagonal);
    assert_ne!(image, opposite);
    r.button(title + vec2(48., 32.), false);
    for edge in [Dock::Left, Dock::Right, Dock::Bottom] {
        r.layout.windows.get_mut("a").unwrap().dock = Some(edge);
        r.settle();
        let (at, icon) = match edge {
            Dock::Left => (
                r.remaining.left_center() - vec2(1., 0.),
                CursorIcon::ResizeHorizontal,
            ),
            Dock::Right => (
                r.remaining.right_center() + vec2(1., 0.),
                CursorIcon::ResizeHorizontal,
            ),
            Dock::Bottom => (
                r.remaining.center_bottom() + vec2(0., 1.),
                CursorIcon::ResizeVertical,
            ),
        };
        let out = r.frame(vec![Event::PointerMoved(at)]).platform_output;
        assert_eq!(out.cursor_icon, icon);
        assert!(out.cursor_image.is_some());
    }
}

#[test]
fn title_drag_corner_resize_and_live_layout_restore_preserve_the_body_id() {
    let mut r = Rig::new();
    r.frames.open("a", "Effect");
    r.settle();
    let original = r.layout.clone();
    let body = r.seen["a"];
    let before = original.windows["a"].rect;
    r.drag(before.center(), vec2(50., 40.));
    assert_eq!(r.layout, original);
    r.drag(before.center_top() + vec2(0., 18.), vec2(72., 51.));
    let moved = r.layout.windows["a"].rect;
    assert!(moved.left() > before.left() && moved.top() > before.top());
    assert_eq!(moved.size(), before.size());
    r.drag(moved.right_bottom() - Vec2::splat(2.), vec2(70., 54.));
    let resized = r.layout.windows["a"].rect;
    assert!(resized.width() > moved.width() && resized.height() > moved.height());
    r.layout = original;
    r.settle();
    let layer = r.frames.opened[0].layer();
    assert_eq!(r.ctx.memory(|m| m.area_rect(layer.id)), Some(before));
    assert_eq!(r.seen["a"], body);
}

#[test]
fn menus_dock_zoom_and_refloat_once_with_the_original_geometry() {
    let mut r = Rig::new();
    r.frames.open("a", "Effect");
    r.settle();
    let id = r.seen["a"].0;
    let rect = r.layout.windows["a"].rect;
    r.click_label("100%");
    r.click_label("150%");
    r.click_label("Layout");
    r.click_label("Dock to window bottom");
    assert!(r.remaining.bottom() < r.work.bottom());
    assert_eq!(r.seen["a"], (id, 1.5));
    r.click_label("Layout");
    r.click_label("Float in workspace");
    assert_eq!(r.remaining, r.work);
    assert_eq!(r.seen["a"], (id, 1.5));
    assert_eq!(r.layout.windows["a"].rect, rect);
}

#[test]
fn docked_tabs_focus_resize_and_release_space_on_close() {
    let mut r = Rig::new();
    for key in ["a", "b", "c"] {
        r.frames.open(key, key);
        r.layout.windows.insert(
            key.into(),
            Placement {
                dock: Some(if key == "c" { Dock::Right } else { Dock::Left }),
                ..Default::default()
            },
        );
    }
    r.frames.open("b", "Second");
    r.settle();
    assert!(r.remaining.left() > r.work.left() && r.remaining.right() < r.work.right());
    assert!(r.seen.contains_key("b") && r.seen.contains_key("c") && !r.seen.contains_key("a"));
    r.frames.open("a", "First");
    r.settle();
    assert!(r.seen.contains_key("a") && !r.seen.contains_key("b"));
    let left = r.remaining.left();
    r.drag(pos2(left - 1., 300.), vec2(48., 0.));
    assert!(r.remaining.left() > left);
    r.frames.close("a");
    r.settle();
    assert!(r.seen.contains_key("b"));
    r.frames.close("b");
    r.frames.close("c");
    r.settle();
    assert_eq!(r.remaining, r.work);
    assert!(r.closed.is_empty());
}

#[test]
fn user_close_reports_only_the_target_once_and_keeps_preferences() {
    let mut r = Rig::new();
    r.frames.open("a", "Effect");
    r.frames.open("b", "Effect");
    r.settle();
    let layout = r.layout.clone();
    let close = layout.windows["b"].rect.right_top() + vec2(-18., 19.);
    r.button(close, true);
    r.button(close, false);
    r.settle();
    assert_eq!(r.closed, ["b"]);
    assert!(r.seen.contains_key("a") && !r.seen.contains_key("b"));
    assert_eq!(r.layout, layout);
}

#[test]
fn restored_preferences_never_open_instances_or_lose_geometry_on_small_screens() {
    let mut r = Rig::new();
    r.frames.open("a", "Transient title");
    r.settle();
    let p = r.layout.windows.get_mut("a").unwrap();
    p.zoom = 125;
    p.pinned = true;
    let saved = serde_json::to_string(&r.layout).unwrap();
    assert!(!saved.contains("Transient title"));
    r.frames = Frames::default();
    r.layout = serde_json::from_str(&saved).unwrap();
    r.settle();
    assert!(r.seen.is_empty() && r.frames.opened.is_empty());
    let full = r.work;
    r.work = Rect::from_min_size(full.min, vec2(320., 220.));
    r.frames.open("a", "New title");
    r.settle();
    let layer = r.frames.opened[0].layer();
    assert!(
        r.work
            .contains_rect(r.ctx.memory(|m| m.area_rect(layer.id)).unwrap())
    );
    assert!(r.layout.windows["a"].pinned);
    assert_eq!(r.seen["a"].1, 1.25);
    r.work = full;
    r.settle();
    assert_eq!(
        r.ctx.memory(|m| m.area_rect(layer.id)),
        Some(Placement::default().rect)
    );
}

#[test]
fn floating_native_frame_has_room_for_the_entire_client_after_toolbar_reflow() {
    use velto_protocol::editor_surface::{EditorMetrics, ScaleStatus};
    let mut r = Rig::new();
    r.frames.open("fx", "Editor");
    let mut actual = Vec2::ZERO;
    for _ in 0..6 {
        let mut input = RawInput {
            screen_rect: Some(r.work),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(1.5);
        r.ctx
            .run_ui(input, |ui| {
                r.frames.show(ui, &mut r.layout, false, |ui, _, zoom| {
                    ui.horizontal_wrapped(|ui| {
                        for _ in 0..5 {
                            ui.allocate_space(vec2(140., 22.));
                        }
                    });
                    let m = EditorMetrics {
                        width: 1252,
                        height: 730,
                        dpi: 144,
                        scale: 1.,
                        scale_status: ScaleStatus::Applied,
                    };
                    actual = ui.available_size() * ui.ctx().pixels_per_point();
                    Some(NativeFit::measure(ui, m, zoom))
                });
            })
            .drop_without_applying_deltas();
    }
    let spare = actual - vec2(1252., 730.);
    assert!(
        spare.min_elem() >= 0. && spare.max_elem() < 6.,
        "{actual:?}"
    );
}

#[test]
fn native_fit_uses_client_pixels_and_measured_controls_on_each_open() {
    use velto_protocol::editor_surface::{EditorMetrics, ScaleStatus};
    let ctx = Context::default();
    let mut layout = Layout::default();
    layout.windows.insert("a".into(), Placement::default());
    for (pixels, width, height) in [(1., 780, 450), (1.5, 1252, 730), (2., 1560, 900)] {
        let mut input = RawInput::default();
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(pixels);
        ctx.run_ui(input, |ui| {
            let m = EditorMetrics {
                width,
                height,
                dpi: (96. * pixels) as u32,
                scale: 1.25,
                scale_status: ScaleStatus::Applied,
            };
            let top = ui.available_rect_before_wrap().top();
            ui.allocate_space(vec2(300., 42.));
            let toolbar = ui.available_rect_before_wrap().top() - top;
            let fit = NativeFit::measure(ui, m, 1.25);
            let inner = fit.size()
                - window_frame(ui.ctx()).total_margin().sum()
                - vec2(0., toolbar + chrome::header_height(ui) + chrome::BODY_GAP);
            let expected = vec2(width as f32, height as f32);
            let spare = inner * pixels - expected;
            assert!(spare.min_elem() >= 1. && spare.max_elem() < 4.);
            let mut sizing = Sizing::default();
            let p = layout.windows.get_mut("a").unwrap();
            p.zoom = 125;
            sizing.update(&ctx, p, None, Some(fit), true);
            assert_eq!(layout.windows["a"].rect.size(), fit.size());
            let small = Rect::from_min_size(pos2(100., 20.), vec2(360., 240.));
            assert_eq!(layout.windows["a"].fit(small), small);
            let manual = Rect::from_min_size(pos2(80., 60.), vec2(500., 300.));
            let p = layout.windows.get_mut("a").unwrap();
            let previous = p.rect;
            p.rect = manual;
            sizing.update(&ctx, p, Some(previous), Some(fit), true);
            assert_eq!(layout.windows["a"].rect, manual);
            // Closing drops the measurement, while the placement survives.
            let mut sizing = Sizing::default();
            sizing.update(
                &ctx,
                layout.windows.get_mut("a").unwrap(),
                None,
                Some(fit),
                true,
            );
            assert_eq!(layout.windows["a"].rect.min, manual.min);
            assert_eq!(layout.windows["a"].rect.size(), fit.size());
        })
        .drop_without_applying_deltas();
    }
}

#[test]
fn bounded_layout_discards_invalid_keys_and_keeps_live_windows() {
    let mut windows = BTreeMap::new();
    for i in 0..MAX_WINDOWS + 8 {
        windows.insert(
            format!("old-{i:03}"),
            Placement {
                zoom: 999,
                ..Default::default()
            },
        );
    }
    windows.insert(" ".into(), Placement::default());
    let mut r = Rig::new();
    r.layout = serde_json::from_value(serde_json::json!({"windows": windows})).unwrap();
    assert_eq!(r.layout.windows.len(), MAX_WINDOWS);
    assert!(!r.layout.windows.contains_key(" "));
    assert!(r.layout.windows.values().all(|p| p.zoom == 100));
    r.frames.open("old-000", "First");
    r.frames.open("new", "Second");
    r.settle();
    assert!(r.layout.windows.contains_key("old-000") && r.layout.windows.contains_key("new"));
    assert_eq!(r.layout.windows.len(), MAX_WINDOWS);
}

fn client() -> EditorMetrics {
    EditorMetrics {
        width: 720,
        height: 432,
        dpi: 144,
        scale: 1.,
        scale_status: ScaleStatus::Applied,
    }
}

#[test]
fn wrapper_sizing_invalid_or_cancelled_handoff_cannot_resume_on_reopen() {
    let mut r = Rig::new();
    let origin = Rect::from_center_size(r.work.center(), vec2(300., 118.));
    r.frames.open_from(
        "fx",
        "Editor",
        origin,
        EditorMetrics {
            width: 0,
            ..client()
        },
    );
    r.frames.open_from("fx", "Editor", Rect::NOTHING, client());
    assert!(r.frames.opened.is_empty() && r.frames.sizing.is_empty());
    r.time = Some(2.);
    r.metrics = Some(client());
    r.frames.open_from("fx", "Editor", origin, client());
    r.settle();
    assert!(r.registered.is_empty());
    r.frames.close("fx");
    assert!(!r.frames.sizing.contains_key("fx"));
    r.layout.windows.get_mut("fx").unwrap().rect = Placement::default().rect;
    r.frames.open("fx", "Another editor");
    r.settle();
    assert_eq!(r.registered, ["fx"]);
    assert_eq!(
        r.layout.windows["fx"].rect.min,
        Placement::default().rect.min
    );
}

#[test]
fn wrapper_sizing_expands_from_the_moved_placeholder_without_intermediate_slots() {
    let mut r = Rig::new();
    r.pixels = 1.5;
    r.time = Some(2.);
    let from = Rect::from_center_size(pos2(525., 366.), vec2(300., 116.));
    r.frames.open("fx", "Pending");
    r.frames.open_from("fx", "Effect", from, client());
    r.frames.open("fx", "Effect on Keys");
    let layer = r.frames.opened[0].layer();
    let actual = |r: &Rig| r.ctx.memory(|m| m.area_rect(layer.id)).unwrap();
    r.settle();
    assert!(r.registered.is_empty());
    assert!(actual(&r).center().distance(from.center()) < 2.);
    assert_eq!(r.layout.windows["fx"].rect, Placement::default().rect);
    r.time = Some(4.);
    r.metrics = Some(client());
    r.frame(vec![]);
    let target = r.layout.windows["fx"].rect;
    assert_eq!(target.center(), from.center());
    assert!((490. ..=496.).contains(&target.width()), "{target:?}");
    assert!(actual(&r).max.distance(from.max) < 2.);
    assert!(r.registered.is_empty());
    r.time = Some(4.1);
    let opening = r.frame(vec![]);
    let middle = actual(&r);
    let fill = r.ctx.global_style().visuals.widgets.open.weak_bg_fill;
    assert!(
        opening
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Rect(bg)
                if bg.fill == fill && bg.rect.contains(middle.center_top() + vec2(0., 12.))
            ))
    );
    assert!(middle.center().distance(from.center()) < 2.);
    assert!(middle.width() > from.width() && middle.width() < target.width());
    assert_eq!(r.layout.windows["fx"].rect, target);
    assert!(r.registered.is_empty());
    assert!(r.seen.is_empty());
    r.time = Some(4.21);
    r.settle();
    assert_eq!(r.registered, ["fx"]);
    assert_eq!(r.layout.windows["fx"].rect, target);
    assert!(actual(&r).max.distance(target.max) < 2.);
    assert_eq!(r.frames.opened.len(), 1);
}

#[test]
fn wrapper_sizing_skips_disabled_animation_and_clamps_without_losing_saved_zoom() {
    for start_animated in [false, true] {
        let mut r = Rig::new();
        r.time = Some(7.);
        r.pixels = 1.5;
        r.metrics = Some(EditorMetrics {
            width: 480,
            height: 288,
            dpi: 96,
            scale_status: ScaleStatus::Unrequested,
            ..client()
        });
        r.layout.windows.insert(
            "fx".into(),
            Placement {
                zoom: 137,
                ..Default::default()
            },
        );
        let from = Rect::from_min_size(pos2(880., 610.), vec2(300., 112.));
        r.frames.open_from("fx", "Effect", from, r.metrics.unwrap());
        if start_animated {
            r.settle();
            assert!(r.registered.is_empty());
        }
        r.ctx.global_style_mut(|s| s.animation_time = 0.);
        r.frame(vec![]);
        let p = &r.layout.windows["fx"];
        assert!((666. ..=672.).contains(&p.rect.width()), "{p:?}");
        let layer = r.frames.opened[0].layer();
        let shown = r.ctx.memory(|m| m.area_rect(layer.id)).unwrap();
        assert!(shown.max.distance(r.work.max) < 2.);
        assert!(shown.min.distance(p.fit(r.work).min) < 2.);
        r.settle();
        assert_eq!(r.seen["fx"].1, 1.37);
        assert_eq!(r.registered, ["fx"]);
        r.ctx.global_style_mut(|s| s.animation_time = 0.12);
        r.frame(vec![]);
        assert_eq!(r.registered, ["fx"]);
    }
}

#[test]
fn wrapper_sizing_docked_handoff_keeps_the_shared_extent_and_floating_placement() {
    for edge in [Dock::Left, Dock::Right, Dock::Bottom] {
        let mut r = Rig::new();
        r.metrics = Some(client());
        r.layout.windows.insert(
            "fx".into(),
            Placement {
                dock: Some(edge),
                zoom: 129,
                ..Default::default()
            },
        );
        r.layout.docks.insert(edge, 253);
        let saved = r.layout.clone();
        let dock = r.layout.loading_dock("fx", r.work).unwrap();
        assert!(r.work.contains_rect(dock));
        assert_eq!(dock.size().min_elem(), 253.);
        assert!(r.layout.loading_dock("missing", r.work).is_none());
        r.frames.open_from("fx", "Effect", dock, client());
        r.settle();
        assert_eq!(r.layout, saved);
        assert_eq!(r.seen["fx"].1, 1.29);
        assert!(!r.frames.sizing.contains_key("fx"));
        assert!(
            r.ctx
                .memory(|m| m.area_rect(r.frames.opened[0].layer().id))
                .is_none()
        );
    }
}

#[test]
fn wrapper_sizing_corner_previews_continuously_and_commits_only_on_release() {
    let mut r = Rig::new();
    r.pixels = 1.5;
    r.metrics = Some(client());
    r.frames.open("fx", "Editor");
    r.settle();
    r.settle();
    let body = r.seen["fx"].0;
    let start = r.layout.windows["fx"].rect.right_bottom() - Vec2::splat(2.);
    r.button(start, true);
    let mut previews = Vec::new();
    for delta in [vec2(42., 38.), vec2(82., 74.)] {
        r.frame(vec![Event::PointerMoved(start + delta)]);
        let output = r.frame(vec![]);
        assert_eq!(r.layout.windows["fx"].zoom, 100);
        assert_eq!(r.seen["fx"], (body, 1.));
        let preview = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(t) => t.galley.text().strip_suffix('%')?.parse::<u16>().ok(),
                _ => None,
            })
            .unwrap();
        previews.push(preview);
    }
    assert!(
        previews[0] > 100 && previews[1] > previews[0],
        "{previews:?}"
    );
    assert!(!ZOOM.contains(&previews[1]));
    r.button(start + vec2(82., 74.), false);
    r.settle();
    let chosen = r.layout.windows["fx"].clone();
    assert_eq!(chosen.zoom, previews[1]);
    let scale = f32::from(chosen.zoom) / 100.;
    assert_eq!(r.seen["fx"], (body, scale));
    let saved: Layout = serde_json::from_value(serde_json::to_value(&r.layout).unwrap()).unwrap();
    assert_eq!(saved.windows["fx"], chosen);
    for metrics in [
        None,
        Some(EditorMetrics {
            width: 999,
            scale: 1.25,
            ..client()
        }),
        Some(EditorMetrics {
            scale,
            scale_status: ScaleStatus::Unsupported,
            ..client()
        }),
        Some(EditorMetrics {
            scale,
            scale_status: ScaleStatus::Error,
            ..client()
        }),
        Some(EditorMetrics {
            width: 831,
            height: 489,
            scale,
            ..client()
        }),
    ] {
        r.metrics = metrics;
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            r.waiting_for_native = metrics.is_none();
        }
        r.settle();
        assert_eq!(r.layout.windows["fx"], chosen);
        assert_eq!(r.seen["fx"], (body, scale));
        assert_eq!(r.registered.is_empty(), metrics.is_none());
    }
    r.click_label(&format!("{}%", chosen.zoom));
    r.click_label("150%");
    assert_eq!(r.seen["fx"], (body, 1.5));
}

use super::*;
use egui::{
    Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Shape, ViewportId, pos2,
};

struct Rig {
    ctx: Context,
    frames: Frames,
    layout: Layout,
    work: Rect,
    remaining: Rect,
    seen: BTreeMap<String, (Id, f32)>,
    closed: Vec<String>,
    dialog: bool,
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
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.))),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                self.seen.clear();
                let mut work = ui.new_child(UiBuilder::new().max_rect(self.work));
                self.closed.extend(self.frames.show(
                    &mut work,
                    &mut self.layout,
                    false,
                    |ui, id, zoom| {
                        assert_eq!(ui.ctx().viewport_id(), ViewportId::ROOT);
                        assert!(self.seen.insert(id.to_owned(), (ui.id(), zoom)).is_none());
                    },
                ));
                self.remaining = work.available_rect_before_wrap();
                if self.dialog {
                    egui::Window::new("Dialog")
                        .fixed_pos(pos2(180., 180.))
                        .show(ui.ctx(), |ui| {
                            ui.set_min_size(vec2(320., 260.));
                        });
                }
                crate::cursor::finish(ui.ctx(), &crate::cursor::Settings::default());
            },
        );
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
    let mut last = None;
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
                let mut next = None;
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
                    next = Some(NativeFit::measure(ui, m, zoom));
                });
                if let Some(next) = next {
                    r.layout.fit_native("fx", &mut last, next);
                }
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
    let mut last = None;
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
            assert!(layout.fit_native("a", &mut last, fit));
            assert_eq!(layout.windows["a"].rect.size(), fit.size());
            let small = Rect::from_min_size(pos2(100., 20.), vec2(360., 240.));
            assert_eq!(layout.windows["a"].fit(small), small);
            let manual = Rect::from_min_size(pos2(80., 60.), vec2(500., 300.));
            layout.windows.get_mut("a").unwrap().rect = manual;
            assert!(!layout.fit_native("a", &mut last, fit));
            assert_eq!(layout.windows["a"].rect, manual);
            // Closing drops the measurement, while the placement survives.
            last = None;
            assert!(layout.fit_native("a", &mut last, fit));
            assert_eq!(layout.windows["a"].rect.min, manual.min);
            assert_eq!(layout.windows["a"].rect.size(), fit.size());
            let p = layout.windows.get_mut("a").unwrap();
            p.dock = Some(Dock::Left);
            p.rect = manual;
            assert!(!layout.fit_native("a", &mut last, fit));
            assert_eq!(layout.windows["a"].rect, manual);
            assert!(last.is_none());
            layout.windows.get_mut("a").unwrap().dock = None;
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

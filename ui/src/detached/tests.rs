use super::*;

struct Rig {
    ctx: Context,
    studio: Studio,
    size: Vec2,
}

impl Rig {
    fn new() -> Self {
        let ctx = Context::default();
        ctx.set_embed_viewports(false);
        let mut studio = Studio {
            doc: Some(Box::new(Document {
                file: "in-memory.velto".into(),
                revision: 1,
                project: None,
                source: String::new(),
                error: None,
            })),
            ..Default::default()
        };
        studio.desktop.theme.base.interface_animations = false;
        studio.desktop.workspace.apply(Op::Detach(Panel::Source));
        let window = &mut studio.desktop.workspace.windows[0];
        window.pos = Some(pos2(160., 140.));
        window.size = vec2(460., 280.);
        let mut rig = Self {
            ctx,
            studio,
            size: vec2(1100., 780.),
        };
        rig.settle();
        rig
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let mut out = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                focused: true,
                events,
                ..Default::default()
            },
            |ui| assert!(self.studio.draw(ui, 0).is_none()),
        );
        out.textures_delta.clear();
        assert_eq!(out.viewport_output.len(), 1);
        assert!(
            out.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .all(|cmd| !matches!(
                    cmd,
                    ViewportCommand::OuterPosition(_)
                        | ViewportCommand::InnerSize(_)
                        | ViewportCommand::WindowLevel(_)
                        | ViewportCommand::Focus
                ))
        );
        assert!(
            self.studio
                .desktop
                .workspace
                .valid(&self.studio.desktop.panels)
        );
        out
    }

    fn settle(&mut self) -> FullOutput {
        self.frame(vec![]);
        self.frame(vec![]);
        self.frame(vec![])
    }

    fn rect(&self) -> Rect {
        let w = &self.studio.desktop.workspace.windows[0];
        Rect::from_min_size(w.pos.unwrap(), w.size)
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

    fn drag(&mut self, start: Pos2, delta: Vec2) {
        self.button(start, true);
        self.frame(vec![Event::PointerMoved(start + delta)]);
        self.frame(vec![]);
        self.button(start + delta, false);
        self.settle();
    }
}

fn label(out: &FullOutput, text: &str) -> Pos2 {
    out.shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == text => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("Missing label {text}"))
}

fn close_highlight(out: &FullOutput, pos: Pos2) -> Option<&epaint::RectShape> {
    out.shapes.iter().find_map(|s| match &s.shape {
        Shape::Rect(r)
            if s.clip_rect.contains(pos)
                && r.rect.contains(pos)
                && r.fill.r() > r.fill.g().saturating_mul(2)
                && r.fill.r() > r.fill.b().saturating_mul(2) =>
        {
            Some(r)
        }
        _ => None,
    })
}

#[test]
fn settings_cover_the_pinned_close_button_and_close_independently() {
    let mut r = Rig::new();
    r.ctx.global_style_mut(|style| style.animation_time = 0.);
    r.studio.desktop.workspace.windows[0].pinned = true;
    r.settle();
    let panel = r.rect().right_top() + vec2(-22., 15.);
    let hover = r.frame(vec![Event::PointerMoved(panel)]);
    let red = close_highlight(&hover, panel).unwrap().fill;

    r.studio.settings.open = true;
    let covered = r.settle();
    let settings = r
        .ctx
        .memory(|m| m.area_rect(Id::new("preferences")))
        .unwrap();
    assert!(settings.contains(panel));
    assert!(close_highlight(&covered, panel).is_none());
    let close = settings.right_top() + vec2(-22., 16.);
    let hover = r.frame(vec![Event::PointerMoved(close)]);
    assert_eq!(close_highlight(&hover, close).unwrap().fill, red);
    r.button(close, true);
    assert!(r.studio.settings.open);
    r.button(close, false);
    r.settle();
    assert!(!r.studio.settings.open);
    assert_eq!(r.studio.desktop.workspace.windows.len(), 1);
    assert!(r.studio.desktop.workspace.windows[0].pinned);
}

#[test]
fn releasing_just_outside_the_close_button_keeps_the_panel_open() {
    let mut r = Rig::new();
    let before = r.rect();
    let close = before.right_top() + vec2(-22., 15.);
    let hover = r.frame(vec![Event::PointerMoved(close)]);
    let edge = close_highlight(&hover, close).unwrap().rect.left_center();
    // Stay within egui's click tolerance so only the shared release guard cancels it.
    r.button(edge + Vec2::X, true);
    r.button(edge - Vec2::X, false);
    r.settle();
    assert_eq!(r.studio.desktop.workspace.windows.len(), 1);
    assert_eq!(r.rect(), before);
}

#[test]
fn dragging_off_close_keeps_a_narrow_panel_in_place_and_its_corner_resizable() {
    let mut r = Rig::new();
    r.studio.desktop.workspace.windows[0].size = minimum(Panel::Source);
    r.settle();
    let before = r.rect();
    let close = before.right_top() + vec2(-22., 15.);
    let hover = r.frame(vec![Event::PointerMoved(close)]);
    let red = close_highlight(&hover, close).unwrap().fill;
    r.button(close, true);
    let pressed = r.frame(vec![]);
    assert!(close_highlight(&pressed, close).unwrap().fill.r() < red.r());
    let away = before.center();
    let moved = r.frame(vec![Event::PointerMoved(away)]);
    assert!(close_highlight(&moved, close).is_none());
    r.button(away, false);
    r.settle();
    assert_eq!(r.rect(), before);

    r.drag(before.right_top() + vec2(-2., 2.), vec2(48., -20.));
    assert!(r.rect().width() > before.width() && r.rect().height() > before.height());
}

#[test]
fn native_title_double_click_and_popup_hit_testing_survive_the_close_control() {
    let ctx = Context::default();
    ctx.global_style_mut(|style| style.animation_time = 0.);
    let mut open = true;
    let mut frame = |events, popup: Option<Pos2>| {
        let mut rect = Rect::NOTHING;
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 480.))),
                events,
                ..Default::default()
            },
            |ui| {
                let window = Window::new("A long dialog title ".repeat(6))
                    .id(Id::new("dialog"))
                    .default_rect(Rect::from_min_size(pos2(60., 70.), vec2(240., 180.)))
                    .vscroll(true);
                if let Some(shown) = show_window(
                    ui.ctx(),
                    window,
                    Frame::window(ui.style()),
                    &mut open,
                    |ui| {
                        if let Some(pos) = popup {
                            Popup::new(Id::new("choices"), ctx.clone(), pos, ui.layer_id())
                                .show(|ui| ui.set_min_size(vec2(64., 40.)));
                        }
                        ui.set_min_height(300.);
                    },
                ) {
                    rect = shown.response.rect;
                }
            },
        );
        out.textures_delta.clear();
        (rect, out)
    };
    let button = |pos, pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    frame(vec![], None);
    let (expanded, _) = frame(vec![], None);
    let close = expanded.right_top() + vec2(-22., 16.);
    let popup = Some(close - vec2(20., 18.));
    frame(vec![], popup);
    frame(vec![], popup);
    let (_, covered) = frame(vec![Event::PointerMoved(close)], popup);
    assert_eq!(ctx.layer_id_at(close).unwrap().order, Order::Foreground);
    assert!(close_highlight(&covered, close).is_none());

    let title = expanded.center_top() + vec2(0., 16.);
    for _ in 0..2 {
        frame(button(title, true), None);
        frame(button(title, false), None);
    }
    let (collapsed, _) = frame(vec![], None);
    assert!(collapsed.height() < expanded.height());
    let close = collapsed.right_top() + vec2(-22., 16.);
    frame(button(close, true), None);
    frame(button(close, false), None);
    assert!(!open);
}

#[test]
fn window_title_buttons_keep_expanded_layout_during_collapsed_panel_drags() {
    let id = layer(Panel::Source).id;
    for animate in [false, true] {
        let mut r = Rig::new();
        r.studio.desktop.theme.base.interface_animations = animate;
        r.studio.desktop.theme.base.apply(&r.ctx);
        r.settle();
        let actual = |r: &Rig| r.ctx.memory(|m| m.area_rect(id)).unwrap();
        let toggle = |r: &mut Rig| {
            let title = r.ctx.read_response(id.with("__title_click")).unwrap().rect;
            let pos =
                title.left_center() - Vec2::X * (r.ctx.global_style().spacing.icon_width / 2.);
            r.button(pos, true);
            r.button(pos, false);
        };
        let before = r.rect();
        toggle(&mut r);
        let mut heights = Vec::new();
        for _ in 0..12 {
            r.frame(vec![]);
            heights.push(actual(&r).height());
            assert_eq!(r.rect(), before);
        }
        let folded = actual(&r);
        assert!(folded.height() < before.height() / 2.);
        assert_eq!(
            heights
                .iter()
                .any(|&h| h > folded.height() && h < before.height()),
            animate
        );
        let delta = vec2(63., 41.);
        r.drag(folded.center(), delta);
        assert_eq!(actual(&r), folded.translate(delta));
        assert_eq!(r.rect(), before.translate(delta));
        toggle(&mut r);
        for _ in 0..12 {
            r.frame(vec![]);
            assert_eq!(r.rect(), before.translate(delta));
        }
        assert_eq!(actual(&r), r.rect());
    }
}

#[test]
fn offscreen_panel_is_clamped_and_stays_inside_the_workspace() {
    let mut r = Rig::new();
    let window = &mut r.studio.desktop.workspace.windows[0];
    window.pos = Some(pos2(-2400., 1450.));
    window.pinned = true;
    r.settle();
    let frame = r.rect();
    assert!(Rect::from_min_size(Pos2::ZERO, r.size).contains_rect(frame));
    assert_eq!(frame.size(), vec2(460., 280.));
    let saved = r.studio.desktop.workspace.windows[0].clone();
    assert!(saved.pinned);
    let desktop = serde_json::to_value(&r.studio.desktop).unwrap();
    let mut r = Rig::new();
    r.studio.desktop = crate::Desktop::load(desktop).unwrap();
    r.studio.detached.restore_layout();
    r.settle();
    assert!(r.studio.desktop.workspace.windows[0] == saved);
    r.size = vec2(410., 300.);
    r.settle();
    assert!(Rect::from_min_size(Pos2::ZERO, r.size).contains_rect(r.rect()));
    assert!(r.rect().top() > 0. && r.rect().bottom() < r.size.y);
    assert!(r.studio.desktop.workspace.windows[0].pinned);
}

#[test]
fn title_drag_and_corner_resize_survive_hide_and_explicit_layout_restore() {
    let mut r = Rig::new();
    let original = r.studio.desktop.workspace.clone();
    let before = r.rect();
    r.drag(before.center_top() + vec2(0., 14.), vec2(83., 55.));
    let moved = r.rect();
    assert!(moved.left() > before.left() && moved.top() > before.top());
    assert_eq!(moved.size(), before.size());
    r.drag(moved.right_bottom() - Vec2::splat(2.), vec2(71., 43.));
    let resized = r.rect();
    assert!(resized.width() > moved.width() && resized.height() > moved.height());
    r.studio.dock.op = Some(Op::Hide(Panel::Source));
    r.settle();
    assert!(!r.studio.desktop.workspace.visible(Panel::Source));
    r.studio.desktop.workspace.apply(Op::Show(Panel::Source));
    r.settle();
    assert_eq!(r.rect(), resized);
    r.studio.desktop.workspace = original;
    r.studio.detached.restore_layout();
    r.settle();
    assert_eq!(r.rect(), before);
}

#[test]
fn pinned_panels_stay_above_active_peers_and_below_settings() {
    let mut r = Rig::new();
    r.studio.desktop.workspace.windows[0].pinned = true;
    r.studio.desktop.workspace.apply(Op::Detach(Panel::Browser));
    r.studio.desktop.workspace.windows[1].pos = Some(pos2(460., 140.));
    r.settle();
    let overlap = pos2(540., 300.);
    assert_eq!(r.ctx.layer_id_at(overlap), Some(layer(Panel::Source)));
    let exposed = pos2(710., 154.);
    r.button(exposed, true);
    r.button(exposed, false);
    r.settle();
    assert_eq!(r.studio.focus, Some(Panel::Browser));
    assert_eq!(r.ctx.layer_id_at(overlap), Some(layer(Panel::Source)));
    r.studio.settings.open = true;
    r.settle();
    assert!(
        r.ctx
            .layer_id_at(overlap)
            .is_some_and(|id| id.order > Order::Background)
    );
}

#[test]
fn dock_handle_previews_and_commits_in_root_coordinates_once() {
    let mut r = Rig::new();
    let dock = label(&r.settle(), "Dock");
    let target = pos2(800., r.size.y - 10.);
    r.button(dock, true);
    r.frame(vec![Event::PointerMoved(target)]);
    let preview = r.settle();
    assert_eq!(r.studio.desktop.workspace.windows.len(), 1);
    assert_eq!(r.studio.dock.preview_window(), Some(Panel::Source));
    assert_eq!(
        preview
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape,
        Shape::Text(t) if t.galley.text() == "Raw source"))
            .count(),
        1
    );
    r.button(target, false);
    r.settle();
    assert!(r.studio.desktop.workspace.windows.is_empty());
    assert!(r.studio.desktop.workspace.active(Panel::Source));
    assert_eq!(r.studio.views.len(), 1);
}

#[test]
fn closing_the_floating_window_returns_the_panel_to_its_tab_group() {
    let mut r = Rig::new();
    let mut expected = r.studio.desktop.workspace.clone();
    expected.apply(Op::Move(Panel::Source, Some(Panel::Steps), Side::Tab(3)));
    let close = r.rect().right_top() + vec2(-15., 15.);
    r.button(close, true);
    r.button(close, false);
    r.settle();
    assert!(r.studio.desktop.workspace.windows.is_empty());
    assert!(r.studio.desktop.workspace.active(Panel::Source));
    assert_eq!(r.studio.focus, Some(Panel::Source));
    assert!(r.studio.desktop.workspace == expected);
}

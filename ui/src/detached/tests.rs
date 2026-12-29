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
        studio.desktop.theme.base.reduced_motion = true;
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
    let close = r.rect().right_top() + vec2(-15., 15.);
    r.button(close, true);
    r.button(close, false);
    r.settle();
    assert!(r.studio.desktop.workspace.windows.is_empty());
    assert!(r.studio.desktop.workspace.active(Panel::Source));
    assert_eq!(r.studio.focus, Some(Panel::Source));
}

use super::*;

struct Dock {
    ctx: Context,
    workspace: Workspace,
    interaction: Interaction,
    theme: Appearance,
    library: Library,
    viewport: Rect,
    work: Rect,
    time: f64,
    focused: bool,
    detached_drag: Option<(Panel, Pos2, bool)>,
    jobs: Vec<(Panel, Rect)>,
    output: FullOutput,
    commits: usize,
}

impl Dock {
    fn new(size: Vec2) -> Self {
        let viewport = Rect::from_min_size(Pos2::ZERO, size);
        let work = Rect::from_min_max(viewport.min + vec2(0., 34.), viewport.max - vec2(0., 24.));
        let mut theme = Appearance::default();
        theme.base.interface_animations = false;
        let mut dock = Self {
            ctx: Context::default(),
            workspace: Workspace::default(),
            interaction: Interaction::default(),
            theme,
            library: Library::default(),
            viewport,
            work,
            time: 0.,
            focused: true,
            detached_drag: None,
            jobs: vec![],
            output: FullOutput::default(),
            commits: 0,
        };
        dock.settle();
        dock
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(self.viewport),
                time: Some(self.time),
                focused: self.focused,
                events,
                ..Default::default()
            },
            |ui| {
                self.jobs = self.workspace.draw(
                    ui,
                    self.work,
                    &self.theme,
                    false,
                    &self.library,
                    &mut self.interaction,
                );
                self.interaction.overlay(ui, &self.theme);
                if let Some((panel, pos, release)) = self.detached_drag {
                    self.interaction
                        .drop_at(ui, &self.theme, panel, Some(pos), release, false);
                }
                if let Some(op) = self.interaction.op.take() {
                    self.commits += 1;
                    self.workspace.apply(op);
                }
            },
        );
        output.textures_delta.clear();
        self.output = output;
        assert!(self.workspace.valid(&self.library), "invalid dock layout");
    }

    fn settle(&mut self) {
        for _ in 0..5 {
            self.frame(vec![]);
        }
    }

    fn group(&self, panel: Panel) -> &DropZone {
        self.interaction
            .zones
            .iter()
            .find(|group| group.tabs.iter().any(|&(p, _)| p == panel))
            .unwrap_or_else(|| panic!("missing displayed group for {panel:?}"))
    }

    fn order(&self, panel: Panel) -> Vec<Panel> {
        self.group(panel).tabs.iter().map(|&(p, _)| p).collect()
    }

    fn tab(&self, panel: Panel) -> Rect {
        self.group(panel)
            .tabs
            .iter()
            .find(|&&(p, _)| p == panel)
            .unwrap()
            .1
    }

    fn body(&self, panel: Panel) -> Rect {
        self.jobs
            .iter()
            .find(|&&(p, _)| p == panel)
            .unwrap_or_else(|| panic!("missing displayed panel body for {panel:?}"))
            .1
    }

    fn point_at(&mut self, pos: Pos2) {
        self.frame(vec![Event::PointerMoved(pos)]);
        self.settle();
    }

    fn button(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn start_drag(&mut self, panel: Panel, target: Pos2) {
        let tab = self.tab(panel).center();
        self.point_at(tab);
        self.button(tab, PointerButton::Primary, true);
        self.point_at(target);
    }

    fn release(&mut self, pos: Pos2) {
        self.button(pos, PointerButton::Primary, false);
        self.settle();
    }

    fn open_menu(&mut self, panel: Panel) {
        let tab = self.tab(panel).center();
        self.point_at(tab);
        self.button(tab, PointerButton::Secondary, true);
        self.button(tab, PointerButton::Secondary, false);
        self.settle();
    }

    fn menu_item(&self, label: &str) -> Pos2 {
        self.output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing dock menu item {label:?}"))
    }

    fn chrome_target(&self, side: Side) -> Pos2 {
        let x = self.work.left() + self.work.width() * 0.15;
        let y = match side {
            Side::Above => (self.viewport.top() + self.work.top()) / 2.,
            Side::Below => (self.viewport.bottom() + self.work.bottom()) / 2.,
            _ => panic!("expected a project bar or status bar target"),
        };
        pos2(x, y)
    }

    fn assert_preview(&self, original: &Workspace, commits: usize) {
        assert!(self.workspace == *original, "preview changed the workspace");
        assert_eq!(
            self.commits, commits,
            "preview emitted a workspace operation"
        );
    }

    fn assert_highlight(&self, panel: Option<Panel>) {
        let highlights: Vec<_> = self
            .output
            .shapes
            .iter()
            .filter_map(|shape| {
                let Shape::Rect(r) = &shape.shape else {
                    return None;
                };
                let blue = r.stroke.color;
                (blue.b() > blue.g()
                    && blue.g() > blue.r()
                    && r.stroke.width >= 2.
                    && r.stroke_kind == StrokeKind::Inside
                    && (1..255).contains(&r.fill.a())
                    && r.fill.b() > r.fill.g()
                    && r.fill.g() > r.fill.r())
                .then_some(r.rect)
            })
            .collect();
        let expected = panel.map(|p| self.group(p).header.union(self.body(p)));
        assert_eq!(highlights.as_slice(), expected.as_slice());
        if let Some(rect) = expected {
            assert_ne!(
                self.ctx.layer_id_at(rect.center()),
                Some(LayerId::new(Order::Tooltip, Id::new("dock"))),
                "the highlight must not capture input"
            );
        }
    }

    fn assert_window_dock(&self, panel: Panel, side: Side) {
        assert_eq!(self.order(panel), [panel]);
        let group = self.group(panel);
        let bounds = group.header.union(self.body(panel));
        match side {
            Side::Above | Side::Below => {
                assert_eq!(bounds.x_range(), self.work.x_range());
            }
            Side::Left | Side::Right => {
                assert_eq!(bounds.y_range(), self.work.y_range());
            }
            _ => panic!("expected a window edge, got {side:?}"),
        }
        for &(other, rect) in &self.jobs {
            if other == panel {
                continue;
            }
            let outside = match side {
                Side::Above => bounds.top() == self.work.top() && rect.top() >= bounds.bottom(),
                Side::Below => {
                    bounds.bottom() == self.work.bottom() && rect.bottom() <= bounds.top()
                }
                Side::Left => bounds.left() == self.work.left() && rect.left() >= bounds.right(),
                Side::Right => bounds.right() == self.work.right() && rect.right() <= bounds.left(),
                _ => unreachable!(),
            };
            assert!(
                outside,
                "{panel:?} at {side:?} overlaps or misses {other:?}"
            );
        }
    }
}

fn studio() -> Dock {
    Dock::new(vec2(1320., 840.))
}

#[test]
fn session_view_orientation_changes_on_release_and_survives_cancel() {
    use velto_protocol::session_view::Placement::{SideBySide, Stacked};

    let placement = |dock: &Dock| dock.interaction.session_placement(&dock.ctx, &dock.jobs);
    for animate in [true, false] {
        let mut dock = studio();
        dock.theme.base.interface_animations = animate;
        dock.workspace.disabled.retain(|&p| p != SessionView);
        dock.workspace
            .apply(Op::Move(SessionView, Some(Arrangement), Side::Right));
        dock.settle();
        assert_eq!(placement(&dock), Some(SideBySide));
        let original = dock.workspace.clone();
        let target = dock.body(Arrangement).center_bottom() - vec2(0., 8.);
        dock.start_drag(SessionView, target);
        dock.assert_preview(&original, 0);
        assert_eq!(placement(&dock), None);
        dock.button(target, PointerButton::Primary, false);
        assert_eq!(placement(&dock), Some(Stacked));
        dock.settle();
        let committed = dock.workspace.clone();
        let target = dock.body(Arrangement).left_center() + vec2(8., 0.);
        dock.start_drag(SessionView, target);
        assert_eq!(placement(&dock), None);
        dock.focused = false;
        dock.frame(vec![Event::WindowFocused(false)]);
        dock.focused = true;
        dock.release(target);
        dock.assert_preview(&committed, 1);
        assert_eq!(placement(&dock), Some(Stacked));
    }
}

#[test]
fn dock_reuses_tab_storage_but_refreshes_hit_rectangles() {
    let mut dock = studio();
    let storage = |dock: &Dock| {
        let state = &dock.interaction;
        (
            state.zones.as_ptr(),
            state.tab_items.as_ptr(),
            state
                .zones
                .iter()
                .map(|z| z.tabs.as_ptr())
                .collect::<Vec<_>>(),
        )
    };
    let initial = storage(&dock);
    let mut replacements = 0;
    let before = dock.tab(Piano);
    let right = dock.body(Piano).right();
    for _ in 0..8 {
        dock.frame(vec![]);
        replacements += usize::from(storage(&dock) != initial);
        assert!(dock.interaction.tab_items.is_empty());
        assert_eq!(dock.tab(Piano), before);
    }
    assert_eq!(replacements, 0);
    assert!(dock.interaction.tab_items.capacity() >= dock.order(Piano).len());

    dock.theme.base.padding += 3.;
    dock.work.max.x -= 80.;
    dock.frame(vec![]);
    assert_eq!(storage(&dock), initial);
    assert!(dock.tab(Piano).width() > before.width());
    assert_eq!(dock.body(Piano).right(), right - 80.);
    assert_eq!(dock.group(Piano).body, dock.body(Piano));

    dock.workspace.apply(Op::Maximize(Piano));
    dock.frame(vec![]);
    assert_eq!(dock.interaction.zones.len(), 1);
    assert_eq!(
        dock.order(Piano),
        [Piano, Mixer, Steps, Source, Api, Curves]
    );
    assert_eq!(dock.group(Piano).header.left(), dock.work.left());
    assert_eq!(dock.commits, 0);
}

#[test]
fn dock_preview_builds_once_per_target_while_motion_advances() {
    let mut dock = studio();
    let original = dock.workspace.clone();
    let builds = |dock: &Dock| dock.interaction.preview.as_ref().unwrap().proposal_builds;
    dock.theme.base.interface_animations = true;
    let tab = dock.tab(Steps).center();
    let target = dock.body(Arrangement).right_center() - vec2(16., 0.);
    dock.point_at(tab);
    dock.button(tab, PointerButton::Primary, true);
    dock.frame(vec![Event::PointerMoved(target)]);
    let opening = dock.body(Steps);
    assert_eq!(builds(&dock), 1);
    dock.settle();
    assert!(dock.body(Steps).width() > opening.width());
    dock.point_at(target + vec2(0., 3.));
    assert_eq!(builds(&dock), 1);
    assert!(dock.interaction.motion.is_none());
    dock.assert_preview(&original, 0);

    dock.theme.base.interface_animations = false;
    let bottom = dock.chrome_target(Side::Below);
    dock.point_at(bottom);
    assert_eq!(builds(&dock), 2);
    dock.assert_window_dock(Steps, Side::Below);
    dock.point_at(pos2(dock.viewport.left() - 20., target.y));
    assert_eq!(builds(&dock), 3);
    dock.assert_highlight(None);
    dock.assert_preview(&original, 0);

    // The release pass resolves its own target even without a preceding move there.
    let top = dock.chrome_target(Side::Above);
    dock.release(top);
    assert_eq!(dock.commits, 1);
    assert!(!dock.interaction.previewing());
    dock.assert_window_dock(Steps, Side::Above);
}

#[test]
fn dock_preview_discards_pass_local_tab_clicks_and_resized_sources() {
    let mut dock = studio();
    dock.workspace.apply(Op::Detach(Steps));
    dock.settle();
    let original = dock.workspace.clone();
    let bottom = dock.chrome_target(Side::Below);
    dock.detached_drag = Some((Steps, bottom, false));
    dock.settle();
    let browser = dock.tab(Browser).center();
    dock.point_at(browser);
    dock.button(browser, PointerButton::Primary, true);
    dock.button(browser, PointerButton::Primary, false);
    assert!(dock.jobs.iter().any(|&(p, _)| p == Browser));
    dock.frame(vec![]);
    assert!(dock.jobs.iter().any(|&(p, _)| p == Inspector));
    let preview = dock.interaction.preview.as_ref().unwrap();
    assert_eq!(preview.proposal_builds, 2);
    dock.assert_preview(&original, 0);

    dock.detached_drag = None;
    dock.work.max.x -= 80.;
    dock.frame(vec![]);
    assert!(!dock.interaction.previewing());
    assert!(!dock.jobs.iter().any(|&(p, _)| p == Steps));
    dock.assert_preview(&original, 0);
}

#[test]
fn reordering_tabs_makes_room_and_commits_once() {
    let mut dock = studio();
    let original = dock.workspace.clone();
    let arrangement = dock.body(Arrangement);
    let mixer = dock.tab(Mixer);
    let before_mixer = mixer.center() - vec2(12., 0.);

    dock.start_drag(Steps, before_mixer);
    dock.assert_preview(&original, 0);
    let order = [Piano, Steps, Mixer, Source, Api, Curves];
    assert_eq!(dock.order(Piano), order);
    assert!(dock.tab(Mixer).left() > mixer.left());
    assert_eq!(dock.body(Arrangement), arrangement);

    dock.release(before_mixer);
    assert_eq!(dock.commits, 1);
    assert_eq!(dock.order(Piano), order);
    assert!(dock.workspace.active(Steps));

    let committed = dock.workspace.clone();
    dock.point_at(mixer.center());
    dock.assert_preview(&committed, 1);
}

#[test]
fn disabling_interface_animations_settles_the_current_tab_preview() {
    let mut dock = studio();
    dock.theme.base.interface_animations = true;
    let tab = dock.tab(Steps).center();
    let mixer = dock.tab(Mixer);
    let target = mixer.center() - vec2(12., 0.);
    dock.point_at(tab);
    dock.button(tab, PointerButton::Primary, true);
    dock.frame(vec![Event::PointerMoved(target)]);
    let moving = dock.tab(Mixer);
    assert!(moving.left() > mixer.left());
    dock.theme.base.interface_animations = false;
    dock.frame(vec![]);
    let settled = dock.tab(Mixer);
    assert!(settled.left() > moving.left());
    assert!(dock.interaction.motion.is_none());
    dock.theme.base.interface_animations = true;
    dock.frame(vec![]);
    assert_eq!(dock.tab(Mixer), settled);
    assert_eq!(dock.commits, 0);
    dock.release(target);
    assert_eq!(dock.tab(Mixer), settled);
    assert_eq!(dock.commits, 1);
}

#[test]
fn merging_groups_reflows_both_tab_strips_before_release() {
    let mut dock = studio();
    let original = dock.workspace.clone();
    let browser = dock.tab(Browser);
    let source = dock.tab(Source);
    let inspector_body = dock.body(Inspector);
    let before_browser = browser.center() - vec2(10., 0.);

    dock.start_drag(Steps, before_browser);
    dock.assert_preview(&original, 0);
    assert_eq!(dock.order(Inspector), [Inspector, Steps, Browser]);
    assert_eq!(dock.order(Piano), [Piano, Mixer, Source, Api, Curves]);
    assert!(dock.tab(Browser).left() > browser.left());
    assert!(dock.tab(Source).left() < source.left());
    assert_eq!(dock.body(Steps), inspector_body);
    dock.assert_highlight(Some(Steps));

    dock.release(before_browser);
    assert_eq!(dock.commits, 1);
    assert_eq!(dock.order(Inspector), [Inspector, Steps, Browser]);
    assert_eq!(dock.body(Steps), inspector_body);
    dock.assert_highlight(None);

    let browser = dock.tab(Browser).center();
    dock.point_at(browser);
    dock.button(browser, PointerButton::Primary, true);
    dock.release(browser);
    assert!(dock.workspace.active(Browser));
}

#[test]
fn drop_highlight_tracks_the_animated_split_and_clears_outside() {
    let mut dock = studio();
    dock.theme.base.interface_animations = true;
    dock.theme.base.accent = Color32::RED;
    let tab = dock.tab(Steps).center();
    let target = dock.body(Arrangement).right_center() - vec2(16., 0.);
    dock.point_at(tab);
    dock.button(tab, PointerButton::Primary, true);
    dock.frame(vec![Event::PointerMoved(target)]);
    dock.assert_highlight(Some(Steps));
    let opening = dock.body(Steps);
    dock.settle();
    assert!(opening.width() < dock.body(Steps).width());
    dock.assert_highlight(Some(Steps));

    dock.point_at(pos2(dock.viewport.left() - 20., target.y));
    dock.assert_highlight(None);
    assert_eq!(dock.commits, 0);
}

#[test]
fn local_split_moves_the_neighbor_before_release() {
    let mut dock = studio();
    let original = dock.workspace.clone();
    let arrangement = dock.body(Arrangement);
    let inspector = dock.body(Inspector);
    let target = arrangement.right_center() - vec2(arrangement.width() * 0.1, 0.);

    dock.start_drag(Steps, target);
    dock.assert_preview(&original, 0);
    assert_eq!(dock.order(Steps), [Steps]);
    assert!(dock.body(Arrangement).width() < arrangement.width());
    assert!(dock.body(Steps).left() > dock.body(Arrangement).right());
    assert_eq!(dock.body(Steps).right(), arrangement.right());
    assert_eq!(dock.body(Inspector), inspector);
    let preview = dock.jobs.clone();

    dock.release(target);
    assert_eq!(dock.commits, 1);
    assert_eq!(dock.jobs, preview);
}

#[test]
fn docking_hands_the_displayed_layout_to_the_workspace_on_release() {
    for animate in [false, true] {
        let mut dock = studio();
        dock.theme.base.interface_animations = animate;
        let original = dock.workspace.clone();
        let target = dock.body(Arrangement).right_center() - vec2(20., 0.);
        dock.start_drag(Steps, target);
        dock.assert_preview(&original, 0);
        let jobs = dock.jobs.clone();
        let tab = dock.tab(Steps);
        dock.assert_highlight(Some(Steps));
        dock.button(target, PointerButton::Primary, false);
        let mut committed = dock.workspace.clone();
        assert!(committed.active(Steps));
        for _ in 0..=12 {
            assert_eq!(dock.jobs, jobs);
            assert_eq!(dock.tab(Steps), tab);
            dock.assert_highlight(None);
            dock.assert_preview(&committed, 1);
            dock.frame(vec![]);
        }
    }
}

#[test]
fn dock_dividers_keep_the_local_split_after_release_without_a_dock_operation() {
    for horizontal in [false, true] {
        let mut dock = studio();
        let body = dock.body(Arrangement);
        let (start, delta) = if horizontal {
            (body.center_bottom() + vec2(0., 2.), vec2(0., 36.))
        } else {
            (body.left_center() - vec2(2., 0.), vec2(36., 0.))
        };
        dock.button(start, PointerButton::Primary, true);
        dock.point_at(start + delta);
        let resized = dock.workspace.clone();
        let jobs = dock.jobs.clone();
        let after = dock.body(Arrangement);
        assert!((after.bottom() - body.bottom() - delta.y).abs() < 0.01);
        assert!((after.left() - body.left() - delta.x).abs() < 0.01);
        dock.button(start + delta, PointerButton::Primary, false);
        for _ in 0..=12 {
            assert_eq!(dock.jobs, jobs);
            dock.assert_preview(&resized, 0);
            dock.frame(vec![]);
        }
    }
}

#[test]
fn project_and_status_bars_preview_full_width_docking() {
    for side in [Side::Above, Side::Below] {
        let mut dock = studio();
        let original = dock.workspace.clone();
        let target = dock.chrome_target(side);

        dock.start_drag(Steps, target);
        dock.assert_preview(&original, 0);
        dock.assert_window_dock(Steps, side);
        let preview = dock.jobs.clone();

        dock.release(target);
        assert_eq!(dock.commits, 1, "{side:?}");
        assert_eq!(dock.jobs, preview, "{side:?}");
    }
}

#[test]
fn tab_popup_retargets_on_the_same_tab_and_in_both_tree_directions() {
    let mut dock = studio();
    let original = dock.workspace.clone();
    let tab = dock.tab(Arrangement);
    let left = tab.left_center() + vec2(tab.width() * 0.25, 0.);
    let steps = dock.tab(Steps).center();
    for (panel, at) in [
        (Arrangement, tab.center()),
        (Arrangement, left),
        (Steps, steps),
        (Arrangement, left),
        (Steps, steps),
    ] {
        dock.button(at, PointerButton::Secondary, true);
        dock.button(at, PointerButton::Secondary, false);
        let response = dock.ctx.read_response(tab_id(panel)).unwrap();
        let id = Popup::default_response_id(&response);
        assert!(Popup::is_id_open(&dock.ctx, id));
        dock.frame(vec![]);
        assert_eq!(Popup::position_of_id(&dock.ctx, id), Some(at));
        dock.assert_preview(&original, 0);
    }
    let item = dock.menu_item("Maximize panel");
    dock.point_at(item);
    dock.button(item, PointerButton::Primary, true);
    dock.assert_preview(&original, 0);
    dock.release(item);
    assert_eq!(dock.commits, 1);
    assert_eq!(dock.workspace.maximized, Some(Steps));
    assert!(!Popup::is_any_open(&dock.ctx));
}

#[test]
fn tab_popup_retarget_cancels_on_focus_loss() {
    let mut dock = studio();
    let original = dock.workspace.clone();
    dock.open_menu(Arrangement);
    let tab = dock.tab(Steps).center();
    dock.button(tab, PointerButton::Secondary, true);
    dock.focused = false;
    dock.button(tab, PointerButton::Secondary, false);
    dock.frame(vec![]);
    assert!(!Popup::is_any_open(&dock.ctx));
    dock.assert_preview(&original, 0);
}

#[test]
fn window_docking_menu_keeps_the_layout_until_each_side_is_clicked() {
    for (label, side) in [
        ("Dock to window top", Side::Above),
        ("Dock to window bottom", Side::Below),
        ("Dock to window left", Side::Left),
        ("Dock to window right", Side::Right),
    ] {
        let mut dock = studio();
        let original = dock.workspace.clone();
        let original_jobs = dock.jobs.clone();
        let assert_unchanged = |dock: &Dock| {
            dock.assert_preview(&original, 0);
            assert!(!dock.interaction.previewing(), "{label}");
            assert_eq!(dock.jobs, original_jobs, "{label}");
            dock.assert_highlight(None);
        };
        dock.open_menu(Steps);
        assert_unchanged(&dock);
        let item = dock.menu_item(label);
        dock.point_at(item);
        assert_unchanged(&dock);
        dock.button(item, PointerButton::Primary, true);
        assert_unchanged(&dock);

        dock.release(item);
        assert_eq!(dock.commits, 1, "{label}");
        dock.assert_window_dock(Steps, side);
        dock.assert_highlight(None);
    }
}

#[test]
fn small_pointer_movements_across_a_tab_boundary_keep_the_announced_slot() {
    let mut dock = studio();
    let original = dock.workspace.clone();
    let boundary = dock.tab(Mixer).center();
    dock.start_drag(Steps, boundary - vec2(12., 0.));

    let order = [Piano, Steps, Mixer, Source, Api, Curves];
    let mixer = dock.tab(Mixer);
    for dx in [0.75, -0.75, 0.75, -0.75, 0.75] {
        dock.point_at(boundary + vec2(dx, 0.));
        dock.assert_preview(&original, 0);
        assert_eq!(dock.order(Piano), order, "pointer offset {dx}");
        assert_eq!(dock.tab(Mixer), mixer, "pointer offset {dx}");
    }

    dock.release(boundary + vec2(0.75, 0.));
    assert_eq!(dock.commits, 1);
    assert_eq!(dock.order(Piano), order);
}

#[test]
fn escape_and_focus_loss_restore_the_layout_and_discard_the_later_release() {
    for lose_focus in [false, true] {
        let mut dock = studio();
        let original = dock.workspace.clone();
        let original_jobs = dock.jobs.clone();
        let target = dock.chrome_target(Side::Above);
        dock.start_drag(Steps, target);
        dock.assert_window_dock(Steps, Side::Above);

        let cancel = if lose_focus {
            dock.focused = false;
            Event::WindowFocused(false)
        } else {
            Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }
        };
        dock.frame(vec![cancel]);
        dock.assert_highlight(None);
        dock.settle();
        dock.assert_preview(&original, 0);
        assert_eq!(dock.jobs, original_jobs, "focus lost: {lose_focus}");

        if lose_focus {
            dock.focused = true;
            dock.frame(vec![Event::WindowFocused(true)]);
        }
        dock.release(target);
        dock.assert_preview(&original, 0);
        assert_eq!(dock.jobs, original_jobs, "focus lost: {lose_focus}");
    }
}

#[test]
fn detached_panel_previews_redocking_before_its_window_is_removed() {
    let mut dock = studio();
    let outside = pos2(dock.viewport.left() - 20., dock.work.center().y);
    dock.start_drag(Steps, outside);
    dock.release(outside);
    assert_eq!(dock.commits, 1);
    assert_eq!(dock.workspace.windows.len(), 1);
    assert_eq!(dock.workspace.windows[0].panel, Steps);
    let detached = dock.workspace.clone();
    let target = dock.chrome_target(Side::Below);

    // Feed the translated pointer used by the detached window's Dock control.
    dock.detached_drag = Some((Steps, target, false));
    dock.settle();
    dock.assert_preview(&detached, 1);
    dock.assert_window_dock(Steps, Side::Below);
    dock.assert_highlight(Some(Steps));
    let preview = dock.jobs.clone();

    dock.detached_drag = Some((Steps, target, true));
    dock.frame(vec![]);
    dock.detached_drag = None;
    for _ in 0..=12 {
        assert_eq!(dock.commits, 2);
        assert!(dock.workspace.windows.is_empty());
        assert_eq!(dock.jobs, preview);
        dock.frame(vec![]);
    }
    dock.assert_highlight(None);
}

#[test]
fn narrow_window_keeps_the_preview_within_the_workspace() {
    let mut dock = Dock::new(vec2(480., 420.));
    let original = dock.workspace.clone();
    let target = dock.chrome_target(Side::Below);

    dock.start_drag(Steps, target);
    dock.assert_preview(&original, 0);
    dock.assert_window_dock(Steps, Side::Below);
    for &(panel, rect) in &dock.jobs {
        assert!(
            rect.is_positive() && dock.work.contains_rect(rect),
            "{panel:?}: {rect:?}"
        );
    }

    let preview = dock.jobs.clone();
    dock.release(target);
    assert_eq!(dock.commits, 1);
    assert_eq!(dock.jobs, preview);
}

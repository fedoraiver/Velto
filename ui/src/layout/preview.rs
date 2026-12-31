//! Resolve drops against the last committed geometry. Only the proposed tree is painted.
use super::*;
use crate::theme::Transition;

const EDGES: [(Side, &str); 4] = [
    (Side::Above, "Dock to window top"),
    (Side::Below, "Dock to window bottom"),
    (Side::Left, "Dock to window left"),
    (Side::Right, "Dock to window right"),
];

// The path to the group changes as soon as a split is proposed.
pub(super) fn tab_id(panel: Panel) -> Id {
    Id::new(("workspace-tab", panel))
}

pub(super) struct Preview {
    panel: Panel,
    source: Workspace,
    zones: Vec<DropZone>,
    target: Option<Op>,
    pub(super) proposal: Option<Workspace>,
    #[cfg(test)]
    pub(super) proposal_builds: usize,
}

impl DropZone {
    fn bounds(&self) -> Rect {
        self.header.union(self.body)
    }

    fn tab(&self, panel: Panel) -> Option<Rect> {
        self.tabs.iter().find(|t| t.0 == panel).map(|t| t.1)
    }

    pub(super) fn closest_edge(&self, pos: Pos2, previous: Option<Side>) -> Side {
        let r = self.body;
        // Keep the edge reachable on large displays while reserving the
        // middle half for merging, even in a very small group.
        let band = |span: f32, preferred: f32| preferred.min(0.245 * span).max(0.12 * span).max(1.);
        let x = band(r.width(), 74.);
        let y = band(r.height(), 50.);
        let mut closest = Side::Center;
        let mut distance = 1.;
        for (side, d) in [
            (Side::Above, (pos.y - r.top()) / y),
            (Side::Below, (r.bottom() - pos.y) / y),
            (Side::Left, (pos.x - r.left()) / x),
            (Side::Right, (r.right() - pos.x) / x),
        ] {
            let d = if Some(side) == previous { d - 0.095 } else { d };
            if d < distance {
                closest = side;
                distance = d;
            }
        }
        closest
    }
}

fn hit(
    zones: &[DropZone],
    viewport: Rect,
    work: Rect,
    panel: Panel,
    pos: Pos2,
    previous: Option<Op>,
) -> Option<Op> {
    if !viewport.contains(pos) {
        return None;
    }
    let global = |side| Op::Move(panel, None, side);
    let strip = if (pos.y - work.center().y).abs() < 50. {
        23.
    } else {
        7.
    };
    // The full bars win at the window corners. Allow a small return margin
    // so the top and bottom targets don't flicker on the workspace boundary.
    if pos.y <= work.top() || previous == Some(global(Side::Above)) && pos.y < work.top() + 6. {
        return Some(global(Side::Above));
    }
    if pos.y >= work.bottom() || previous == Some(global(Side::Below)) && pos.y > work.bottom() - 7.
    {
        return Some(global(Side::Below));
    }
    if pos.x < work.left() + strip {
        return Some(global(Side::Left));
    }
    if pos.x > work.right() - strip {
        return Some(global(Side::Right));
    }
    if zones.is_empty() {
        return Some(global(Side::Center));
    }
    zones.iter().find_map(|zone| {
        let (anchor, mut side, _) = zone.target(panel, pos)?;
        if let Some(Op::Move(_, Some(prev), prior)) = previous
            && prev == anchor
        {
            // Use the same post-removal indices as Workspace::apply. A
            // small reverse movement must cross the midpoint decisively.
            if let (Side::Tab(next), Side::Tab(last)) = (side, prior) {
                if next.abs_diff(last) == 1
                    && let Some((_, tab)) = zone
                        .tabs
                        .iter()
                        .filter(|(p, _)| *p != panel)
                        .nth(next.min(last))
                    && (pos.x - tab.center().x).abs() < 4.
                {
                    side = prior;
                }
            } else if !matches!(side, Side::Tab(_)) {
                side = zone.closest_edge(pos, Some(prior));
            }
        }
        Some(Op::Move(panel, Some(anchor), side))
    })
}

impl Interaction {
    pub fn previewing(&self) -> bool {
        self.preview.is_some()
    }

    pub fn preview_window(&self) -> Option<Panel> {
        let (panel, _) = self.window_drag?;
        self.preview.as_ref()?.target.map(|_| panel)
    }

    fn panel_with_id(&self, id: Id) -> Option<Panel> {
        self.zones
            .iter()
            .flat_map(|z| &z.tabs)
            .find(|(p, _)| tab_id(*p) == id)
            .map(|t| t.0)
    }

    // Resolve clicks before painting so the new layout appears on the click pass.
    fn tab_menu(&self, ctx: &Context, workspace: &mut Workspace) -> Option<Op> {
        if !Popup::is_any_open(ctx)
            && !ctx.input(|i| i.pointer.secondary_released() || i.any_touches())
        {
            return None;
        }
        let cancelled = ctx.input(widgets::pointer_cancelled);
        // A newly clicked tab can come after the open menu's owner in the tree.
        let (panel, response) = self
            .zones
            .iter()
            .flat_map(|z| &z.tabs)
            .filter_map(|&(p, _)| {
                let r = ctx.read_response(tab_id(p))?;
                ((!cancelled && r.secondary_clicked()) || r.context_menu_opened()).then_some((p, r))
            })
            .max_by_key(|(_, r)| r.secondary_clicked())?;
        if cancelled {
            Popup::close_id(ctx, Popup::default_response_id(&response));
            return None;
        }
        let Node::Group { tabs, .. } = workspace.root.as_mut()?.containing(panel)? else {
            return None;
        };
        let zh = self.zh;
        let mut clicked = None;
        widgets::context_menu(&response).show(|ui| {
            if tabs.len() > 1 {
                let index = tabs.iter().position(|p| *p == panel).unwrap();
                clicked = tab_order_menu(ui, zh, tabs, index);
                ui.separator();
            }
            for (side, label) in EDGES {
                if ui.button(tr(zh, label)).clicked() {
                    clicked = Some(Op::Move(panel, None, side));
                }
            }
            ui.separator();
            let maximize = if workspace.maximized.is_some() {
                "Restore panel"
            } else {
                "Maximize panel"
            };
            if tabs != &[Transport] && ui.button(tr(zh, maximize)).clicked() {
                clicked = Some(Op::Maximize(panel));
            }
            if ui.button(tr(zh, "Detach")).clicked() {
                clicked = Some(Op::Detach(panel));
            }
            if ui.button(tr(zh, "Hide")).clicked() {
                clicked = Some(Op::Hide(panel));
            }
            if clicked.is_some() {
                ui.close();
            }
        })?;
        clicked
    }

    fn target(&self, ctx: &Context, panel: Panel, pos: Pos2) -> Option<Op> {
        let preview = self.preview.as_ref().filter(|p| p.panel == panel);
        hit(
            preview.map_or(&self.zones, |p| &p.zones),
            ctx.viewport_rect(),
            self.work?,
            panel,
            pos,
            preview.and_then(|p| p.target),
        )
    }

    fn clear(&mut self) {
        self.drag = None;
        self.window_drag = None;
        self.motion = None;
        self.preview = None;
    }

    // The owner applies the operation after painting the frame. Keep showing
    // its result on the release pass, without re-emitting it on the next one.
    fn finish(&mut self, ctx: &Context, workspace: &Workspace) -> Option<Workspace> {
        self.clear();
        let op @ Op::Move(..) = self.op? else {
            return None;
        };
        let mut proposed = workspace.clone();
        proposed.apply(op);
        ctx.request_repaint();
        Some(proposed)
    }

    pub(super) fn prepare(
        &mut self,
        ui: &Ui,
        work: Rect,
        workspace: &mut Workspace,
        zh: bool,
        animate: bool,
    ) -> Option<Workspace> {
        let ctx = ui.ctx();
        self.zh = zh;
        if self.preview.as_ref().is_some_and(|p| {
            self.work != Some(work)
                || workspace.root != p.source.root
                || workspace.maximized != p.source.maximized
                || !workspace.visible(p.panel)
        }) {
            self.clear();
        }
        self.work = Some(work);
        if let Some(id) = ctx.drag_started_id()
            && ui.input(|i| i.pointer.primary_down())
        {
            self.drag = self.panel_with_id(id);
        }
        let (panel, target) = if let Some((panel, pos)) = self.window_drag {
            (panel, self.target(ctx, panel, pos))
        } else if let Some(panel) = self.drag {
            let id = tab_id(panel);
            let (pos, released, cancelled) = ui.input(|i| {
                (
                    i.pointer.interact_pos(),
                    i.pointer.primary_released(),
                    dock_cancelled(i),
                )
            });
            // egui also ends a drag on cancellation. Only the matching
            // primary release may change the saved workspace.
            if cancelled
                || !(ctx.is_being_dragged(id) || released && ctx.drag_stopped_id() == Some(id))
            {
                if ctx.is_being_dragged(id) {
                    ctx.stop_dragging();
                }
                self.clear();
                return None;
            }
            let target = pos.and_then(|p| self.target(ctx, panel, p));
            if released {
                self.op = target.or_else(|| {
                    pos.filter(|p| p.is_finite() && !ctx.viewport_rect().contains(*p))
                        .map(|_| Op::Detach(panel))
                });
                return self.finish(ctx, workspace);
            }
            (panel, target)
        } else {
            if let Some(op) = self.tab_menu(ctx, workspace) {
                self.op = Some(op);
            }
            return self.finish(ctx, workspace);
        };

        if self.preview.as_ref().is_none_or(|p| p.panel != panel) {
            self.preview = Some(Preview {
                source: workspace.clone(),
                zones: self.zones.clone(),
                panel,
                target: None,
                proposal: None,
                #[cfg(test)]
                proposal_builds: 0,
            });
        }
        let preview = self.preview.as_mut().unwrap();
        let time = ui.input(|i| i.time);
        if !animate {
            self.motion = None;
        }
        if preview.target != target {
            preview.proposal = None;
            preview.target = target;
            if animate {
                self.motion = target.map(|op| Motion::new(op, &self.zones, time));
            }
        }
        if let Some(motion) = &mut self.motion {
            if !motion.advance(time) {
                self.motion = None;
            } else {
                ctx.request_repaint();
            }
        }
        // Motion and pointer hit testing still advance every pass. Only the tree
        // produced by applying the same operation to the frozen source is reusable.
        if let Some(proposed) = preview.proposal.take() {
            return Some(proposed);
        }
        #[cfg(test)]
        {
            preview.proposal_builds += 1;
        }
        let mut proposed = preview.source.clone();
        if let Some(op) = target {
            proposed.apply(op);
        }
        Some(proposed)
    }

    // The native Dock handle is read after the main viewport has been drawn.
    // Carry its position to the next pass but resolve releases immediately.
    pub fn drop_at(
        &mut self,
        ui: &Ui,
        _t: &Theme,
        panel: Panel,
        pos: Option<Pos2>,
        released: bool,
        detach: bool,
    ) {
        let pos = pos.filter(|p| p.is_finite());
        if released {
            self.op = pos.and_then(|p| {
                if detach && !ui.ctx().viewport_rect().contains(p) {
                    Some(Op::Detach(panel))
                } else {
                    self.target(ui.ctx(), panel, p)
                }
            });
            self.clear();
        } else {
            self.window_drag = pos.map(|p| (panel, p));
        }
        ui.ctx().request_repaint();
    }

    pub fn cancel_window_drag(&mut self, ctx: &Context, panel: Panel) {
        if self.window_drag.is_some_and(|(p, _)| p == panel) {
            self.clear();
            ctx.request_repaint();
        }
    }

    pub fn overlay(&self, ui: &Ui, theme: &Theme) {
        let Some(preview) = &self.preview else { return };
        if self.drag.is_none() && self.window_drag.is_none() {
            return;
        }
        let painter = ui
            .ctx()
            .layer_painter(LayerId::new(Order::Tooltip, Id::new("dock")));
        let viewport = ui.ctx().viewport_rect();
        let Some(work) = self.work else { return };
        let accent = theme.accent;
        let center = work.center().y;
        for (side, label) in EDGES {
            let (rect, text) = match side {
                Side::Above => (
                    Rect::from_min_max(viewport.min, pos2(viewport.right(), work.top())),
                    tr(self.zh, label),
                ),
                Side::Below => (
                    Rect::from_min_max(pos2(viewport.left(), work.bottom()), viewport.max),
                    tr(self.zh, label),
                ),
                Side::Left => (
                    Rect::from_center_size(pos2(work.left() + 11., center), vec2(22., 76.)),
                    "<".to_owned(),
                ),
                Side::Right => (
                    Rect::from_center_size(pos2(work.right() - 11., center), vec2(22., 76.)),
                    ">".to_owned(),
                ),
                _ => unreachable!(),
            };
            let active = preview.target == Some(Op::Move(preview.panel, None, side));
            let rect = rect.shrink(2.).intersect(viewport);
            if rect.is_positive() {
                painter.rect(
                    rect,
                    4,
                    if active { accent } else { theme.raised },
                    (1., accent),
                    StrokeKind::Inside,
                );
                painter.with_clip_rect(rect).text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    text,
                    theme.font_id(TextRole::Parameter),
                    if active { theme.bg } else { theme.text },
                );
            }
        }
        let Some(Op::Move(panel, anchor, side)) = preview.target else {
            return;
        };
        // Hit testing uses frozen source zones. Follow the painted group instead,
        // including intermediate animation frames, without registering a widget.
        if let Some((group, tab)) = self.zones.iter().find_map(|z| Some((z, z.tab(panel)?))) {
            let blue = Color32::from_rgb(48, 144, 255);
            let bounds = group.bounds().intersect(work);
            if bounds.is_positive() {
                painter.rect(
                    bounds,
                    3,
                    blue.gamma_multiply(0.24),
                    (2., blue),
                    StrokeKind::Inside,
                );
            }
            let tab = tab.intersect(group.strip);
            if tab.is_positive() {
                painter.rect_stroke(tab, 3, (1.5, blue), StrokeKind::Inside);
            }
        }
        let Some(pos) = self
            .window_drag
            .map(|d| d.1)
            .or_else(|| ui.input(|i| i.pointer.interact_pos()))
        else {
            return;
        };
        let label =
            if let Some((_, label)) = EDGES.iter().find(|(s, _)| *s == side && anchor.is_none()) {
                tr(self.zh, label)
            } else {
                match side {
                    Side::Tab(index) => format!("{} {}", tr(self.zh, "Insert tab at"), index + 1),
                    Side::Above => tr(self.zh, "Split above"),
                    Side::Below => tr(self.zh, "Split below"),
                    Side::Left => tr(self.zh, "Split left"),
                    Side::Right => tr(self.zh, "Split right"),
                    Side::Center => tr(self.zh, "Join group"),
                }
            };
        let text = painter.layout_no_wrap(label, theme.font_id(TextRole::Parameter), theme.text);
        let size = text.size() + vec2(16., 8.);
        let mut min = pos + vec2(16., 18.);
        if min.x + size.x > viewport.right() {
            min.x = pos.x - 12. - size.x;
        }
        if min.y + size.y > viewport.bottom() {
            min.y = pos.y - 12. - size.y;
        }
        let badge = Rect::from_min_size(min.max(viewport.min), size);
        painter.rect(badge, 4, theme.panel, (1., accent), StrokeKind::Inside);
        painter.galley(badge.min + vec2(8., 4.), text, theme.text);
    }
}

/// Start each transition from the rectangles actually visible on the last pass.
/// Group identity comes from a surviving tab, independent of the tree path.
pub(super) struct Motion {
    from: Vec<DropZone>,
    panel: Panel,
    side: Side,
    start: f64,
    progress: f32,
}

impl Motion {
    fn new(op: Op, from: &[DropZone], start: f64) -> Self {
        let Op::Move(panel, _, side) = op else {
            unreachable!()
        };
        Self {
            from: from.to_vec(),
            panel,
            side,
            start,
            progress: 0.,
        }
    }

    fn advance(&mut self, now: f64) -> bool {
        let transition = if matches!(self.side, Side::Tab(_) | Side::Center) {
            Transition::Reorder
        } else {
            Transition::Split
        };
        self.progress = transition.progress(now - self.start);
        self.progress < 1.
    }

    pub(super) fn group(&self, tabs: &[Panel], end: Rect) -> Rect {
        let start = if let Some(&anchor) = tabs.iter().find(|p| **p != self.panel) {
            self.from
                .iter()
                .find(|z| z.tab(anchor).is_some())
                .map_or(end, DropZone::bounds)
        } else if let Some(z) = self
            .from
            .iter()
            .find(|z| z.tabs.len() == 1 && z.tab(self.panel).is_some())
        {
            z.bounds()
        } else {
            // Open a new split from the same edge as its moving divider.
            let mut start = end;
            match self.side {
                Side::Above => start.max.y = start.min.y,
                Side::Below => start.min.y = start.max.y,
                Side::Left => start.max.x = start.min.x,
                Side::Right => start.min.x = start.max.x,
                _ => {}
            }
            start
        };
        start.lerp_towards(&end, self.progress)
    }

    pub(super) fn tab(&self, panel: Panel, header: Rect, end: Rect) -> Rect {
        let Some((source, start)) = self.from.iter().find_map(|z| Some((z, z.tab(panel)?))) else {
            return end;
        };
        // Body translation is already reflected in the new header. Only
        // interpolate the tab's offset and width within that moving header.
        if panel == self.panel && !source.header.intersects(header) {
            return end;
        }
        start
            .translate(header.min - source.header.min)
            .lerp_towards(&end, self.progress)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zone() -> DropZone {
        let header = Rect::from_min_size(pos2(100., 100.), vec2(600., 30.));
        DropZone {
            header,
            strip: header,
            body: Rect::from_min_size(header.left_bottom(), vec2(600., 300.)),
            tabs: vec![(Piano, Rect::from_min_size(header.min, vec2(90., 30.)))],
        }
    }

    #[test]
    fn full_width_bars_take_priority_and_retain_the_edge_on_small_reversals() {
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1000., 800.));
        let work = viewport.shrink2(vec2(0., 30.));
        let zones = [zone()];
        let target = |p, last| hit(&zones, viewport, work, Mixer, p, last);
        let above = Some(Op::Move(Mixer, None, Side::Above));
        let below = Some(Op::Move(Mixer, None, Side::Below));
        for x in [0., 500., 999.] {
            assert_eq!(target(pos2(x, 24.), None), above);
            assert_eq!(target(pos2(x, 34.), above), above);
            assert_eq!(target(pos2(x, 781.), None), below);
            assert_eq!(target(pos2(x, 765.), below), below);
        }
        assert_eq!(
            target(pos2(5., 34.), None),
            Some(Op::Move(Mixer, None, Side::Left))
        );
        assert_eq!(
            target(pos2(980., 400.), None),
            Some(Op::Move(Mixer, None, Side::Right))
        );
        assert_eq!(target(pos2(-1., 20.), above), None);
    }

    #[test]
    fn tab_slot_holds_only_until_the_pointer_clears_the_midpoint_margin() {
        let zone = zone();
        let center = zone.tabs[0].1.center();
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1000., 800.));
        let before = Some(Op::Move(Mixer, Some(Piano), Side::Tab(0)));
        let after = Some(Op::Move(Mixer, Some(Piano), Side::Tab(1)));
        let target = |dx, last| {
            hit(
                std::slice::from_ref(&zone),
                viewport,
                viewport,
                Mixer,
                center + vec2(dx, 0.),
                last,
            )
        };
        assert_eq!(target(1., before), before);
        assert_eq!(target(6., before), after);
        assert_eq!(target(-1., after), after);
        assert_eq!(target(-6., after), before);
    }

    #[test]
    fn corners_rank_the_distance_relative_to_each_split_zone() {
        let zone = zone();
        let r = zone.body;
        for (corner, dx, dy, horizontal, vertical) in [
            (r.left_top(), 1.0_f32, 1.0_f32, Side::Left, Side::Above),
            (r.right_top(), -1., 1., Side::Right, Side::Above),
            (r.left_bottom(), 1., -1., Side::Left, Side::Below),
            (r.right_bottom(), -1., -1., Side::Right, Side::Below),
        ] {
            let edge =
                |x: f32, y: f32, prior| zone.closest_edge(corner + vec2(dx * x, dy * y), prior);
            assert_eq!(edge(20., 8., None), vertical);
            assert_eq!(edge(20., 16., None), horizontal);
            assert_eq!(edge(20., 16., Some(vertical)), vertical);
        }
        assert_eq!(zone.closest_edge(r.center(), None), Side::Center);
    }

    #[test]
    fn retargeting_starts_from_the_current_group_and_tab_positions() {
        let origin = zone();
        let mut moving = Motion::new(Op::Move(Mixer, None, Side::Left), &[origin.clone()], 1.);
        assert!(moving.advance(1.05));
        let end = origin.bounds().translate(vec2(120., 0.));
        let current = moving.group(&[Piano], end);
        assert!(origin.header.left() < current.left() && current.left() < end.left());
        let delta = current.min - origin.header.min;
        let header = origin.header.translate(delta);
        let tab = moving.tab(
            Piano,
            header,
            origin.tabs[0].1.translate(delta + vec2(50., 0.)),
        );
        assert!(tab.left() > header.left() && tab.left() < header.left() + 50.);
        let visible = DropZone {
            header,
            strip: header,
            body: origin.body.translate(delta),
            tabs: vec![(Piano, tab)],
        };
        let mut next = Motion::new(Op::Move(Mixer, Some(Piano), Side::Tab(0)), &[visible], 1.05);
        let resumed = next.group(&[Mixer, Piano], origin.bounds());
        assert!(
            resumed.min.distance(current.min) < 0.001 && resumed.max.distance(current.max) < 0.001
        );
        assert_eq!(next.tab(Piano, header, origin.tabs[0].1), tab);
        assert!(!next.advance(1.3));
        assert_eq!(
            next.group(&[Mixer, Piano], origin.bounds()),
            origin.bounds()
        );
    }
}

use super::*;
use crate::theme::Transition;
use std::collections::{HashMap, HashSet};

const SIZE: Vec2 = vec2(136., 58.);
const STEP: Vec2 = vec2(192., 88.);
const MARGIN: f32 = 18.;

#[derive(Default, Clone)]
pub(super) struct Canvas {
    pub selected: Option<String>,
    pub marked: HashSet<String>,
    pub grouping: bool,
    pub folded: HashSet<String>,
    pub armed: Option<String>,
    positions: HashMap<String, Pos2>,
    motion: HashMap<String, Motion>,
}

#[derive(Clone)]
struct Motion {
    from: Pos2,
    at: Pos2,
    target: Pos2,
    start: f64,
}

impl Motion {
    fn still(at: Pos2) -> Self {
        Self {
            from: at,
            at,
            target: at,
            start: 0.,
        }
    }

    fn show(&mut self, target: Pos2, now: f64, animate: bool) -> Pos2 {
        if !animate {
            *self = Self::still(target);
        } else if self.target != target {
            self.from = self.at;
            self.target = target;
            self.start = now;
        }
        self.at = self
            .from
            .lerp(target, Transition::Reorder.progress(now - self.start));
        self.at
    }
}

struct CableDrag {
    owner: Id,
    source: String,
}

struct CardDrag {
    id: Id,
    offset: Vec2,
}

struct Card {
    id: String,
    title: String,
    detail: String,
    folded: bool,
    hit: Rect,
    paint: Rect,
}

// Rank the real DAG first. Folding two non-adjacent members can introduce
// a cycle in the *drawing*, never in the signal graph.
fn layout(
    graph: &Network,
    folded: &HashSet<String>,
) -> (Vec<(String, Pos2)>, HashMap<String, String>) {
    let mut alias = HashMap::new();
    for group in &graph.groups {
        if folded.contains(&group.id) {
            for id in &group.nodes {
                alias.insert(id.clone(), format!("@{}", group.id));
            }
        }
    }
    let mut depth: HashMap<&str, usize> = graph.nodes.iter().map(|n| (n.id.as_str(), 1)).collect();
    depth.insert(INPUT, 0);
    for _ in 0..graph.nodes.len() {
        let mut changed = false;
        for edge in &graph.edges {
            let next = depth.get(edge.from.as_str()).copied().unwrap_or(0) + 1;
            if let Some(rank) = depth.get_mut(edge.to.as_str())
                && *rank < next
            {
                *rank = next;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let last = depth.values().copied().max().unwrap_or(0) + 1;
    let mut columns = vec![Vec::new(); last + 1];
    columns[0].push(INPUT.to_owned());
    columns[last].push(OUTPUT.to_owned());
    let mut used = HashSet::new();
    for node in &graph.nodes {
        let id = alias.get(&node.id).unwrap_or(&node.id);
        if used.insert(id) {
            columns[depth[node.id.as_str()]].push(id.clone());
        }
    }
    let height = columns.iter().map(Vec::len).max().unwrap_or(1);
    let mut positions = Vec::new();
    for (x, column) in columns.into_iter().filter(|c| !c.is_empty()).enumerate() {
        let center = (height - column.len()) as f32 * 0.5;
        for (y, id) in column.into_iter().enumerate() {
            positions.push((
                id,
                pos2(
                    MARGIN + x as f32 * STEP.x,
                    MARGIN + (y as f32 + center) * STEP.y,
                ),
            ));
        }
    }
    (positions, alias)
}

fn labels(g: &Network, key: &str, project: &Project, zh: bool) -> (String, String) {
    if let Some(group) = key
        .strip_prefix('@')
        .and_then(|id| g.groups.iter().find(|m| m.id == id))
    {
        return (
            group.name.clone(),
            format!("{} · {}", tr(zh, "Module group"), group.nodes.len()),
        );
    }
    if let Some(node) = g.nodes.iter().find(|n| n.id == key) {
        let kind = match node.kind {
            Kind::Split => "Signal split",
            Kind::Merge => "Signal merge",
            Kind::Instrument => "Instrument",
            Kind::Effect => "Effect",
        };
        let mut detail = tr(zh, kind);
        if let Some(d) = &node.device {
            detail.push_str(&format!(" · {}", d.format.key().to_uppercase()));
            if d.bypassed {
                detail.push_str(&format!(" · {}", tr(zh, "Bypass")));
            }
        }
        if let Some(group) = g.groups.iter().find(|m| m.nodes.contains(&node.id)) {
            detail = format!("{} · {detail}", group.name);
        }
        return (node.name.clone(), detail);
    }
    let source = key == INPUT;
    let track = if source {
        Some(&g.source)
    } else {
        g.target.as_ref()
    };
    let title = track.map_or_else(|| tr(zh, "Master"), |id| track_title(project, id));
    (
        title,
        tr(zh, if source { "Track input" } else { "Main output" }),
    )
}

fn curve(p: &Painter, a: Pos2, b: Pos2, stroke: Stroke, dashed: bool) {
    let delta = vec2(((b.x - a.x).abs() * 0.5).max(24.), 0.);
    let wire = epaint::CubicBezierShape::from_points_stroke(
        [a, a + delta, b - delta, b],
        false,
        Color32::TRANSPARENT,
        stroke,
    );
    if dashed {
        p.extend(Shape::dashed_line(&wire.flatten(Some(0.5)), stroke, 6., 4.));
    } else {
        p.add(wire);
    }
}

impl Canvas {
    pub fn arrange(&mut self) {
        self.positions.clear();
    }

    pub fn select(&mut self, id: String) {
        self.armed = None;
        self.selected = Some(id);
    }

    pub fn fold(&mut self, id: &str) {
        if !self.folded.remove(id) {
            self.folded.insert(id.into());
        }
        self.select(id.into());
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        draft: &mut Draft,
        snapshot: &Snapshot,
        project: &Project,
        zh: bool,
    ) {
        let g = &draft.graph;
        let (positions, aliases) = layout(g, &self.folded);
        let owner = ui.id().with((&g.id, &g.source, draft.revision));
        let now = ui.input(|i| i.time);
        let animate = ui.style().animation_time > 0.;
        let mut size = Vec2::ZERO;
        let mut cards = Vec::new();
        for (key, auto) in positions {
            let at = self.positions.get(&key).copied().unwrap_or(auto);
            let moving = self
                .motion
                .entry(key.clone())
                .or_insert_with(|| Motion::still(at));
            let visual = moving.show(at, now, animate);
            if visual != at {
                ui.ctx().request_repaint();
            }
            let (title, detail) = labels(g, &key, project, zh);
            let hit = Rect::from_min_size(at, SIZE);
            size = size.max(hit.max.to_vec2() + Vec2::splat(MARGIN));
            cards.push(Card {
                folded: key.starts_with('@'),
                id: key,
                title,
                detail,
                hit,
                paint: Rect::from_min_size(visual, SIZE),
            });
        }
        let mut join = None;
        let height = ui.available_height().max(148.);
        ScrollArea::both()
            .id_salt(owner)
            .auto_shrink([false, false])
            .max_height(height)
            .show(ui, |ui| {
                let (area, bg) = ui.allocate_exact_size(
                    size.max(ui.available_size().min(vec2(240., 148.))),
                    Sense::click(),
                );
                if bg.clicked() {
                    self.armed = None;
                    self.selected = None;
                }
                let origin = area.min.to_vec2();
                for c in &mut cards {
                    c.hit = c.hit.translate(origin);
                    c.paint = c.paint.translate(origin);
                }
                let tint = project
                    .tracks
                    .iter()
                    .find(|t| t.id == g.source)
                    .map(crate::panels::color)
                    .unwrap_or(ui.visuals().hyperlink_color);
                let focus = ui.visuals().text_cursor.stroke.color;
                let weak = ui.visuals().weak_text_color();
                let port = |at| Rect::from_center_size(at, Vec2::splat(20.));
                let outlet = |id: &str| owner.with(("out", id));
                let cancel = !ui.is_enabled() || ui.input(widgets::pointer_cancelled);
                if cancel {
                    self.armed = None;
                }
                let mut clicked = None;
                let mut over = None;
                for c in &mut cards {
                    let name = c.id.strip_prefix('@').unwrap_or(&c.id);
                    let body = ui
                        .interact(
                            c.hit.shrink2(vec2(11., 0.)),
                            owner.with(("card", &c.id)),
                            Sense::click_and_drag(),
                        )
                        .on_hover_cursor(CursorIcon::Grab)
                        .on_hover_text(format!("{} · {name}\n{}", c.title, c.detail));
                    if body.clicked() && !cancel {
                        if c.folded {
                            self.fold(name);
                        } else if matches!(name, INPUT | OUTPUT) {
                            self.selected = None;
                            self.armed = None;
                        } else if self.grouping && g.nodes.iter().any(|n| n.id == name) {
                            if !self.marked.remove(name) {
                                self.marked.insert(name.into());
                            }
                        } else {
                            self.select(name.into());
                        }
                    }
                    if !cancel
                        && body.drag_started_by(PointerButton::Primary)
                        && let Some(press) = ui.input(|i| i.pointer.press_origin())
                    {
                        DragAndDrop::set_payload(
                            ui.ctx(),
                            CardDrag {
                                id: body.id,
                                offset: press - c.hit.min,
                            },
                        );
                    }
                    if let Some(drag) =
                        DragAndDrop::payload::<CardDrag>(ui.ctx()).filter(|d| d.id == body.id)
                    {
                        let released = body.drag_stopped_by(PointerButton::Primary);
                        if !cancel
                            && (body.dragged() || released)
                            && let Some(pointer) = ui.input(|i| i.pointer.interact_pos())
                        {
                            let next = (pointer - drag.offset - origin).max(pos2(MARGIN, MARGIN));
                            c.paint = Rect::from_min_size(next + origin, SIZE);
                            if released && ui.rect_contains_pointer(ui.clip_rect()) {
                                self.positions.insert(c.id.clone(), next);
                                self.motion.insert(c.id.clone(), Motion::still(next));
                            }
                        }
                        if cancel || !body.dragged() {
                            DragAndDrop::clear_payload(ui.ctx());
                        }
                    }
                    if c.folded || self.grouping || cancel {
                        continue;
                    }
                    if c.id != OUTPUT {
                        let r = ui
                            .interact(
                                port(c.hit.right_center()),
                                outlet(&c.id),
                                Sense::click_and_drag(),
                            )
                            .on_hover_cursor(CursorIcon::Grab)
                            .on_hover_text(tr(zh, "Drag to an input"));
                        if r.drag_started_by(PointerButton::Primary) {
                            self.armed = None;
                            DragAndDrop::set_payload(
                                ui.ctx(),
                                CableDrag {
                                    owner,
                                    source: c.id.clone(),
                                },
                            );
                        }
                        if r.clicked() {
                            self.armed = (self.armed.as_ref() != Some(&c.id)).then(|| c.id.clone());
                        }
                    }
                    if c.id != INPUT {
                        let hit = port(c.hit.left_center());
                        if ui.rect_contains_pointer(hit) {
                            over = Some(c.id.clone());
                        }
                        if ui
                            .interact(hit, owner.with(("in", &c.id)), Sense::click())
                            .clicked()
                        {
                            clicked = Some(c.id.clone());
                        }
                    }
                }

                let released = ui.input(|i| i.pointer.primary_released());
                let captured = if released {
                    ui.ctx().drag_stopped_id()
                } else {
                    ui.ctx().dragged_id()
                };
                let drag = DragAndDrop::payload::<CableDrag>(ui.ctx()).filter(|d| d.owner == owner);
                let source = if let Some(d) = drag.as_deref() {
                    let valid = !cancel
                        && captured == Some(outlet(&d.source))
                        && cards.iter().any(|c| c.id == d.source && !c.folded);
                    if released || !valid {
                        DragAndDrop::clear_payload(ui.ctx());
                    }
                    valid.then_some(&d.source)
                } else {
                    self.armed.as_ref()
                };
                if let Some(from) = source {
                    let target = if drag.is_some() && released {
                        over.as_ref()
                    } else {
                        clicked.as_ref()
                    };
                    if let Some(to) = target
                        && draft::can_connect(g, from, to)
                    {
                        join = Some((from.clone(), to.clone()));
                    }
                    if let Some(card) = cards.iter().find(|c| &c.id == from)
                        && let Some(at) = ui.input(|i| i.pointer.interact_pos())
                    {
                        curve(
                            ui.painter(),
                            card.paint.right_center(),
                            at,
                            Stroke::new(2., focus),
                            false,
                        );
                    }
                }

                let find = |id: &String| {
                    cards
                        .iter()
                        .find(|c| &c.id == aliases.get(id).unwrap_or(id))
                };
                for edge in &g.edges {
                    let (Some(a), Some(b)) = (find(&edge.from), find(&edge.to)) else {
                        continue;
                    };
                    if a.id == b.id {
                        continue;
                    }
                    let mid = a.hit.right_center().lerp(b.hit.left_center(), 0.5);
                    let badge = ui
                        .interact(
                            Rect::from_center_size(mid, Vec2::splat(17.)),
                            owner.with(("wire", &edge.id)),
                            Sense::click(),
                        )
                        .on_hover_text(format!("{} → {} · {}", edge.from, edge.to, edge.id));
                    if badge.clicked() && !cancel {
                        self.selected = Some(edge.id.clone());
                    }
                    let hot = badge.hovered() || self.selected.as_ref() == Some(&edge.id);
                    let ink = if hot { focus } else { tint };
                    let send = g
                        .edges
                        .iter()
                        .any(|e| e.from == edge.from && e.id < edge.id);
                    let a = a.paint.right_center();
                    let b = b.paint.left_center();
                    curve(
                        ui.painter(),
                        a,
                        b,
                        Stroke::new(if hot { 3. } else { 1.8 }, ink),
                        send,
                    );
                    ui.painter()
                        .circle_filled(a.lerp(b, 0.5), if hot { 5. } else { 3.5 }, ink);
                }
                let v = ui.visuals();
                let p = ui.painter();
                for c in &cards {
                    let key = c.id.strip_prefix('@').unwrap_or(&c.id);
                    let hot = self.selected.as_deref() == Some(key) || self.marked.contains(key);
                    let r = c.paint;
                    p.rect(
                        r,
                        v.window_corner_radius,
                        v.window_fill,
                        if hot {
                            Stroke::new(1.8, focus)
                        } else {
                            v.window_stroke
                        },
                        StrokeKind::Inside,
                    );
                    let inner = r.shrink2(vec2(12., 4.));
                    p.rect_filled(
                        inner.with_max_y(inner.top() + 3.),
                        1.,
                        if c.folded { focus } else { tint },
                    );
                    let text = p.with_clip_rect(inner);
                    for (y, label, style, ink) in [
                        (21., &c.title, TextStyle::Body, v.text_color()),
                        (41., &c.detail, TextStyle::Small, weak),
                    ] {
                        text.text(
                            pos2(inner.left(), r.top() + y),
                            Align2::LEFT_CENTER,
                            label,
                            style.resolve(ui.style()),
                            ink,
                        );
                    }
                    if c.folded {
                        continue;
                    }
                    if c.id != INPUT {
                        let legal = source.is_some_and(|from| draft::can_connect(g, from, &c.id));
                        let at = r.left_center();
                        if legal {
                            p.circle_stroke(at, 9., (1., focus));
                        }
                        p.circle(
                            at,
                            5.,
                            if legal && over.as_ref() == Some(&c.id) {
                                focus
                            } else {
                                v.extreme_bg_color
                            },
                            (1.8, if legal { focus } else { weak }),
                        );
                    }
                    if c.id != OUTPUT {
                        let at = r.right_center();
                        p.circle(at, 6., v.extreme_bg_color, (1.6, tint));
                        p.add(Shape::convex_polygon(
                            vec![at + vec2(-2., -3.), at + vec2(3., 0.), at + vec2(-2., 3.)],
                            tint,
                            Stroke::NONE,
                        ));
                    }
                }
            });
        if let Some((from, to)) = join
            && draft.connect(snapshot, &from, &to)
        {
            self.armed = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_changes_only_visible_endpoints_and_disabled_motion_settles_immediately() {
        let mut graph = Network {
            id: "rack".into(),
            source: "keys".into(),
            target: None,
            nodes: vec![],
            edges: vec![],
            groups: vec![],
        };
        for id in ["a", "b"] {
            graph.nodes.push(Node {
                id: id.into(),
                name: id.into(),
                kind: Kind::Split,
                device: None,
            });
        }
        graph.groups.push(velto_protocol::network::Group {
            id: "pair".into(),
            name: "Pair".into(),
            nodes: vec!["a".into(), "b".into()],
        });
        let expanded = layout(&graph, &HashSet::new());
        assert_eq!(expanded.0.len(), 4);
        let folded = layout(&graph, &HashSet::from(["pair".into()]));
        assert_eq!(folded.0.len(), 3);
        assert_eq!(folded.1["a"], folded.1["b"]);
        let start = expanded.0[0].1;
        let target = folded.0[0].1;
        let mut motion = Motion::still(start);
        let at = motion.show(target, 1., true);
        assert_ne!(at, start);
        assert_ne!(at, target);
        assert_eq!(motion.show(target, 1.01, false), target);
        assert_eq!(motion.show(target, 1.02, true), target);
        assert_eq!(layout(&graph, &HashSet::new()), expanded);
    }
}

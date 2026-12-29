//! Dock tree independent of the native windows. A panel can occur in exactly one place.
use crate::{
    custom_panels::Library,
    theme::{Appearance, Component, TextRole, Theme},
    tr,
    widgets::{self, Control, Icon},
};
use egui::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum Panel {
    Transport,
    Arrangement,
    Inspector,
    Browser,
    Piano,
    Mixer,
    Steps,
    Source,
    Api,
    Curves,
    Resources,
    Custom(u64),
}
use self::Panel::*;
impl Panel {
    pub const ALL: [Self; 11] = [
        Transport,
        Arrangement,
        Inspector,
        Browser,
        Piano,
        Mixer,
        Steps,
        Source,
        Api,
        Curves,
        Resources,
    ];
    pub fn id(self) -> String {
        match self {
            Custom(id) => format!("custom.{id}"),
            _ => format!("{self:?}").to_ascii_lowercase(),
        }
    }
    pub fn title(self, zh: bool, library: &Library) -> String {
        let name = match self {
            Transport => "Transport",
            Arrangement => "Arrangement",
            Inspector => "Inspector",
            Browser => "Browser",
            Piano => "Piano roll",
            Mixer => "Mixer",
            Steps => "Steps",
            Source => "Source",
            Api => "Actions",
            Curves => "Curves",
            Resources => "Resource Manager",
            Custom(id) => return library.title(id, zh),
        };
        tr(zh, name)
    }
    pub fn viewport(self) -> ViewportId {
        ViewportId::from_hash_of(("studio", self))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
    Center,
    /// Insertion index in the destination group after removing the dragged panel.
    Tab(usize),
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Group {
        tabs: Vec<Panel>,
        active: Panel,
    },
    Split {
        vertical: bool,
        ratio: f32,
        first: Box<Self>,
        second: Box<Self>,
    },
}
impl Node {
    fn tabs(tabs: &[Panel]) -> Self {
        Self::Group {
            tabs: tabs.to_vec(),
            active: tabs[0],
        }
    }
    fn split(vertical: bool, ratio: f32, a: Self, b: Self) -> Self {
        Self::Split {
            vertical,
            ratio,
            first: Box::new(a),
            second: Box::new(b),
        }
    }
    fn valid(&self, seen: &mut HashSet<Panel>) -> bool {
        match self {
            Self::Group { tabs, active } => {
                tabs.contains(active) && tabs.iter().all(|p| seen.insert(*p))
            }
            Self::Split {
                ratio,
                first,
                second,
                ..
            } => (0.01..=0.99).contains(ratio) && first.valid(seen) && second.valid(seen),
        }
    }
    fn containing(&mut self, p: Panel) -> Option<&mut Self> {
        match self {
            Self::Group { tabs, .. } if !tabs.contains(&p) => None,
            Self::Group { .. } => Some(self),
            Self::Split { first, second, .. } => {
                first.containing(p).or_else(|| second.containing(p))
            }
        }
    }
    fn contains(&self, p: Panel) -> bool {
        match self {
            Self::Group { tabs, .. } => tabs.contains(&p),
            Self::Split { first, second, .. } => first.contains(p) || second.contains(p),
        }
    }
    fn remove(&mut self, p: Panel) -> bool {
        match self {
            Self::Group { tabs, active } => {
                tabs.retain(|i| *i != p);
                if tabs.is_empty() {
                    return true;
                }
                if p == *active {
                    *active = tabs[0]
                }
            }
            Self::Split { first, second, .. } => {
                if first.remove(p) {
                    *self = (**second).clone();
                } else if second.remove(p) {
                    *self = (**first).clone();
                }
            }
        }
        false
    }
    fn paint(&mut self, ui: &mut Ui, rect: Rect, id: Id, state: &mut Render) {
        if !rect.is_positive() {
            return;
        }
        let t = state.theme;
        let zh = state.zh;
        match self {
            Self::Split {
                vertical,
                ratio,
                first,
                second,
            } => {
                let span = if *vertical {
                    rect.height()
                } else {
                    rect.width()
                };
                let min = if *vertical {
                    if matches!(first.as_ref(),Self::Group{tabs,..} if tabs==&[Transport]) {
                        44.
                    } else {
                        76.
                    }
                } else {
                    150.
                };
                let low = (min / span).min(0.45);
                let high = 1. - (if *vertical { 95. } else { 155. } / span).min(0.45);
                let mut pos = span * ratio.clamp(low, high);
                if matches!(first.as_ref(),Self::Group{tabs,..} if tabs==&[Transport])
                    && *vertical
                    && *ratio <= 0.065
                {
                    pos = 44_f32.min(span / 2.);
                }
                let mut a = rect;
                let mut b = rect;
                let mut divider = rect;
                let cursor = if *vertical {
                    a.max.y = rect.top() + pos - 2.;
                    b.min.y = a.max.y + 4.;
                    divider.min.y = a.bottom();
                    divider.max.y = b.top();
                    CursorIcon::ResizeVertical
                } else {
                    a.max.x = rect.left() + pos - 2.;
                    b.min.x = a.max.x + 4.;
                    divider.min.x = a.right();
                    divider.max.x = b.left();
                    CursorIcon::ResizeHorizontal
                };
                let r = ui
                    .interact(divider, id, Sense::drag())
                    .on_hover_and_drag_cursor(cursor);
                if r.dragged()
                    && let Some(p) = r.interact_pointer_pos()
                {
                    let v = if *vertical {
                        p.y - rect.top()
                    } else {
                        p.x - rect.left()
                    };
                    *ratio = (v / span).clamp(low, high);
                }
                ui.painter().rect_filled(
                    divider,
                    0,
                    if r.hovered() || r.dragged() {
                        t.accent
                    } else {
                        t.line
                    },
                );
                first.paint(ui, a, id.with(0), state);
                second.paint(ui, b, id.with(1), state);
            }
            Self::Group { tabs, active } => {
                let t = &state.theme.for_panel(*active);
                let slim = tabs == &[Transport];
                let mut header = rect;
                let mut body = rect;
                if slim {
                    header.max.x = (rect.left() + 20.).min(rect.right());
                    body.min.x = header.right();
                } else {
                    header.max.y = (rect.top()
                        + (t.font_id(TextRole::Parameter).size + 14.).max(30.))
                    .min(rect.bottom());
                    body.min.y = header.bottom();
                }
                let mut bar = child(
                    ui,
                    header,
                    id.with("tabs"),
                    Layout::left_to_right(Align::Center),
                );
                let tab = t.component(Component::Tabs);
                bar.painter().rect_filled(header, tab.radius, tab.fill);
                bar.painter()
                    .hline(header.x_range(), header.bottom() - 1., tab.stroke);
                bar.spacing_mut().item_spacing.x = 1.;
                if !slim {
                    bar.add_space(9.);
                }
                let mut tab_rects = Vec::with_capacity(tabs.len());
                let mut tab_strip = |ui: &mut Ui, width: f32| {
                    let gap = ui.spacing().item_spacing.x;
                    let items: Vec<_> = tabs
                        .iter()
                        .map(|&p| {
                            let text = p.title(zh, state.library);
                            let size = if slim {
                                header.size()
                            } else {
                                Control::new(t, &text).size(ui)
                            };
                            (p, text, size)
                        })
                        .collect();
                    // Keep natural widths when they fit. Very crowded groups still scroll.
                    let needed = items.iter().map(|(_, _, size)| size.x + gap).sum::<f32>() - gap;
                    let max_width = if needed > width {
                        ((width + gap) / items.len() as f32 - gap)
                            .max(3. * t.font_id(TextRole::Parameter).size)
                    } else {
                        f32::INFINITY
                    };
                    for (index, (p, text, mut size)) in items.into_iter().enumerate() {
                        let control = Control::new(t, &text).tab(p == *active);
                        let r = if slim {
                            widgets::hint(
                                control
                                    .icon(Icon::Grip)
                                    .at(ui, id.with(p), header.shrink(1.)),
                                text,
                            )
                        } else {
                            size.x = size.x.min(max_width);
                            let (_, rect) = ui.allocate_space(size);
                            control.at(ui, id.with(p), rect)
                        };
                        tab_rects.push((p, r.rect));
                        if r.clicked() {
                            *active = p;
                        }
                        if r.hovered() || r.clicked() {
                            state.tab = Some((p, r.clone()));
                        }
                        if dragging_tab(&r) {
                            state.drag = Some(p);
                        }
                        if r.double_clicked() {
                            state.op = Some(Op::Detach(p));
                        }
                        r.context_menu(|ui| {
                            if tabs.len() > 1 {
                                if let Some(op) = tab_order_menu(ui, zh, tabs, index) {
                                    state.op = Some(op);
                                    ui.close();
                                }
                                ui.separator();
                            }
                            if !slim
                                && ui
                                    .button(tr(
                                        zh,
                                        if state.maximized {
                                            "Restore panel"
                                        } else {
                                            "Maximize panel"
                                        },
                                    ))
                                    .clicked()
                            {
                                state.op = Some(Op::Maximize(p));
                                ui.close();
                            }
                            if ui.button(tr(zh, "Detach")).clicked() {
                                state.op = Some(Op::Detach(p));
                                ui.close();
                            }
                            if ui.button(tr(zh, "Hide")).clicked() {
                                state.op = Some(Op::Hide(p));
                                ui.close();
                            }
                        });
                    }
                };
                let strip = if slim {
                    tab_strip(&mut bar, header.width());
                    header
                } else {
                    let hide_label = tr(zh, "Hide");
                    let detach_label = tr(zh, "Detach");
                    let close = Control::new(t, &hide_label).icon(Icon::Close).quiet();
                    let detach = Control::new(t, &detach_label).icon(Icon::Detach).quiet();
                    let width =
                        (bar.available_width() - close.size(&bar).x - detach.size(&bar).x - 3.)
                            .max(1.);
                    let strip = bar
                        .allocate_ui(vec2(width, header.height()), |ui| {
                            widgets::scroll(id, true)
                                .scroll_bar_visibility(
                                    scroll_area::ScrollBarVisibility::AlwaysHidden,
                                )
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| tab_strip(ui, width));
                                })
                                .inner_rect
                        })
                        .inner;
                    bar.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::hint(ui.add(close), tr(zh, "Hide")).clicked() {
                            state.op = Some(Op::Hide(*active));
                        }
                        if widgets::hint(ui.add(detach), tr(zh, "Detach")).clicked() {
                            state.op = Some(Op::Detach(*active));
                        }
                    });
                    strip
                };
                state.jobs.push((*active, body));
                state.zones.push(DropZone {
                    header,
                    strip,
                    body,
                    tabs: tab_rects,
                });
            }
        }
    }
}

// egui stops dragging on cancellation too. Only a button release commits the drop.
pub fn dragging_tab(response: &Response) -> bool {
    response.dragged_by(PointerButton::Primary) || response.drag_stopped_by(PointerButton::Primary)
}

fn tab_order_menu(ui: &mut Ui, zh: bool, tabs: &[Panel], index: usize) -> Option<Op> {
    let last = tabs.len() - 1;
    for (label, to) in [
        ("Move left", index.saturating_sub(1)),
        ("Move right", (index + 1).min(last)),
        ("Move to first", 0),
        ("Move to last", last),
    ] {
        if ui
            .add_enabled(to != index, Button::new(tr(zh, label)))
            .clicked()
        {
            return Some(Op::Move(tabs[index], Some(tabs[to]), Side::Tab(to)));
        }
    }
    None
}

pub fn child(ui: &mut Ui, r: Rect, id: Id, layout: Layout) -> Ui {
    let mut c = ui.new_child(UiBuilder::new().id_salt(id).max_rect(r).layout(layout));
    c.set_clip_rect(ui.clip_rect().intersect(r));
    c
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Detached {
    pub panel: Panel,
    pub pinned: bool,
    pub size: Vec2,
    pub pos: Option<Pos2>,
    // Effective pixels per point when the outer position was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_scale: Option<f32>,
    #[serde(default)]
    pub previous_tab: Option<Panel>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    #[serde(default)]
    pub disabled: Vec<Panel>,
    #[serde(default)]
    pub maximized: Option<Panel>,
    pub root: Option<Node>,
    pub windows: Vec<Detached>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden_windows: Vec<Detached>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self::preset(Piano)
    }
}
pub enum Op {
    Move(Panel, Option<Panel>, Side),
    Hide(Panel),
    Detach(Panel),
    Show(Panel),
    Maximize(Panel),
    Return(Panel),
}
struct Render<'a> {
    library: &'a Library,
    theme: &'a Appearance,
    maximized: bool,
    zh: bool,
    jobs: Vec<(Panel, Rect)>,
    zones: Vec<DropZone>,
    op: Option<Op>,
    drag: Option<Panel>,
    tab: Option<(Panel, Response)>,
}
#[derive(Default)]
pub struct Interaction {
    pub drag: Option<Panel>,
    zones: Vec<DropZone>,
    pub op: Option<Op>,
    pub tab: Option<(Panel, Response)>,
}
impl Workspace {
    pub fn preset(focus: Panel) -> Self {
        let lower = Node::Group {
            tabs: vec![Piano, Mixer, Steps, Source, Api, Curves],
            active: focus,
        };
        let center = Node::split(
            true,
            match focus {
                Mixer => 0.32,
                Source | Api => 0.28,
                _ => 0.56,
            },
            Node::tabs(&[Arrangement]),
            lower,
        );
        let center = Node::split(false, 0.175, Node::tabs(&[Inspector, Browser]), center);
        Self {
            disabled: vec![],
            maximized: None,
            root: Some(Node::split(true, 0.05, Node::tabs(&[Transport]), center)),
            windows: vec![],
            hidden_windows: vec![],
        }
    }
    pub fn valid(&self, library: &Library) -> bool {
        let mut seen = HashSet::new();
        self.root.as_ref().is_none_or(|n| n.valid(&mut seen))
            && self.windows.iter().chain(&self.hidden_windows).all(|w| {
                seen.insert(w.panel)
                    && w.size.is_finite()
                    && w.size.x > 0.
                    && w.size.y > 0.
                    && w.pos.is_none_or(|p| p.is_finite())
                    && w.previous_tab.is_none_or(|p| library.contains(p))
            })
            && self.disabled.iter().all(|p| seen.insert(*p))
            && seen.iter().all(|p| library.contains(*p))
            && self
                .maximized
                .is_none_or(|p| self.root.as_ref().is_some_and(|n| n.contains(p)))
    }
    pub fn visible(&self, p: Panel) -> bool {
        self.root.as_ref().is_some_and(|n| n.contains(p))
            || self.windows.iter().any(|w| w.panel == p)
    }
    pub fn forget(&mut self, p: Panel) {
        if self.visible(p) {
            self.apply(Op::Hide(p));
        }
        self.disabled.retain(|other| *other != p);
        self.hidden_windows.retain(|w| w.panel != p);
        for w in self.windows.iter_mut().chain(&mut self.hidden_windows) {
            if w.previous_tab == Some(p) {
                w.previous_tab = None;
            }
        }
    }
    pub fn active(&mut self, p: Panel) -> bool {
        matches!(self.root.as_mut().and_then(|n|n.containing(p)),Some(Node::Group{active,..}) if *active==p)
            || self.windows.iter().any(|w| w.panel == p)
    }
    /// A background tab or a pane covered by another maximized group needs showing.
    pub fn toggle(&mut self, p: Panel) -> bool {
        if self.disabled.contains(&p) {
            return false;
        }
        if let Some(i) = self.windows.iter().position(|w| w.panel == p) {
            self.hidden_windows.push(self.windows.remove(i));
            return false;
        }
        let showing = if let Some(maximized) = self.maximized {
            matches!(self.root.as_mut().and_then(|n| n.containing(maximized)),
                Some(Node::Group { active, .. }) if *active == p)
        } else {
            self.active(p)
        };
        self.apply(if showing { Op::Hide(p) } else { Op::Show(p) });
        !showing
    }
    pub fn apply(&mut self, action: Op) {
        let panel = match action {
            Op::Move(p, _, _)
            | Op::Hide(p)
            | Op::Detach(p)
            | Op::Show(p)
            | Op::Return(p)
            | Op::Maximize(p) => p,
        };
        if self.disabled.contains(&panel) {
            return;
        }
        if let Some(i) = self.hidden_windows.iter().position(|w| w.panel == panel) {
            let window = self.hidden_windows.remove(i);
            if matches!(action, Op::Show(_) | Op::Detach(_)) {
                self.windows.push(window);
                return;
            }
        }
        if let Op::Maximize(p) = action {
            if let Some(Node::Group { active, .. }) =
                self.root.as_mut().and_then(|n| n.containing(p))
            {
                *active = p;
                self.maximized = if self.maximized.is_some() {
                    None
                } else {
                    Some(p)
                };
            }
            return;
        }
        if let Op::Move(_, target, Side::Tab(_)) = action {
            // A tab drop always names a surviving member of the destination group.
            let Some(anchor) = target else { return };
            if !self.root.as_ref().is_some_and(|root| root.contains(anchor)) {
                return;
            }
        } else {
            self.maximized = None;
        }
        if matches!(action, Op::Detach(_)) && self.windows.iter().any(|w| w.panel == panel) {
            return;
        }
        if let Op::Return(p) = action {
            let previous = self
                .windows
                .iter()
                .find(|w| w.panel == p)
                .and_then(|w| w.previous_tab);
            let (target, side) = if let Some(id) = previous
                && self
                    .root
                    .as_mut()
                    .is_some_and(|n| n.containing(id).is_some())
            {
                (Some(id), Side::Center)
            } else {
                (
                    None,
                    match p {
                        Transport | Arrangement => Side::Above,
                        Inspector | Browser => Side::Left,
                        _ => Side::Below,
                    },
                )
            };
            self.apply(Op::Move(p, target, side));
            return;
        }
        let previous_tab = self
            .root
            .as_mut()
            .and_then(|n| n.containing(panel))
            .and_then(|n| {
                if let Node::Group { tabs, .. } = n {
                    tabs.iter().copied().find(|v| *v != panel)
                } else {
                    None
                }
            });
        if let Op::Show(_) = action {
            if let Some(Node::Group { active, .. }) =
                self.root.as_mut().and_then(|n| n.containing(panel))
            {
                *active = panel;
                return;
            }
            if self.windows.iter().any(|w| w.panel == panel) {
                return;
            }
        }
        if let Op::Move(_, Some(target), _) = action
            && target == panel
        {
            return;
        }
        if self.root.as_mut().is_some_and(|n| n.remove(panel)) {
            self.root = None;
        }
        self.windows.retain(|w| w.panel != panel);
        match action {
            Op::Hide(_) => return,
            Op::Detach(_) => {
                let size = match panel {
                    Transport => vec2(980., 96.),
                    Inspector | Browser => vec2(300., 600.),
                    Custom(_) => vec2(420., 240.),
                    _ => vec2(860., 440.),
                };
                self.windows.push(Detached {
                    panel,
                    pinned: false,
                    size,
                    pos: None,
                    position_scale: None,
                    previous_tab,
                });
                return;
            }
            _ => {}
        }
        let (target, side) = match action {
            Op::Move(_, t, s) => (t, s),
            _ => match panel {
                Transport => (None, Side::Above),
                Inspector | Browser => (None, Side::Left),
                _ => (Some(Piano), Side::Center),
            },
        };
        let Some(root) = self.root.as_mut() else {
            self.root = Some(Node::tabs(&[panel]));
            return;
        };
        let dest = if let Some(p) = target
            && let Some(n) = root.containing(p)
        {
            n
        } else {
            root
        };
        if matches!(side, Side::Center | Side::Tab(_))
            && let Node::Group { tabs, active } = dest
        {
            let index = match side {
                Side::Tab(index) => index.min(tabs.len()),
                _ => tabs.len(),
            };
            tabs.insert(index, panel);
            *active = panel;
        } else {
            let new = Node::tabs(&[panel]);
            let old = dest.clone();
            let vertical = !matches!(side, Side::Left | Side::Right);
            *dest = if matches!(side, Side::Left | Side::Above) {
                Node::split(
                    vertical,
                    if panel == Transport { 0.05 } else { 0.28 },
                    new,
                    old,
                )
            } else {
                Node::split(vertical, 0.62, old, new)
            };
        }
    }
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        theme: &Appearance,
        zh: bool,
        library: &Library,
        state: &mut Interaction,
    ) -> Vec<(Panel, Rect)> {
        let mut render = Render {
            library,
            theme,
            maximized: self.maximized.is_some(),
            zh,
            jobs: vec![],
            zones: vec![],
            op: None,
            drag: None,
            tab: None,
        };
        if let Some(root) = &mut self.root {
            if let Some(p) = self.maximized
                && let Some(group) = root.containing(p)
            {
                group.paint(ui, rect, Id::new("maximized"), &mut render);
            } else {
                self.maximized = None;
                root.paint(ui, rect, Id::new("root"), &mut render);
            }
        } else {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                tr(zh, "Open a panel from View"),
                FontId::proportional(15.),
                theme.muted,
            );
        }
        if let Some(op) = render.op {
            state.op = Some(op);
        }
        state.drag = render.drag;
        state.tab = render.tab;
        state.zones = render.zones;
        render.jobs
    }
}

struct DropZone {
    header: Rect,
    strip: Rect,
    body: Rect,
    tabs: Vec<(Panel, Rect)>,
}

impl DropZone {
    fn target(&self, panel: Panel, pos: Pos2) -> Option<(Panel, Side, Rect)> {
        if !self.header.contains(pos) && !self.body.contains(pos) {
            return None;
        }
        let &(anchor, _) = self.tabs.iter().find(|(p, _)| *p != panel)?;
        if self.header.contains(pos) {
            // Use the actual scrolled tab positions for both the line and the drop.
            let x = pos.x.clamp(self.strip.left(), self.strip.right());
            let slot = self.tabs.partition_point(|(_, r)| r.center().x <= x);
            let edge = self
                .tabs
                .get(slot)
                .map_or_else(|| self.tabs.last().unwrap().1.right(), |(_, r)| r.left());
            let index = self.tabs[..slot]
                .iter()
                .filter(|(p, _)| *p != panel)
                .count();
            let mut line = self.header.shrink2(vec2(0., 2.));
            let x = edge.clamp(self.strip.left(), self.strip.right());
            line.min.x = x - 1.5;
            line.max.x = x + 1.5;
            return Some((anchor, Side::Tab(index), line));
        }

        let mut rect = self.body;
        let offset = pos - rect.min;
        let side = if offset.x < rect.width() * 0.24 {
            rect.max.x = rect.left() + rect.width() * 0.28;
            Side::Left
        } else if offset.x > rect.width() * 0.76 {
            rect.min.x = rect.right() - rect.width() * 0.38;
            Side::Right
        } else if offset.y < rect.height() * 0.24 {
            rect.max.y = rect.top() + rect.height() * 0.28;
            Side::Above
        } else if offset.y > rect.height() * 0.76 {
            rect.min.y = rect.bottom() - rect.height() * 0.38;
            Side::Below
        } else {
            Side::Center
        };
        Some((anchor, side, rect))
    }
}

impl Interaction {
    pub fn overlay(&mut self, ui: &Ui, t: &Theme) {
        let Some(panel) = self.drag else { return };
        let (pos, released) =
            ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_released()));
        self.drop_at(ui, t, panel, pos, released, true);
        if released {
            self.drag = None;
        }
    }
    pub fn drop_at(
        &mut self,
        ui: &Ui,
        t: &Theme,
        panel: Panel,
        pos: Option<Pos2>,
        released: bool,
        detach: bool,
    ) {
        let Some(pos) = pos.filter(|p| p.is_finite()) else {
            return;
        };
        if !ui.ctx().viewport_rect().contains(pos) {
            if released && detach {
                self.op = Some(Op::Detach(panel));
            }
            return;
        }
        if let Some((target, side, rect)) =
            self.zones.iter().find_map(|zone| zone.target(panel, pos))
        {
            let color = if matches!(side, Side::Tab(_)) {
                t.accent
            } else {
                t.accent.gamma_multiply(0.27)
            };
            ui.ctx()
                .layer_painter(LayerId::new(Order::Tooltip, Id::new("dock")))
                .rect_filled(rect, 2, color);
            if released {
                self.op = Some(Op::Move(panel, Some(target), side));
            }
        } else if released && !detach && self.zones.is_empty() {
            self.op = Some(Op::Move(panel, None, Side::Center));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Dock {
        ctx: Context,
        workspace: Workspace,
        interaction: Interaction,
        library: Library,
    }

    impl Dock {
        fn frame(&mut self, events: Vec<Event>) -> FullOutput {
            let theme = Appearance::default();
            let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1320., 840.));
            let mut output = self.ctx.run_ui(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..Default::default()
                },
                |ui| {
                    self.workspace.draw(
                        ui,
                        viewport.shrink2(vec2(0., 30.)),
                        &theme,
                        false,
                        &self.library,
                        &mut self.interaction,
                    );
                    self.interaction.overlay(ui, &theme);
                    crate::cursor::finish(ui.ctx(), &theme.cursor);
                    if let Some(op) = self.interaction.op.take() {
                        self.workspace.apply(op);
                    }
                },
            );
            output.textures_delta.clear();
            assert!(self.workspace.valid(&self.library));
            output
        }

        fn group(&self, panel: Panel) -> &DropZone {
            self.interaction
                .zones
                .iter()
                .find(|zone| zone.tabs.iter().any(|(p, _)| *p == panel))
                .unwrap()
        }

        fn tab(&self, panel: Panel) -> Rect {
            self.group(panel)
                .tabs
                .iter()
                .find(|(p, _)| *p == panel)
                .unwrap()
                .1
        }

        fn order(&self, panel: Panel) -> Vec<Panel> {
            self.group(panel).tabs.iter().map(|(p, _)| *p).collect()
        }

        fn pointer(&mut self, pos: Pos2, button: PointerButton, pressed: bool) {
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

        fn drag(&mut self, panel: Panel, end: Pos2) {
            self.pointer(self.tab(panel).center(), PointerButton::Primary, true);
            self.frame(vec![Event::PointerMoved(end)]);
            assert_eq!(self.interaction.drag, Some(panel));
            self.pointer(end, PointerButton::Primary, false);
            self.frame(vec![]);
        }
    }

    #[test]
    fn cursor_follows_curves_tab_gaps_and_dock_drag() {
        let mut dock = Dock::default();
        dock.frame(vec![]);
        let tab = dock.tab(Curves).center();
        let gap = dock.group(Curves).strip.right_center() - vec2(4., 0.);
        let divider = dock.group(Arrangement).body.center_bottom() + vec2(0., 2.);
        for (pos, icon, custom) in [
            (divider, CursorIcon::ResizeVertical, false),
            (gap, CursorIcon::Default, true),
            (tab, CursorIcon::Grab, true),
        ] {
            let out = dock.frame(vec![Event::PointerMoved(pos)]).platform_output;
            assert_eq!(out.cursor_icon, icon, "At {pos:?}");
            assert_eq!(out.cursor_image.is_some(), custom, "At {pos:?}");
        }
        dock.pointer(tab, PointerButton::Primary, true);
        let body = dock.group(Arrangement).body.center();
        let out = dock.frame(vec![Event::PointerMoved(body)]).platform_output;
        assert_eq!(out.cursor_icon, CursorIcon::Grabbing);
        assert!(out.cursor_image.is_some());
        let out = dock
            .frame(vec![Event::PointerButton {
                pos: body,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }])
            .platform_output;
        assert_eq!(out.cursor_icon, CursorIcon::Default);
        assert!(out.cursor_image.is_some());
    }

    #[test]
    fn dragging_a_tab_splits_then_merges_a_group() {
        let mut dock = Dock::default();
        dock.frame(vec![]);
        let arrange = dock.group(Arrangement).body;
        dock.drag(Piano, arrange.right_center() - vec2(12., 0.));
        assert_eq!(dock.order(Piano), [Piano]);
        assert!(dock.group(Piano).body.left() > arrange.center().x);
        dock.drag(Piano, dock.group(Mixer).body.center());
        assert!(dock.order(Mixer).contains(&Piano));
    }

    #[test]
    fn steps_drops_before_mixer_without_splitting_and_moves_right_by_one_slot() {
        let mut dock = Dock::default();
        *dock
            .workspace
            .root
            .as_mut()
            .unwrap()
            .containing(Mixer)
            .unwrap() = Node::tabs(&[Mixer, Source, Api, Curves, Piano, Steps]);
        dock.frame(vec![]);
        let groups = dock.interaction.zones.len();
        let mixer = dock.tab(Mixer);
        let before = mixer.left_center() + vec2(2., 0.);
        let (_, side, marker) = dock.group(Mixer).target(Steps, before).unwrap();
        assert_eq!(side, Side::Tab(0));
        assert_eq!(marker.center().x, mixer.left());
        assert!(marker.width() < 4. && marker.height() > 15.);
        dock.drag(Steps, before);
        assert_eq!(
            dock.order(Mixer),
            [Steps, Mixer, Source, Api, Curves, Piano]
        );
        assert_eq!(dock.interaction.zones.len(), groups);
        assert!(dock.workspace.windows.is_empty() && dock.workspace.active(Steps));
        dock.drag(Steps, dock.tab(Mixer).right_center() - vec2(2., 0.));
        assert_eq!(
            dock.order(Mixer),
            [Mixer, Steps, Source, Api, Curves, Piano]
        );
        dock.drag(Steps, dock.group(Mixer).strip.right_center());
        assert_eq!(
            dock.order(Mixer),
            [Mixer, Source, Api, Curves, Piano, Steps]
        );
    }

    #[test]
    fn tab_menu_moves_the_clicked_tab_and_keeps_the_group_maximized() {
        for (label, index) in [
            ("Move left", 1),
            ("Move right", 3),
            ("Move to first", 0),
            ("Move to last", 5),
        ] {
            let mut dock = Dock::default();
            dock.workspace.apply(Op::Maximize(Piano));
            dock.frame(vec![]);
            let tab = dock.tab(Steps).center();
            dock.pointer(tab, PointerButton::Secondary, true);
            dock.pointer(tab, PointerButton::Secondary, false);
            dock.frame(vec![]);
            let menu = dock.frame(vec![]);
            let item = menu
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos + text.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
                .expect(label);
            dock.pointer(item, PointerButton::Primary, true);
            dock.pointer(item, PointerButton::Primary, false);
            dock.frame(vec![]);
            assert_eq!(dock.order(Piano)[index], Steps, "{label}");
            assert!(dock.workspace.active(Steps));
            assert_eq!(dock.workspace.maximized, Some(Piano));
        }
    }

    #[test]
    fn custom_tabs_cross_groups_and_redock_at_the_requested_slot() {
        let mut dock = Dock::default();
        dock.library = serde_json::from_value(serde_json::json!({
            "last_id":1,"items":{"1":{"name":"Custom","columns":2,"base":null,
                "last_control":0,"controls":[]}}
        }))
        .unwrap();
        let custom = Custom(1);
        dock.workspace.apply(Op::Show(custom));
        dock.frame(vec![]);
        dock.drag(custom, dock.tab(Browser).left_center() + vec2(2., 0.));
        assert_eq!(dock.order(Browser), [Inspector, custom, Browser]);
        assert!(!dock.order(Piano).contains(&custom));
        dock.drag(custom, pos2(-15., 400.));
        assert_eq!(dock.workspace.windows[0].panel, custom);
        let pos = dock.tab(Mixer).right_center() - vec2(2., 0.);
        let _ = dock.ctx.run_ui(RawInput::default(), |ui| {
            dock.interaction
                .drop_at(ui, &Theme::default(), custom, Some(pos), true, false);
        });
        dock.workspace.apply(dock.interaction.op.take().unwrap());
        assert!(dock.workspace.windows.is_empty() && dock.workspace.active(custom));
        dock.workspace =
            serde_json::from_value(serde_json::to_value(&dock.workspace).unwrap()).unwrap();
        dock.frame(vec![]);
        assert_eq!(
            dock.order(custom),
            [Piano, Mixer, custom, Steps, Source, Api, Curves]
        );
    }

    #[test]
    fn escape_and_non_docking_areas_inside_the_window_cancel_a_drag() {
        let mut dock = Dock::default();
        dock.frame(vec![]);
        let original = dock.workspace.clone();
        let divider = dock.group(Arrangement).body.center_bottom() + vec2(0., 2.);
        for point in [divider, pos2(15., 15.), pos2(100., 830.)] {
            dock.drag(Steps, point);
            assert!(dock.workspace == original);
        }
        let end = dock.tab(Mixer).left_center();
        dock.pointer(dock.tab(Steps).center(), PointerButton::Primary, true);
        dock.frame(vec![Event::PointerMoved(end)]);
        assert_eq!(dock.interaction.drag, Some(Steps));
        let cancelled = dock.frame(vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(dock.interaction.drag.is_none());
        assert_ne!(cancelled.platform_output.cursor_icon, CursorIcon::Grabbing);
        dock.pointer(end, PointerButton::Primary, false);
        assert!(dock.workspace == original);
    }

    #[test]
    fn every_panel_roundtrips_through_a_pinned_window() {
        let mut d = Workspace::default();
        for p in Panel::ALL {
            d.apply(Op::Detach(p));
            d.windows[0].pinned = true;
            let json = serde_json::to_string(&d).unwrap();
            d = serde_json::from_str(&json).unwrap();
            assert!(d.windows[0].pinned && d.valid(&Library::default()));
            d.apply(Op::Move(p, None, Side::Left));
            assert!(d.windows.is_empty() && d.valid(&Library::default()) && d.active(p));
        }
    }
    #[test]
    fn returning_to_previous_group_restores_layout() {
        let mut d = Workspace::default();
        d.apply(Op::Detach(Mixer));
        assert!(d.root.as_mut().unwrap().containing(Mixer).is_none());
        d.apply(Op::Return(Mixer));
        assert!(d.active(Mixer));
        assert!(matches!(
            d.root.as_mut().unwrap().containing(Piano),
            Some(Node::Group { active: Mixer, .. })
        ));
        d.apply(Op::Maximize(Mixer));
        assert_eq!(d.maximized, Some(Mixer));
        d.apply(Op::Maximize(Mixer));
        assert!(d.maximized.is_none());
        assert!(d.valid(&Library::default()));
    }
    #[test]
    fn splits_collapse_and_hidden_panels_reopen() {
        let mut d = Workspace::default();
        for p in Panel::ALL {
            d.apply(Op::Hide(p));
        }
        assert!(d.root.is_none());
        for p in Panel::ALL {
            d.apply(Op::Show(p));
            assert!(d.valid(&Library::default()));
        }
    }
}

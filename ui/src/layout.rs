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
use std::num::NonZeroU64 as NodeId;

mod preview;
#[cfg(test)]
mod preview_tests;
mod return_tabs;
mod session_view;
use preview::{Motion, Preview, tab_id};
use return_tabs::{SplitOrigin, TabOrigin};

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
    SessionView,
    Score,
    Custom(u64),
}
use self::Panel::*;
impl Panel {
    pub const ALL: [Self; 13] = [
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
        SessionView,
        Score,
    ];
    pub fn id(self) -> String {
        match self {
            Custom(id) => format!("custom.{id}"),
            SessionView => "session_view".into(),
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
            SessionView => "Session View",
            Score => "Score",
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<NodeId>,
        tabs: Vec<Panel>,
        active: Panel,
    },
    Split {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<NodeId>,
        vertical: bool,
        ratio: f32,
        first: Box<Self>,
        second: Box<Self>,
    },
}
impl Node {
    fn tabs(tabs: &[Panel]) -> Self {
        Self::Group {
            id: None,
            tabs: tabs.to_vec(),
            active: tabs[0],
        }
    }
    fn split(vertical: bool, ratio: f32, a: Self, b: Self) -> Self {
        Self::Split {
            id: None,
            vertical,
            ratio,
            first: Box::new(a),
            second: Box::new(b),
        }
    }
    fn valid(&self, seen: &mut HashSet<Panel>, ids: &mut HashSet<NodeId>) -> bool {
        if self.id().is_some_and(|id| !ids.insert(id)) {
            return false;
        }
        match self {
            Self::Group { tabs, active, .. } => {
                tabs.contains(active) && tabs.iter().all(|p| seen.insert(*p))
            }
            Self::Split {
                ratio,
                first,
                second,
                ..
            } => (0.01..=0.99).contains(ratio) && first.valid(seen, ids) && second.valid(seen, ids),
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
            Self::Group { tabs, active, .. } => {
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
                ..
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
                let compact_bottom = *vertical
                    && matches!(second.as_ref(), Self::Group{tabs,..} if tabs==&[Transport]);
                let end_min = if compact_bottom {
                    44.
                } else if *vertical {
                    95.
                } else {
                    155.
                };
                let high = 1. - (end_min / span).min(0.45);
                let mut pos = span * ratio.clamp(low, high);
                if matches!(first.as_ref(),Self::Group{tabs,..} if tabs==&[Transport])
                    && *vertical
                    && *ratio <= 0.065
                {
                    pos = 44_f32.min(span / 2.);
                } else if compact_bottom && *ratio >= 0.935 {
                    pos = span - 44_f32.min(span / 2.);
                }
                let mut a = rect;
                let mut b = rect;
                let mut divider = rect;
                if *vertical {
                    a.max.y = rect.top() + pos - 2.;
                    b.min.y = a.max.y + 4.;
                    divider.min.y = a.bottom();
                    divider.max.y = b.top();
                } else {
                    a.max.x = rect.left() + pos - 2.;
                    b.min.x = a.max.x + 4.;
                    divider.min.x = a.right();
                    divider.max.x = b.left();
                }
                if state.motion.is_none() {
                    let r = ui.interact(divider, id, Sense::drag());
                    if *vertical {
                        crate::cursor::horizontal_divider(ui, &r);
                    } else {
                        crate::cursor::drag_control(ui, &r, crate::cursor::Kind::Stretch);
                    }
                    if r.dragged() && ui.input(widgets::pointer_cancelled) {
                        ui.ctx().stop_dragging();
                    } else if r.dragged()
                        && let Some(p) = r.interact_pointer_pos()
                    {
                        let v = if *vertical {
                            p.y - rect.top()
                        } else {
                            p.x - rect.left()
                        };
                        *ratio = (v / span).clamp(low, high);
                        state.tree_changed = true;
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
                }
                first.paint(ui, a, id.with(0), state);
                second.paint(ui, b, id.with(1), state);
            }
            Self::Group { tabs, active, .. } => {
                let t = &state.theme.for_panel(*active);
                let rect = if let Some(motion) = state.motion {
                    let current = motion.group(tabs, rect);
                    ui.painter().rect_filled(current, 0, t.bg);
                    current
                } else {
                    rect
                };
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
                // prepare() has finished reading the previous pass. Reuse storage by
                // draw order only, rebuilding all hit rectangles from this pass.
                let index = state.jobs.len();
                if index == state.zones.len() {
                    state.zones.push(DropZone {
                        header,
                        strip: header,
                        body,
                        tabs: Vec::new(),
                    });
                }
                let zone = &mut state.zones[index];
                zone.header = header;
                zone.body = body;
                zone.tabs.clear();
                zone.tabs.reserve(tabs.len());
                let mut tab_strip = |ui: &mut Ui, width: f32| {
                    let gap = ui.spacing().item_spacing.x;
                    let items = &mut *state.tab_items;
                    items.extend(tabs.iter().map(|&p| {
                        let text = p.title(zh, state.library);
                        let size = if slim {
                            header.size()
                        } else {
                            Control::new(t, &text).size(ui)
                        };
                        (p, text, size)
                    }));
                    // Keep natural widths when they fit. Very crowded groups still scroll.
                    let needed = items.iter().map(|(_, _, size)| size.x + gap).sum::<f32>() - gap;
                    let max_width = if needed > width {
                        ((width + gap) / items.len() as f32 - gap)
                            .max(3. * t.font_id(TextRole::Parameter).size)
                    } else {
                        f32::INFINITY
                    };
                    for (p, text, mut size) in items.drain(..) {
                        let control = Control::new(t, &text).tab(p == *active);
                        let r = if slim {
                            widgets::hint(
                                control
                                    .icon(Icon::Grip)
                                    .at(ui, tab_id(p), header.shrink(1.)),
                                text,
                            )
                        } else {
                            size.x = size.x.min(max_width);
                            let (_, rect) = ui.allocate_space(size);
                            let rect = state.motion.map_or(rect, |m| m.tab(p, header, rect));
                            control.at(ui, tab_id(p), rect)
                        };
                        zone.tabs.push((p, r.rect));
                        if r.clicked() {
                            *active = p;
                            state.tree_changed = true;
                        }
                        if r.hovered() || r.clicked() {
                            state.tab = Some((p, r.clone()));
                        }
                        if r.double_clicked() {
                            state.op = Some(Op::Detach(p));
                        }
                    }
                };
                let strip = if slim {
                    tab_strip(&mut bar, header.width());
                    header
                } else {
                    let close = Control::new(t, "").icon(Icon::Close).quiet();
                    let detach = Control::new(t, "").icon(Icon::Detach).quiet();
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
                        let hide_label = tr(zh, "Hide");
                        if widgets::hint(ui.add(close.name(&hide_label)), hide_label).clicked() {
                            state.op = Some(Op::Hide(*active));
                        }
                        let detach_label = tr(zh, "Detach");
                        if widgets::hint(ui.add(detach.name(&detach_label)), detach_label).clicked()
                        {
                            state.op = Some(Op::Detach(*active));
                        }
                    });
                    strip
                };
                zone.strip = strip;
                state.jobs.push((*active, body));
            }
        }
    }
}

// A captured pointer can leave its viewport while detaching or redocking.
// PointerGone by itself is therefore not a cancellation for tabs.
fn dock_cancelled(input: &InputState) -> bool {
    !input.focused
        || input.viewport().close_requested()
        || input.events.iter().any(|event| {
            matches!(
                event,
                Event::WindowFocused(false)
                    | Event::Touch {
                        phase: TouchPhase::Cancel,
                        ..
                    }
            )
        })
}

// egui stops dragging on cancellation too. Only a button release commits the drop.
pub fn dragging_tab(response: &Response) -> bool {
    let dragging = response.dragged_by(PointerButton::Primary);
    let released = response.drag_stopped_by(PointerButton::Primary);
    if (dragging || released) && response.ctx.input(dock_cancelled) {
        if dragging {
            response.ctx.stop_dragging();
        }
        return false;
    }
    dragging || released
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<TabOrigin>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub track_header_width: Option<f32>,
    #[serde(default)]
    pub disabled: Vec<Panel>,
    #[serde(default)]
    pub maximized: Option<Panel>,
    pub root: Option<Node>,
    pub windows: Vec<Detached>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden_windows: Vec<Detached>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    return_splits: Vec<SplitOrigin>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self::preset(Piano)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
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
    motion: Option<&'a Motion>,
    zh: bool,
    jobs: Vec<(Panel, Rect)>,
    zones: &'a mut Vec<DropZone>,
    tab_items: &'a mut Vec<(Panel, String, Vec2)>,
    tree_changed: bool,
    op: Option<Op>,
    tab: Option<(Panel, Response)>,
}
#[derive(Default)]
pub struct Interaction {
    pub drag: Option<Panel>,
    zones: Vec<DropZone>,
    tab_items: Vec<(Panel, String, Vec2)>,
    pub op: Option<Op>,
    pub tab: Option<(Panel, Response)>,
    preview: Option<Preview>,
    motion: Option<Motion>,
    window_drag: Option<(Panel, Pos2)>,
    work: Option<Rect>,
    zh: bool,
}
impl Workspace {
    pub fn preset(focus: Panel) -> Self {
        let lower = Node::Group {
            id: None,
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
            track_header_width: None,
            disabled: vec![],
            maximized: None,
            root: Some(Node::split(true, 0.05, Node::tabs(&[Transport]), center)),
            windows: vec![],
            hidden_windows: vec![],
            return_splits: vec![],
        }
    }
    pub fn valid(&self, library: &Library) -> bool {
        let mut seen = HashSet::new();
        let mut ids = HashSet::new();
        self.track_header_width
            .is_none_or(|width| width.is_finite() && width > 0.)
            && self
                .root
                .as_ref()
                .is_none_or(|n| n.valid(&mut seen, &mut ids))
            && self.windows.iter().chain(&self.hidden_windows).all(|w| {
                seen.insert(w.panel)
                    && w.size.is_finite()
                    && w.size.x > 0.
                    && w.size.y > 0.
                    && w.pos.is_none_or(|p| p.is_finite())
                    && w.valid_origin(library, self.root.as_ref())
            })
            && self.valid_return_splits(ids)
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
        self.prune_return_splits();
        for w in self.windows.iter_mut().chain(&mut self.hidden_windows) {
            w.forget_neighbor(p);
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
        if let Op::Return(p) = action {
            self.return_window(p);
            return;
        }
        if matches!(action, Op::Show(_) | Op::Detach(_))
            && let Some(i) = self.hidden_windows.iter().position(|w| w.panel == panel)
        {
            self.windows.push(self.hidden_windows.remove(i));
            return;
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
        let origin = if matches!(action, Op::Detach(_)) {
            self.tab_origin(panel)
        } else {
            None
        };
        if self.root.as_mut().is_some_and(|n| n.remove(panel)) {
            self.root = None;
        }
        self.windows.retain(|w| w.panel != panel);
        self.hidden_windows.retain(|w| w.panel != panel);
        if matches!(action, Op::Move(..) | Op::Hide(_)) {
            self.prune_return_splits();
        }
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
                    origin,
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
        self.dock(panel, target, side, matches!(action, Op::Show(_)));
    }
    fn dock(&mut self, panel: Panel, target: Option<Panel>, side: Side, showing: bool) {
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
            && let Node::Group { tabs, active, .. } = dest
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
            let fraction = if vertical && panel == Transport {
                0.05
            } else if side == Side::Center {
                0.38
            } else if showing {
                0.28
            } else if target.is_some() {
                0.46
            } else if vertical {
                0.32
            } else {
                0.30
            };
            *dest = if matches!(side, Side::Left | Side::Above) {
                Node::split(vertical, fraction, new, old)
            } else {
                Node::split(vertical, 1. - fraction, old, new)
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
        let mut proposal = state.prepare(ui, rect, self, zh, theme.transitions_enabled(ui));
        let tree = proposal.as_mut().unwrap_or(self);
        if state.motion.is_some() {
            // Moving groups leave gaps where the dividers will settle.
            ui.painter().rect_filled(rect, 0, theme.line);
        }
        let previewing = state.previewing();
        let mut render = Render {
            library,
            theme,
            motion: state.motion.as_ref(),
            zh,
            jobs: Vec::with_capacity(state.zones.len()),
            zones: &mut state.zones,
            tab_items: &mut state.tab_items,
            tree_changed: false,
            op: None,
            tab: None,
        };
        if let Some(root) = &mut tree.root {
            if let Some(p) = tree.maximized
                && let Some(group) = root.containing(p)
            {
                group.paint(ui, rect, Id::new("maximized"), &mut render);
            } else {
                render.tree_changed = tree.maximized.take().is_some();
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
        render.zones.truncate(render.jobs.len());
        // A tab click or a divider drag during preview belongs to this pass only.
        if let Some(preview) = &mut state.preview
            && !render.tree_changed
        {
            preview.proposal = proposal;
        }
        if let Some(op) = render.op
            && !previewing
        {
            state.op = Some(op);
        }
        state.tab = render.tab;
        render.jobs
    }
}

#[derive(Clone)]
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

        Some((anchor, self.closest_edge(pos, None), self.body))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_store_both_automatic_and_fixed_track_header_widths() {
        for width in [None, Some(280.)] {
            let workspace = Workspace {
                track_header_width: width,
                ..Workspace::default()
            };
            let layout = serde_json::to_value(&workspace).unwrap();
            assert_eq!(
                layout.get("track_header_width"),
                Some(&serde_json::json!(width))
            );
        }
    }

    #[derive(Default)]
    struct Dock {
        ctx: Context,
        workspace: Workspace,
        interaction: Interaction,
        library: Library,
        theme: Appearance,
        arrangement_cursor: Option<crate::cursor::Kind>,
    }

    impl Dock {
        fn frame(&mut self, events: Vec<Event>) -> FullOutput {
            let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1320., 840.));
            let mut output = self.ctx.run_ui(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let jobs = self.workspace.draw(
                        ui,
                        viewport.shrink2(vec2(0., 30.)),
                        &self.theme,
                        false,
                        &self.library,
                        &mut self.interaction,
                    );
                    if let Some(kind) = self.arrangement_cursor
                        && let Some((_, body)) = jobs.into_iter().find(|(p, _)| *p == Arrangement)
                    {
                        crate::cursor::mark(ui, body, kind);
                    }
                    self.interaction.overlay(ui, &self.theme);
                    crate::cursor::finish(ui.ctx(), &self.theme.cursor);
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

        fn pointer(&mut self, pos: Pos2, button: PointerButton, pressed: bool) -> PlatformOutput {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ])
            .platform_output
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
        let side = dock.group(Arrangement).body.left_center() - vec2(2., 0.);
        for (pos, icon) in [
            (divider, CursorIcon::ResizeVertical),
            (side, CursorIcon::ResizeHorizontal),
            (gap, CursorIcon::Default),
            (tab, CursorIcon::Grab),
        ] {
            let out = dock.frame(vec![Event::PointerMoved(pos)]).platform_output;
            assert_eq!(out.cursor_icon, icon, "At {pos:?}");
            assert!(out.cursor_image.is_some(), "At {pos:?}");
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
    fn vertical_dock_divider_keeps_stretch_over_canvas_until_release() {
        let mut dock = Dock {
            arrangement_cursor: Some(crate::cursor::Kind::Pencil),
            ..Default::default()
        };
        dock.theme.cursor = serde_json::from_value(serde_json::json!({
            "size": 24,
            "assets": {
                "stretch": {"hotspot": [4, 6], "lines": [[0, 6, 24, 6]]},
                "velocity": {"hotspot": [8, 10]}
            }
        }))
        .unwrap();
        dock.frame(vec![]);
        let side = dock.group(Arrangement).body.left_center() - vec2(2., 0.);
        let adjacent = side + vec2(3., 0.);
        let canvas = dock
            .frame(vec![Event::PointerMoved(adjacent)])
            .platform_output;
        assert_eq!(canvas.cursor_icon, CursorIcon::Crosshair);
        let hover = dock.frame(vec![Event::PointerMoved(side)]).platform_output;
        assert_eq!(hover.cursor_icon, CursorIcon::ResizeHorizontal);
        let stretch = hover.cursor_image.unwrap();
        assert_eq!(stretch.hotspot, [4, 6]);
        let press = dock.pointer(side, PointerButton::Primary, true);
        assert_eq!(press.cursor_image.unwrap(), stretch);
        let end = pos2(1280., side.y);
        let drag = dock.frame(vec![Event::PointerMoved(end)]).platform_output;
        assert_eq!(drag.cursor_icon, CursorIcon::ResizeHorizontal);
        assert_eq!(drag.cursor_image.unwrap(), stretch);
        let release = dock.pointer(end, PointerButton::Primary, false);
        assert_eq!(release.cursor_icon, CursorIcon::Crosshair);
        assert_eq!(release.cursor_image, canvas.cursor_image);
        let body = dock.group(Arrangement).body;
        assert!(body.left() > adjacent.x && body.contains(end));
        let horizontal = body.center_bottom() + vec2(0., 2.);
        let hover = dock
            .frame(vec![Event::PointerMoved(horizontal)])
            .platform_output;
        assert_eq!(hover.cursor_icon, CursorIcon::ResizeVertical);
        assert_eq!(hover.cursor_image.unwrap().hotspot, [8, 10]);

        dock.theme.cursor = serde_json::from_value(serde_json::json!({"enabled": false})).unwrap();
        let side = body.left_center() - vec2(2., 0.);
        let native = dock.frame(vec![Event::PointerMoved(side)]).platform_output;
        assert_eq!(native.cursor_icon, CursorIcon::ResizeHorizontal);
        assert!(native.cursor_image.is_none());
    }

    #[test]
    fn dock_dividers_stop_resizing_on_escape_or_focus_loss() {
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        for cancel in [escape, Event::WindowFocused(false)] {
            for axis in [CursorIcon::ResizeHorizontal, CursorIcon::ResizeVertical] {
                let mut dock = Dock {
                    arrangement_cursor: Some(crate::cursor::Kind::Pencil),
                    ..Default::default()
                };
                dock.frame(vec![]);
                let body = dock.group(Arrangement).body;
                let start = if axis == CursorIcon::ResizeHorizontal {
                    body.left_center() - vec2(2., 0.)
                } else {
                    body.center_bottom() + vec2(0., 2.)
                };
                dock.pointer(start, PointerButton::Primary, true);
                let drag = dock
                    .frame(vec![Event::PointerMoved(body.center())])
                    .platform_output;
                assert_eq!(drag.cursor_icon, axis);
                let resized = dock.workspace.clone();
                let end = body.right_top() + vec2(-40., 40.);
                let out = dock
                    .frame(vec![Event::PointerMoved(end), cancel.clone()])
                    .platform_output;
                if matches!(cancel, Event::WindowFocused(false)) {
                    assert_eq!(out.cursor_icon, CursorIcon::Default);
                    assert!(out.cursor_image.is_none());
                } else {
                    assert_eq!(out.cursor_icon, CursorIcon::Crosshair);
                }
                assert!(dock.ctx.dragged_id().is_none());
                assert!(dock.workspace == resized);
                let pos = end + vec2(-10., 10.);
                let next = dock
                    .frame(vec![Event::WindowFocused(true), Event::PointerMoved(pos)])
                    .platform_output;
                assert_eq!(next.cursor_icon, CursorIcon::Crosshair);
                dock.pointer(pos, PointerButton::Primary, false);
                assert!(dock.workspace == resized);
            }
        }
    }

    #[test]
    fn horizontal_dock_divider_keeps_velocity_until_release_beyond_limit() {
        let mut dock = Dock::default();
        dock.frame(vec![]);
        let divider = dock.group(Arrangement).body.center_bottom() + vec2(0., 2.);
        let end = pos2(divider.x, 800.);
        dock.pointer(divider, PointerButton::Primary, true);
        let drag = dock.frame(vec![Event::PointerMoved(end)]).platform_output;
        assert_eq!(drag.cursor_icon, CursorIcon::ResizeVertical);
        assert!(drag.cursor_image.is_some());
        let release = dock
            .frame(vec![Event::PointerButton {
                pos: end,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }])
            .platform_output;
        assert_eq!(release.cursor_icon, CursorIcon::Default);
        assert!(release.cursor_image.is_some());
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
    fn escape_and_dividers_cancel_a_drag() {
        let mut dock = Dock::default();
        dock.frame(vec![]);
        let original = dock.workspace.clone();
        let divider = dock.group(Arrangement).body.center_bottom() + vec2(0., 2.);
        dock.drag(Steps, divider);
        assert!(dock.workspace == original);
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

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
                    .on_hover_cursor(cursor);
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
                    header.max.x = rect.left() + 20.;
                    body.min.x = header.right();
                } else {
                    header.max.y =
                        rect.top() + (t.font_id(TextRole::Parameter).size + 14.).max(30.);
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
                    for (p, text, mut size) in items {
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
                        if r.clicked() {
                            *active = p;
                        }
                        if r.hovered() || r.clicked() {
                            state.tab = Some((p, r.clone()));
                        }
                        if r.drag_started() {
                            state.drag = Some(p);
                        }
                        if r.double_clicked() {
                            state.op = Some(Op::Detach(p));
                        }
                        r.context_menu(|ui| {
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
                if slim {
                    tab_strip(&mut bar, header.width());
                } else {
                    let hide_label = tr(zh, "Hide");
                    let detach_label = tr(zh, "Detach");
                    let close = Control::new(t, &hide_label).icon(Icon::Close).quiet();
                    let detach = Control::new(t, &detach_label).icon(Icon::Detach).quiet();
                    let width =
                        (bar.available_width() - close.size(&bar).x - detach.size(&bar).x - 3.)
                            .max(1.);
                    bar.allocate_ui(vec2(width, header.height()), |ui| {
                        widgets::scroll(id, true)
                            .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| tab_strip(ui, width));
                            });
                    });
                    bar.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::hint(ui.add(close), tr(zh, "Hide")).clicked() {
                            state.op = Some(Op::Hide(*active));
                        }
                        if widgets::hint(ui.add(detach), tr(zh, "Detach")).clicked() {
                            state.op = Some(Op::Detach(*active));
                        }
                    });
                }
                state.jobs.push((*active, body));
                state.zones.push((rect, tabs.clone()));
            }
        }
    }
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
    zones: Vec<(Rect, Vec<Panel>)>,
    op: Option<Op>,
    drag: Option<Panel>,
    tab: Option<(Panel, Response)>,
}
#[derive(Default)]
pub struct Interaction {
    pub drag: Option<Panel>,
    pub zones: Vec<(Rect, Vec<Panel>)>,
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
        self.maximized = None;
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
        if side == Side::Center
            && let Node::Group { tabs, active } = dest
        {
            tabs.push(panel);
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
            drag: state.drag,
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
impl Interaction {
    pub fn overlay(&mut self, ui: &Ui, t: &Theme) {
        let Some(panel) = self.drag else { return };
        let (pos, released, escape) = ui.input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.any_released(),
                i.key_pressed(Key::Escape),
            )
        });
        if escape {
            self.drag = None;
            return;
        }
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
        if let Some(pos) = pos
            && let Some((area, tabs)) = self.zones.iter().find(|(r, _)| r.contains(pos))
        {
            let Some(target) = tabs.iter().copied().find(|p| *p != panel) else {
                return;
            };
            let mut rect = *area;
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
            ui.ctx()
                .layer_painter(LayerId::new(Order::Tooltip, Id::new("dock")))
                .rect_filled(rect, 2, t.accent.gamma_multiply(0.27));
            if released {
                self.op = Some(Op::Move(panel, Some(target), side));
            }
        } else if released && detach {
            self.op = Some(Op::Detach(panel));
        } else if released && self.zones.is_empty() {
            self.op = Some(Op::Move(panel, None, Side::Center));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dragging_a_tab_splits_then_merges_a_group() {
        let mut workspace = Workspace::default();
        let mut interaction = Interaction::default();
        let ctx = Context::default();
        let theme = Appearance::default();
        let viewport = Rect::from_min_size(Pos2::ZERO, vec2(1320., 840.));
        let mut frame = |events: Vec<Event>| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(viewport),
                    events,
                    ..Default::default()
                },
                |ui| {
                    workspace.draw(
                        ui,
                        viewport,
                        &theme,
                        false,
                        &Library::default(),
                        &mut interaction,
                    );
                    interaction.overlay(ui, &theme);
                    if let Some(op) = interaction.op.take() {
                        workspace.apply(op);
                    }
                },
            );
            output.textures_delta.clear();
            assert!(workspace.valid(&Library::default()));
            interaction.zones.clone()
        };
        let zones = frame(vec![]);
        let roll = zones
            .iter()
            .find(|(_, tabs)| tabs.contains(&Piano))
            .unwrap()
            .0;
        let arrange = zones
            .iter()
            .find(|(_, tabs)| tabs.contains(&Arrangement))
            .unwrap()
            .0;
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let mut drag = |start, end| {
            frame(vec![Event::PointerMoved(start), button(start, true)]);
            frame(vec![Event::PointerMoved(end)]);
            frame(vec![Event::PointerMoved(end), button(end, false)]);
            frame(vec![])
        };
        let a = roll.min + vec2(23., 14.);
        let b = arrange.right_center() - vec2(12., 0.);
        let split = drag(a, b);
        let pane = split
            .iter()
            .find(|(_, tabs)| tabs == &[Piano])
            .expect("drop at edge should split")
            .0;
        assert!(pane.left() > arrange.center().x);
        let merged = drag(pane.min + vec2(23., 14.), roll.center());
        assert!(
            merged
                .iter()
                .any(|(_, tabs)| tabs.contains(&Piano) && tabs.contains(&Mixer))
        );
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

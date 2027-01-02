//! Wrapper windows share the studio viewport. Only their placement is persistent.
use crate::tr;
use egui::{Align, Id, LayerId, Order, Rect, Ui, UiBuilder, Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use velto_protocol::editor_surface::EditorMetrics;

mod chrome;
#[cfg(all(windows, target_arch = "x86_64"))]
mod edges;
mod sizing;
use chrome::Action;
pub(super) use sizing::NativeFit;
use sizing::Sizing;
#[cfg(test)]
mod tests;

const MAX_WINDOWS: usize = 128;
const MAX_INSTANCE_BYTES: usize = 512;
const MIN_SIZE: Vec2 = Vec2::new(260., 150.);
const ZOOM: [u16; 7] = [50, 75, 100, 125, 150, 175, 200];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Dock {
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Placement {
    rect: Rect,
    dock: Option<Dock>,
    pinned: bool,
    zoom: u16,
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            rect: Rect::from_min_size(egui::pos2(48., 80.), vec2(640., 440.)),
            dock: None,
            pinned: false,
            zoom: 100,
        }
    }
}

impl Placement {
    fn fit(&self, work: Rect) -> Rect {
        constrain(self.rect, MIN_SIZE, work)
    }
}

fn constrain(rect: Rect, min: Vec2, work: Rect) -> Rect {
    let size = rect.size().max(min).min(work.size());
    Rect::from_min_size(rect.min.max(work.min).min(work.max - size), size)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Layout {
    #[serde(deserialize_with = "read_windows")]
    windows: BTreeMap<String, Placement>,
    docks: BTreeMap<Dock, u16>,
}

fn window_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::window(&ctx.global_style()).inner_margin(4)
}

impl Layout {
    /// Preview the saved edge without creating a tab or changing its shared extent.
    pub(crate) fn loading_dock(&self, instance: &str, work: Rect) -> Option<Rect> {
        let edge = self.windows.get(instance)?.dock?;
        if !work.is_positive() || !work.is_finite() {
            return None;
        }
        let extent = self
            .docks
            .get(&edge)
            .copied()
            .unwrap_or_else(|| edge.default_extent());
        let mut rect = work;
        let (_, _, size) = edge.extent(work.size(), extent);
        match edge {
            Dock::Bottom => rect.min.y = work.bottom() - size,
            Dock::Left => rect.max.x = work.left() + size,
            Dock::Right => rect.min.x = work.right() - size,
        }
        Some(rect)
    }
}

fn valid_instance(instance: &str) -> bool {
    !instance.trim().is_empty() && instance.len() <= MAX_INSTANCE_BYTES
}

fn read_windows<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<BTreeMap<String, Placement>, D::Error> {
    let windows = BTreeMap::<String, Placement>::deserialize(de)?;
    Ok(windows
        .into_iter()
        .filter(|(key, _)| valid_instance(key))
        .take(MAX_WINDOWS)
        .map(|(key, mut p)| {
            if !p.rect.is_finite() || !p.rect.is_positive() || p.rect.size().max_elem() > 16384. {
                p.rect = Placement::default().rect;
            }
            if !(50..=200).contains(&p.zoom) {
                p.zoom = 100;
            }
            (key, p)
        })
        .collect())
}

struct Opened {
    instance: String,
    title: String,
    fold: Fold,
    #[cfg(all(windows, target_arch = "x86_64"))]
    image: Option<(egui::TextureId, [u32; 2])>,
    zoom_enabled: bool,
}

/// The title belongs to the open instance, independently of native sizing,
/// the saved floating rectangle and the splitter shared by docked tabs.
#[derive(Default)]
struct Fold {
    collapsed: bool,
    fraction: f32,
    last_tick: f64,
}

impl Fold {
    fn advance(&mut self, now: f64, duration: f32) -> bool {
        let step = if duration > 0. {
            ((now - self.last_tick).max(0.) as f32 / duration).min(1.)
        } else {
            1.
        };
        self.last_tick = now;
        self.fraction = if self.collapsed {
            (self.fraction + step).min(1.)
        } else {
            (self.fraction - step).max(0.)
        };
        self.fraction != if self.collapsed { 1. } else { 0. }
    }

    fn hides_body(&self) -> bool {
        self.collapsed || self.fraction > 0.
    }
}

impl Opened {
    fn layer(&self) -> LayerId {
        LayerId::new(
            Order::Background,
            Id::new(("wrapper-window", &self.instance)),
        )
    }
}

#[derive(Default)]
pub(crate) struct Frames {
    opened: Vec<Opened>,
    sizing: BTreeMap<String, Sizing>,
    selected: BTreeMap<Dock, String>,
    focus: Option<String>,
}

impl Frames {
    pub(super) fn floating<'a>(
        &'a self,
        layout: &'a Layout,
    ) -> impl Iterator<Item = (&'a str, LayerId)> {
        self.opened.iter().filter_map(move |w| {
            layout
                .windows
                .get(&w.instance)?
                .dock
                .is_none()
                .then_some((w.instance.as_str(), w.layer()))
        })
    }

    pub(super) fn activation(&self) -> Option<&str> {
        self.focus.as_deref()
    }

    pub(super) fn rename(&mut self, instance: &str, title: &str) {
        if let Some(w) = self.opened.iter_mut().find(|w| w.instance == instance) {
            title.clone_into(&mut w.title);
        }
    }

    pub(crate) fn open_from(
        &mut self,
        instance: &str,
        title: &str,
        origin: Rect,
        metrics: EditorMetrics,
    ) {
        if !metrics.is_valid() || !origin.is_finite() || !origin.is_positive() {
            return;
        }
        self.open(instance, title);
        if self.opened.iter().any(|w| w.instance == instance) {
            self.sizing
                .insert(instance.into(), Sizing::opening(origin, metrics));
        }
    }

    pub(super) fn reset_native(&mut self, instance: &str) {
        self.sizing.remove(instance);
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn refresh_images(
        &mut self,
        snapshot: impl Fn(&str) -> Option<(egui::TextureId, [u32; 2])>,
    ) {
        for w in &mut self.opened {
            w.image = snapshot(&w.instance);
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn folding(&self, id: &str) -> bool {
        self.opened
            .iter()
            .any(|w| w.instance == id && w.fold.hides_body() && w.fold.fraction < 1.)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn preview_gesture(&self, ctx: &egui::Context, instance: &str) -> bool {
        if !ctx.input(|i| i.pointer.primary_down() && !crate::widgets::pointer_cancelled(i)) {
            return false;
        }
        // The fold hides its client on release. Ask while the source is
        // still visible, and only when there will be an animation to paint.
        if ctx.global_style().animation_time > 0.
            && ctx
                .read_response(Id::new(("wrapper-fold", instance)))
                .is_some_and(|r| r.is_pointer_button_down_on())
        {
            return true;
        }
        let Some(drag) = ctx.dragged_id().and_then(|id| ctx.read_response(id)) else {
            return false;
        };
        let Some(w) = self.opened.iter().find(|w| w.instance == instance) else {
            return false;
        };
        // A titleless Window starts its move and resize drags at pointer
        // down. Exclude the body, its controls and the blocked fixed corners.
        let layer = w.layer();
        if drag.layer_id != layer || drag.sense != egui::Sense::DRAG {
            return false;
        }
        let Some(body) = ctx.read_response(Id::new(("wrapper-body", instance)).with("background"))
        else {
            return false;
        };
        if w.zoom_enabled {
            !body.rect.contains_rect(drag.rect)
        } else {
            drag.rect.contains_rect(body.rect)
                || (0_usize..4).any(|edge| drag.id == layer.id.with("wrapper-edge").with(edge))
        }
    }

    // Window hit targets and the title are created before the editor body.
    // Resolve each view against this pass's host snapshot, including docked tabs.
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn refresh_zoom(&mut self, layout: &Layout, enabled: impl Fn(&str, f32) -> bool) {
        for w in &mut self.opened {
            let percent = layout.windows.get(&w.instance).map_or(100, |p| p.zoom);
            w.zoom_enabled = enabled(&w.instance, f32::from(percent) / 100.);
        }
    }

    pub(crate) fn open(&mut self, instance: &str, title: &str) {
        if let Some(w) = self.opened.iter_mut().find(|w| w.instance == instance) {
            title.clone_into(&mut w.title);
        } else if valid_instance(instance) && self.opened.len() < MAX_WINDOWS {
            self.opened.push(Opened {
                instance: instance.into(),
                title: title.into(),
                fold: Fold::default(),
                #[cfg(all(windows, target_arch = "x86_64"))]
                image: None,
                zoom_enabled: !cfg!(all(windows, target_arch = "x86_64")),
            });
        } else {
            return;
        }
        self.focus = Some(instance.into());
    }

    /// Only an explicit request to focus the editor needs its body visible.
    /// Refreshing a title through `open` must leave the user's fold intact.
    pub(super) fn reveal(&mut self, instance: &str) {
        if let Some(w) = self.opened.iter_mut().find(|w| w.instance == instance) {
            w.fold.collapsed = false;
        }
    }

    pub(crate) fn close(&mut self, instance: &str) {
        self.reset_native(instance);
        self.opened.retain(|w| w.instance != instance);
        self.selected.retain(|_, id| id.as_str() != instance);
        if self.focus.as_deref() == Some(instance) {
            self.focus = None;
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        layout: &mut Layout,
        zh: bool,
        mut body: impl FnMut(&mut Ui, &str, f32) -> Option<NativeFit>,
    ) -> Vec<String> {
        let work = ui.available_rect_before_wrap();
        if self.opened.is_empty()
            || !work.is_positive()
            || !work.is_finite()
            || ui.input(|i| i.viewport().minimized == Some(true))
        {
            return Vec::new();
        }

        let now = ui.input(|i| i.time);
        let duration = ui.style().animation_time;
        for w in &mut self.opened {
            if w.fold.advance(now, duration) {
                ui.ctx().request_repaint();
            }
        }

        // Snapshot membership before drawing. A menu action can move a window
        // to a later group, but its controls must run only once in this pass.
        let mut groups = BTreeMap::<Option<Dock>, Vec<&Opened>>::new();
        for (index, w) in self.opened.iter().enumerate() {
            if !layout.windows.contains_key(&w.instance) {
                if layout.windows.len() >= MAX_WINDOWS
                    && let Some(stale) = layout
                        .windows
                        .keys()
                        .find(|key| !self.opened.iter().any(|other| &other.instance == *key))
                        .cloned()
                {
                    layout.windows.remove(&stale);
                }
                let mut p = Placement::default();
                p.rect = p.rect.translate(Vec2::splat(28. * (index % 8) as f32));
                layout.windows.insert(w.instance.clone(), p);
            }
            groups
                .entry(layout.windows[&w.instance].dock)
                .or_default()
                .push(w);
        }

        let focus = self.focus.take();
        if let Some(target) = focus.as_deref()
            && let Some(widget) = ui.ctx().memory(|m| m.focused())
            && let Some(previous) = ui.ctx().read_response(widget)
            && previous.layer_id.order == Order::Background
            && let Some(w) = self.opened.iter().find(|w| w.instance == target)
        {
            let layer = if layout.windows[target].dock.is_some() {
                ui.layer_id()
            } else {
                w.layer()
            };
            if previous.layer_id != layer {
                previous.surrender_focus();
            }
        }
        let mut closed = Vec::new();
        let mut toggled = None;
        let mut draw = |ui: &mut Ui, w: &Opened, tabs: &[&Opened]| {
            let p = layout.windows.get_mut(&w.instance).unwrap();
            let before = p.dock;
            let action = if before.is_some() {
                self.sizing.remove(&w.instance);
                if !w.fold.hides_body()
                    && tabs.len() > 1
                    && let Action::Select(id) =
                        chrome::tabs(ui, tabs, w, focus.as_ref() == Some(&w.instance))
                {
                    Action::Select(id)
                } else {
                    chrome::contents(ui, w, p, zh, None, tabs, &mut |ui, id, zoom| {
                        body(ui, id, zoom);
                    })
                }
            } else {
                let raise = focus.as_ref() == Some(&w.instance);
                let sizing = self.sizing.entry(w.instance.clone()).or_default();
                let mut fit = None;
                let hidden = w.fold.hides_body();
                let transition = if hidden {
                    None
                } else {
                    sizing.transition(ui, work, w, p, &mut body)
                };
                let saved = p.rect;
                let previous = p.fit(work);
                let action = floating(ui, work, w, p, raise, transition, |ui, p| {
                    let preview = if hidden {
                        None
                    } else {
                        sizing.preview(ui, previous, w.zoom_enabled)
                    };
                    chrome::contents(ui, w, p, zh, preview, tabs, &mut |ui, id, zoom| {
                        fit = body(ui, id, zoom);
                    })
                });
                if matches!(action, Action::None) && p.dock.is_none() && transition.is_none() {
                    if !hidden {
                        sizing.update(
                            ui.ctx(),
                            p,
                            (p.rect != saved).then_some(previous),
                            fit,
                            w.zoom_enabled,
                        );
                    } else if p.rect != saved {
                        // Clear the opening anchor without reporting a resize, even
                        // when the workspace is smaller than the saved window.
                        sizing.update(ui.ctx(), p, Some(saved), None, false);
                    }
                }
                action
            };
            match action {
                Action::Close => closed.push(w.instance.clone()),
                Action::Toggle => toggled = Some(w.instance.clone()),
                Action::Select(id) => {
                    self.focus = Some(id);
                    ui.ctx().request_discard("Switch plug-in tabs");
                    ui.ctx().request_repaint();
                }
                Action::None if before != p.dock => {
                    self.focus = Some(w.instance.clone());
                    ui.ctx().request_repaint();
                }
                Action::None => {}
            }
        };
        for edge in [Dock::Bottom, Dock::Left, Dock::Right] {
            if let Some(tabs) = groups.get(&Some(edge)) {
                let selected = self.selected.entry(edge).or_default();
                let extent = layout
                    .docks
                    .entry(edge)
                    .or_insert_with(|| edge.default_extent());
                let active = tabs
                    .iter()
                    .copied()
                    .find(|w| focus.as_ref() == Some(&w.instance))
                    .or_else(|| tabs.iter().copied().find(|w| w.instance == *selected))
                    .unwrap_or(tabs[0]);
                selected.clone_from(&active.instance);
                dock(ui, edge, extent, &active.fold, |ui| draw(ui, active, tabs));
            }
        }
        if let Some(windows) = groups.get(&None) {
            for w in windows {
                draw(ui, w, &[]);
            }
        }
        if let Some(id) = toggled
            && let Some(w) = self.opened.iter_mut().find(|w| w.instance == id)
        {
            w.fold.collapsed = !w.fold.collapsed;
            if duration <= 0. {
                ui.ctx()
                    .request_discard("Apply the plug-in title size immediately");
            }
            ui.ctx().request_repaint();
        }
        for id in &closed {
            self.close(id);
        }
        closed
    }
}

impl Dock {
    fn default_extent(self) -> u16 {
        if self == Self::Bottom { 260 } else { 380 }
    }

    fn extent(self, available: Vec2, extent: u16) -> (f32, f32, f32) {
        let (min, max) = match self {
            Self::Bottom => (140_f32, available.y * 0.6),
            _ => (240_f32, available.x * 0.6),
        };
        (
            min.min(max),
            max,
            f32::from(extent).clamp(min.min(max), max),
        )
    }
}

fn dock(ui: &mut Ui, edge: Dock, extent: &mut u16, fold: &Fold, contents: impl FnOnce(&mut Ui)) {
    let id = Id::new(("wrapper-dock", edge));
    let (min, max, initial) = edge.extent(ui.available_size(), *extent);
    let panel = |id: Id| match edge {
        Dock::Left => egui::Panel::left(id),
        Dock::Right => egui::Panel::right(id),
        Dock::Bottom => egui::Panel::bottom(id),
    };
    if fold.hides_body() {
        // A side panel would still reserve the entire column. Use a single
        // horizontal row with a separate panel ID, leaving the splitter intact.
        let row = id.with("title");
        let height = chrome::header_height(ui);
        let title = match edge {
            Dock::Bottom => {
                egui::Panel::bottom(row).exact_size(egui::lerp(initial..=height, fold.fraction))
            }
            Dock::Left | Dock::Right => egui::Panel::top(row).exact_size(height),
        };
        let frame = egui::Frame::NONE.fill(ui.visuals().panel_fill);
        title.frame(frame).resizable(false).show(ui, contents);
        if edge != Dock::Bottom && fold.fraction < 1. {
            // Release the column below the title gradually. This temporary
            // panel must never store its width under the real splitter's ID.
            panel(row.with("space"))
                .frame(frame)
                .exact_size(initial * (1. - fold.fraction))
                .resizable(false)
                .show(ui, |_| {});
        }
        return;
    }
    // The desktop can replace the layout while the panel is already visible.
    // Keep egui's splitter interaction, but use the desktop's preferred extent.
    let axis = usize::from(edge == Dock::Bottom);
    if egui::PanelState::load(ui.ctx(), id)
        .is_some_and(|state| (state.size()[axis] - initial).abs() > 0.5)
    {
        ui.ctx()
            .data_mut(|data| data.remove::<egui::PanelState>(id));
    }
    let panel = panel(id)
        .default_size(initial)
        .size_range(min..=max)
        .resizable(true)
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            contents(ui);
        });
    let actual = panel.response.rect.size()[axis];
    if (actual - initial).abs() > 0.5 {
        *extent = actual.round() as u16;
    }
}

fn floating(
    ui: &Ui,
    work: Rect,
    w: &Opened,
    p: &mut Placement,
    raise: bool,
    transition: Option<Rect>,
    contents: impl FnOnce(&mut Ui, &mut Placement) -> Action,
) -> Action {
    let ctx = ui.ctx();
    let layer = w.layer();
    // Match the studio's floating panels. Dialogs and popup menus stay higher.
    if !p.pinned {
        ctx.set_sublayer(LayerId::background(), layer);
    }
    if raise {
        super::geometry::raise(ctx, layer);
    }
    let mut rect = transition.unwrap_or_else(|| p.fit(work));
    let hidden = w.fold.hides_body();
    #[cfg(all(windows, target_arch = "x86_64"))]
    let edges_only = !w.zoom_enabled && !hidden && transition.is_none();
    #[cfg(all(windows, target_arch = "x86_64"))]
    if edges_only && let Some(resized) = edges::drag(ctx, layer, rect, work) {
        p.rect = resized;
        rect = resized;
    }
    if hidden {
        // Constrain the visible window, leaving the saved editor size alone.
        // Even a larger-than-workspace editor can move by its folded title.
        let title = chrome::folded_size(ui, &w.title).min(rect.size());
        let size = egui::lerp(rect.size()..=title, w.fold.fraction);
        rect = constrain(Rect::from_min_size(p.rect.min, size), Vec2::ZERO, work);
    }
    let mut window = egui::Window::new(w.title.as_str())
        .id(layer.id)
        .order(layer.order)
        .title_bar(false)
        .fade_in(false)
        .fade_out(false)
        .frame(window_frame(ctx))
        .constrain_to(work)
        .default_rect(rect)
        .min_size(MIN_SIZE.min(work.size()))
        .max_size(work.size());
    let pixel = 1. / ctx.pixels_per_point();
    let changed = |r: Rect| r.min.distance(rect.min) > pixel || r.max.distance(rect.max) > pixel;
    let correcting = !hidden
        && (transition.is_some() || ctx.memory(|m| m.area_rect(layer.id)).is_none_or(changed));
    // Even a single resizable axis gives egui corner targets and a grip.
    if hidden || correcting || !w.zoom_enabled {
        window = window
            .resizable(false)
            .min_size(rect.size())
            .max_size(rect.size());
    }
    if hidden {
        // The title remains draggable throughout the animation.
        window = window.current_pos(rect.min);
    } else if correcting {
        // Override stale area state for one pass only, then allow edge resizing.
        window = window.constrain(false).fixed_pos(rect.min);
    }
    let Some(result) = window.show(ctx, |ui| {
        ui.set_min_size(ui.available_size());
        if transition.is_some() {
            chrome::opening(ui, &w.title);
            return Action::None;
        }
        if ui.is_sizing_pass() {
            Action::None
        } else {
            contents(ui, p)
        }
    }) else {
        return Action::None;
    };
    // This titleless window uses the area's drag response. Its body has
    // a separate drag target, so only a window move reaches this branch.
    if result.response.dragged() {
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    let actual = result.response.rect;
    #[cfg(all(windows, target_arch = "x86_64"))]
    if edges_only {
        edges::register(ctx, layer, actual, work);
    }
    if !correcting && actual.is_finite() && actual.is_positive() && changed(actual) {
        if hidden && result.response.dragged() {
            p.rect = Rect::from_min_size(actual.min, p.rect.size());
        } else if !hidden {
            p.rect = actual;
        }
    }
    result.inner.unwrap_or_default()
}

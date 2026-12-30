//! Wrapper windows share the studio viewport. Only their placement is persistent.
use crate::tr;
use egui::{Align, Id, LayerId, Order, Rect, Ui, UiBuilder, Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use velto_protocol::editor_surface::EditorMetrics;

mod chrome;
mod sizing;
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

    pub(crate) fn open(&mut self, instance: &str, title: &str) {
        if let Some(w) = self.opened.iter_mut().find(|w| w.instance == instance) {
            title.clone_into(&mut w.title);
        } else if valid_instance(instance) && self.opened.len() < MAX_WINDOWS {
            self.opened.push(Opened {
                instance: instance.into(),
                title: title.into(),
            });
        } else {
            return;
        }
        self.focus = Some(instance.into());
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
        let mut draw = |ui: &mut Ui, w: &Opened| {
            let p = layout.windows.get_mut(&w.instance).unwrap();
            let before = p.dock;
            let close = if before.is_some() {
                self.sizing.remove(&w.instance);
                chrome::contents(ui, w, p, zh, None, &mut |ui, id, zoom| {
                    body(ui, id, zoom);
                })
            } else {
                let raise = focus.as_ref() == Some(&w.instance);
                let sizing = self.sizing.entry(w.instance.clone()).or_default();
                let mut fit = None;
                let transition = sizing.transition(ui, work, w, p, &mut body);
                let saved = p.rect;
                let previous = p.fit(work);
                let close = floating(ui.ctx(), work, w, p, raise, transition, |ui, p| {
                    let preview = sizing.preview(ui, previous);
                    chrome::contents(ui, w, p, zh, preview, &mut |ui, id, zoom| {
                        fit = body(ui, id, zoom);
                    })
                });
                if !close && p.dock.is_none() && transition.is_none() {
                    sizing.update(ui.ctx(), p, (p.rect != saved).then_some(previous), fit);
                }
                close
            };
            if close {
                closed.push(w.instance.clone());
            } else if before != p.dock {
                self.focus = Some(w.instance.clone());
                ui.ctx().request_repaint();
            }
        };
        for edge in [Dock::Bottom, Dock::Left, Dock::Right] {
            if let Some(tabs) = groups.get(&Some(edge)) {
                let selected = self.selected.entry(edge).or_default();
                let extent = layout
                    .docks
                    .entry(edge)
                    .or_insert_with(|| edge.default_extent());
                dock(ui, edge, extent, |ui| {
                    let tab = chrome::tabs(ui, tabs, selected, focus.as_deref());
                    draw(ui, tab);
                });
            }
        }
        if let Some(windows) = groups.get(&None) {
            for w in windows {
                draw(ui, w);
            }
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

fn dock(ui: &mut Ui, edge: Dock, extent: &mut u16, contents: impl FnOnce(&mut Ui)) {
    let id = Id::new(("wrapper-dock", edge));
    let (panel, axis) = match edge {
        Dock::Left => (egui::Panel::left(id), 0),
        Dock::Right => (egui::Panel::right(id), 0),
        Dock::Bottom => (egui::Panel::bottom(id), 1),
    };
    let (min, max, initial) = edge.extent(ui.available_size(), *extent);
    // The desktop can replace the layout while the panel is already visible.
    // Keep egui's splitter interaction, but use the desktop's preferred extent.
    if egui::PanelState::load(ui.ctx(), id)
        .is_some_and(|state| (state.size()[axis] - initial).abs() > 0.5)
    {
        ui.ctx()
            .data_mut(|data| data.remove::<egui::PanelState>(id));
    }
    let panel = panel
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
    ctx: &egui::Context,
    work: Rect,
    w: &Opened,
    p: &mut Placement,
    raise: bool,
    transition: Option<Rect>,
    contents: impl FnOnce(&mut Ui, &mut Placement) -> bool,
) -> bool {
    let layer = w.layer();
    // Match the studio's floating panels. Dialogs and popup menus stay higher.
    if !p.pinned {
        ctx.set_sublayer(LayerId::background(), layer);
    }
    if raise {
        super::geometry::raise(ctx, layer);
    }
    let rect = transition.unwrap_or_else(|| p.fit(work));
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
    let correcting =
        transition.is_some() || ctx.memory(|m| m.area_rect(layer.id)).is_none_or(changed);
    if correcting {
        // Override stale area state for one pass only, then allow edge resizing.
        window = window
            .constrain(false)
            .resizable(false)
            // A movable title bar restores its cached pivot after positioning.
            .fixed_pos(rect.min)
            .min_size(rect.size())
            .max_size(rect.size());
    }
    let Some(result) = window.show(ctx, |ui| {
        ui.set_min_size(ui.available_size());
        if transition.is_some() {
            chrome::opening(ui, &w.title);
            return false;
        }
        !ui.is_sizing_pass() && contents(ui, p)
    }) else {
        return false;
    };
    // This titleless window uses the area's drag response. Its body has
    // a separate drag target, so only a window move reaches this branch.
    if result.response.dragged() {
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    let actual = result.response.rect;
    if !correcting && actual.is_finite() && actual.is_positive() && changed(actual) {
        p.rect = actual;
    }
    result.inner.unwrap_or(false)
}

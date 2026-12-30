//! Wrapper windows share the studio viewport. Only their placement is persistent.
use crate::tr;
use egui::{Align, Id, LayerId, Order, Rect, Ui, UiBuilder, Vec2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod chrome;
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
        let size = self.rect.size().max(MIN_SIZE).min(work.size());
        Rect::from_min_size(self.rect.min.max(work.min).min(work.max - size), size)
    }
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

/// Measured after the toolbar has wrapped at this window's current width.
/// The client is already scaled by the plug-in and needs only a pixel-to-point conversion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct NativeFit {
    client: Vec2,
    dpi: u32,
    pixels_per_point: f32,
    zoom: f32,
    chrome: Vec2,
}

impl NativeFit {
    pub(super) fn measure(
        ui: &Ui,
        metrics: velto_protocol::editor_surface::EditorMetrics,
        zoom: f32,
    ) -> Self {
        let pixels_per_point = ui.ctx().pixels_per_point();
        let controls = ui.available_rect_before_wrap().top() - ui.max_rect().top();
        let header = chrome::header_height(ui) + chrome::BODY_GAP + controls.max(0.);
        Self {
            // Both viewport edges round inward. Leave room for a fractional
            // origin so that even the last row and column remain reachable.
            client: (vec2(metrics.width as f32, metrics.height as f32) + Vec2::splat(1.5))
                / pixels_per_point,
            dpi: metrics.dpi,
            pixels_per_point,
            zoom,
            chrome: window_frame(ui.ctx()).total_margin().sum() + vec2(0., header),
        }
    }

    pub(super) fn client(self) -> Vec2 {
        self.client
    }

    fn size(self) -> Vec2 {
        (self.client + self.chrome).ceil().max(MIN_SIZE)
    }
}

impl Layout {
    pub(super) fn fit_native(
        &mut self,
        id: &str,
        last: &mut Option<NativeFit>,
        next: NativeFit,
    ) -> bool {
        let Some(p) = self.windows.get_mut(id) else {
            return false;
        };
        if p.dock.is_some() {
            // A dock shares its extent with the other tabs.
            *last = None;
            return false;
        }
        let previous = last.replace(next);
        if previous.is_some_and(|old| {
            // A manual resize can rewrap the toolbar. Preserve that resize
            // until another open, zoom, DPI change or native size request.
            old.client == next.client
                && old.dpi == next.dpi
                && old.pixels_per_point == next.pixels_per_point
                && old.zoom == next.zoom
                && (old.size() == next.size() || old.size() != p.rect.size())
        }) {
            return false;
        }
        let size = next.size();
        if p.rect.size() == size {
            return false;
        }
        // Placement::fit constrains both corners to the current workspace.
        p.rect = Rect::from_min_size(p.rect.min, size);
        true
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
            if !ZOOM.contains(&p.zoom) {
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
    selected: BTreeMap<Dock, String>,
    focus: Option<String>,
}

impl Frames {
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
        self.opened.retain(|w| w.instance != instance);
        self.selected.retain(|_, id| id.as_str() != instance);
        if self.focus.as_deref() == Some(instance) {
            self.focus = None;
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        layout: &mut Layout,
        zh: bool,
        mut body: impl FnMut(&mut Ui, &str, f32),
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
                chrome::contents(ui, w, p, zh, &mut body)
            } else {
                let raise = focus.as_ref() == Some(&w.instance);
                floating(ui.ctx(), work, w, p, raise, |ui, p| {
                    chrome::contents(ui, w, p, zh, &mut body)
                })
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
                let extent = layout.docks.entry(edge).or_insert(if edge == Dock::Bottom {
                    260
                } else {
                    380
                });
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

fn dock(ui: &mut Ui, edge: Dock, extent: &mut u16, contents: impl FnOnce(&mut Ui)) {
    let id = Id::new(("wrapper-dock", edge));
    let (panel, axis, min) = match edge {
        Dock::Left => (egui::Panel::left(id), 0, 240_f32),
        Dock::Right => (egui::Panel::right(id), 0, 240.),
        Dock::Bottom => (egui::Panel::bottom(id), 1, 140.),
    };
    let max = ui.available_size()[axis] * 0.6;
    let initial = f32::from(*extent).clamp(min.min(max), max);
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
        .size_range(min.min(max)..=max)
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
    let rect = p.fit(work);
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
    if ctx.memory(|m| m.area_rect(layer.id)).is_none_or(changed) {
        // Override stale area state for one pass only, then allow edge resizing.
        window = window
            .constrain(false)
            // A movable title bar restores its cached pivot after positioning.
            .fixed_pos(rect.min)
            .min_size(rect.size())
            .max_size(rect.size());
    }
    let Some(result) = window.show(ctx, |ui| {
        ui.set_min_size(ui.available_size());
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
    if actual.is_finite() && actual.is_positive() && changed(actual) {
        p.rect = actual;
    }
    result.inner.unwrap_or(false)
}

//! Resolve native editor slots after the workspace, floating panels and menus have drawn.
use egui::{
    Context, LayerId, Order, Pos2, Rect, Ui, UiKind, ViewportId, containers::menu::MenuState,
};
use std::collections::HashMap;
use velto_protocol::editor_surface::EditorSurface;

#[cfg(test)]
mod delivery_tests;
#[cfg(test)]
mod tests;

const HIDDEN: EditorSurface = EditorSurface {
    x: 0,
    y: 0,
    width: 0,
    height: 0,
    scroll_x: 0,
    scroll_y: 0,
    visible: false,
    scale: 1.,
};

#[derive(Default)]
pub(crate) struct Geometry {
    slots: Vec<Slot>,
}

struct Slot {
    instance: String,
    layer: LayerId,
    dock: Option<Rect>,
    origin: Pos2,
    rect: Rect,
    scale: f32,
}

impl Geometry {
    pub(crate) fn begin(&mut self) {
        self.slots.clear();
    }

    pub(crate) fn register(&mut self, ui: &Ui, instance: &str, rect: Rect, scale: f32) {
        let origin = rect.min;
        let rect = if ui.is_visible()
            && ui.is_enabled()
            && !ui.is_sizing_pass()
            && ui.opacity() > 0.
            && ui.ctx().viewport_id() == ViewportId::ROOT
            && rect.is_finite()
        {
            rect.intersect(ui.clip_rect())
        } else {
            Rect::NOTHING
        };
        self.slots.push(Slot {
            instance: instance.to_owned(),
            layer: ui.layer_id(),
            dock: ui
                .stack()
                .iter()
                .find(|node| node.is_panel_ui() && node.kind() != Some(UiKind::CentralPanel))
                .map(|node| node.max_rect),
            origin,
            rect,
            scale,
        });
    }

    pub(crate) fn finish(&mut self, ctx: &Context) -> HashMap<String, EditorSurface> {
        if self.slots.is_empty() {
            return HashMap::new();
        }
        // A floating Wrapper owns its layer. Docked controls share the root
        // layer with the workspace, so also check the containing panel.
        let other_drag = ctx.dragged_id().is_some_and(|id| {
            ctx.read_response(id).is_none_or(|r| {
                !self.slots.iter().any(|s| {
                    s.layer == r.layer_id
                        && (s.layer != LayerId::background()
                            || s.dock
                                .is_some_and(|rect| rect.contains_rect(r.interact_rect)))
                })
            })
        });
        let blocked = ctx.viewport_id() != ViewportId::ROOT
            || ctx
                .input(|i| i.viewport().visible() == Some(false) || i.viewport().close_requested())
            || other_drag
            || egui::DragAndDrop::has_any_payload(ctx)
            // A popup requested before layout has no safe bounds yet.
            || (egui::Popup::is_any_open(ctx) && !ctx.any_popup_open());
        let areas = if blocked { Vec::new() } else { layers(ctx) };
        let client = ctx.content_rect();
        let pixels = ctx.pixels_per_point();
        self.slots
            .drain(..)
            .map(|slot| {
                let surface = slot.surface(&areas, client, pixels).unwrap_or(HIDDEN);
                (slot.instance, surface)
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
struct RaisedAt(u64);

/// Include programmatic raises in this pass, before egui commits the new order.
pub(crate) fn raise(ctx: &Context, layer: LayerId) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(layer.id, RaisedAt(pass)));
    ctx.move_to_top(layer);
}

struct Area {
    layer: LayerId,
    rect: Rect,
    transform: egui::emath::TSTransform,
    raised: bool,
    opening: bool,
}

fn layers(ctx: &Context) -> Vec<Area> {
    // egui finalizes move-to-top requests at end_pass. Include newly opened and
    // pressed windows now, even if their old position in layer_ids was lower.
    let pressed = ctx
        .input(|i| i.pointer.interact_pos().filter(|_| i.pointer.any_pressed()))
        .and_then(|pos| ctx.layer_id_at(pos));
    let pass = ctx.cumulative_pass_nr();
    let mut areas = ctx.memory(|m| {
        let mut areas = m
            .layer_ids()
            .filter(|layer| m.areas().is_visible(layer))
            .filter_map(|layer| {
                let opening = !m.areas().visible_last_frame(&layer);
                Some(Area {
                    layer,
                    rect: m.area_rect(layer.id)?,
                    transform: Default::default(),
                    raised: opening
                        || Some(layer) == pressed
                        || m.data
                            .get_temp::<RaisedAt>(layer.id)
                            .is_some_and(|r| r.0 == pass),
                    opening,
                })
            })
            .collect::<Vec<_>>();
        // Normal floating panels and wrappers are root sublayers. Raising one
        // cannot cover a pinned sibling, even in the pass where pinning changes.
        areas.sort_by_key(|a| {
            (
                a.layer.order,
                a.layer != LayerId::background(),
                m.areas().parent_layer(a.layer).is_none(),
                a.raised,
            )
        });
        areas
    });
    // is_visible also includes last pass's input rectangles. Keep opening
    // sizing passes, but discard old menus and windows as soon as they stop painting.
    ctx.graphics(|graphics| {
        areas.retain(|a| {
            a.layer == LayerId::background()
                || a.opening
                || graphics.get(a.layer).is_some_and(|list| !list.is_empty())
        });
    });
    // top_modal_layer lags one pass. Popup::show marks its own area with
    // MenuState, so a measured menu cannot mask a simultaneous modal backdrop.
    if ctx.memory(|m| {
        areas.iter().any(|a| {
            Some(a.layer) == m.top_modal_layer()
                || (a.opening
                    && a.layer.order == Order::Foreground
                    && m.data
                        .get_temp::<MenuState>(a.layer.id.with(MenuState::ID))
                        .is_none())
        })
    }) {
        return Vec::new();
    }
    for area in &mut areas {
        area.transform = ctx
            .layer_transform_to_global(area.layer)
            .unwrap_or_default();
        area.rect = area.transform * area.rect;
    }
    areas
}

impl Slot {
    fn surface(&self, areas: &[Area], client: Rect, pixels: f32) -> Option<EditorSurface> {
        let owner = areas.iter().position(|a| a.layer == self.layer)?;
        let rect = areas[owner].transform * self.rect;
        if !rect.is_finite() || !rect.is_positive() {
            return None;
        }
        let rect = rect.intersect(client).intersect(areas[owner].rect);
        for area in &areas[owner + 1..] {
            // A single native rectangle cannot represent a hole in its interior.
            if rect.intersect(area.rect).is_positive() {
                return None;
            }
        }
        physical(
            rect,
            areas[owner].transform * self.origin,
            pixels,
            self.scale,
        )
    }
}

fn physical(rect: Rect, origin: Pos2, pixels: f32, scale: f32) -> Option<EditorSurface> {
    // Round each edge inward so a fractional DPI never puts a native pixel on a control.
    let x = (rect.left() * pixels).ceil();
    let y = (rect.top() * pixels).ceil();
    let right = (rect.right() * pixels).floor();
    let bottom = (rect.bottom() * pixels).floor();
    let scroll = (rect.min - origin) * pixels;
    if !pixels.is_finite() || pixels <= 0. || right <= x || bottom <= y || !scroll.is_finite() {
        return None;
    }
    let surface = EditorSurface {
        x: x as i32,
        y: y as i32,
        width: (right - x) as u32,
        height: (bottom - y) as u32,
        scroll_x: scroll.x.max(0.).round() as u32,
        scroll_y: scroll.y.max(0.).round() as u32,
        visible: true,
        scale,
    };
    surface.is_valid().then_some(surface)
}

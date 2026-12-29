//! Resolve native editor slots after the workspace, floating panels and menus have drawn.
use egui::{Context, LayerId, Order, Rect, Ui, ViewportId};
use std::collections::HashMap;
use velto_protocol::editor_surface::EditorSurface;

#[cfg(test)]
mod tests;

const HIDDEN: EditorSurface = EditorSurface {
    x: 0,
    y: 0,
    width: 0,
    height: 0,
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
    rect: Rect,
    scale: f32,
}

impl Geometry {
    pub(crate) fn begin(&mut self) {
        self.slots.clear();
    }

    pub(crate) fn register(&mut self, ui: &Ui, instance: &str, rect: Rect, scale: f32) {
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
            rect,
            scale,
        });
    }

    pub(crate) fn finish(&mut self, ctx: &Context) -> HashMap<String, EditorSurface> {
        if self.slots.is_empty() {
            return HashMap::new();
        }
        // The worker and its native menus can legitimately own focus and pointer capture.
        // Only a desktop interaction or an unavailable viewport suspends all slots.
        let blocked = ctx.viewport_id() != ViewportId::ROOT
            || ctx
                .input(|i| i.viewport().visible() == Some(false) || i.viewport().close_requested())
            || ctx.dragged_id().is_some()
            || egui::DragAndDrop::has_any_payload(ctx)
            || egui::Popup::is_any_open(ctx)
            || ctx.any_popup_open()
            || ctx.memory(|m| m.top_modal_layer().is_some());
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

struct Area {
    layer: LayerId,
    rect: Rect,
    transform: egui::emath::TSTransform,
    raised: bool,
}

fn layers(ctx: &Context) -> Vec<Area> {
    // egui finalizes move-to-top requests at end_pass. Include newly opened and
    // pressed windows now, even if their old position in layer_ids was lower.
    let pressed = ctx
        .input(|i| i.pointer.interact_pos().filter(|_| i.pointer.any_pressed()))
        .and_then(|pos| ctx.layer_id_at(pos));
    let mut areas = ctx.memory(|m| {
        let mut areas = m
            .layer_ids()
            .filter(|layer| m.areas().is_visible(layer))
            .filter_map(|layer| {
                Some(Area {
                    layer,
                    rect: m.area_rect(layer.id)?,
                    transform: Default::default(),
                    raised: Some(layer) == pressed || !m.areas().visible_last_frame(&layer),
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
            // Modal backdrops fill the viewport, but top_modal_layer lags one pass.
            if area.layer.order == Order::Foreground && area.raised {
                return None;
            }
            // A single native rectangle cannot represent a hole in its interior.
            if rect.intersect(area.rect).is_positive() {
                return None;
            }
        }
        physical(rect, pixels, self.scale)
    }
}

fn physical(rect: Rect, pixels: f32, scale: f32) -> Option<EditorSurface> {
    // Round each edge inward so a fractional DPI never puts a native pixel on a control.
    let x = (rect.left() * pixels).ceil();
    let y = (rect.top() * pixels).ceil();
    let right = (rect.right() * pixels).floor();
    let bottom = (rect.bottom() * pixels).floor();
    if !pixels.is_finite() || pixels <= 0. || right <= x || bottom <= y {
        return None;
    }
    let surface = EditorSurface {
        x: x as i32,
        y: y as i32,
        width: (right - x) as u32,
        height: (bottom - y) as u32,
        visible: true,
        scale,
    };
    surface.is_valid().then_some(surface)
}

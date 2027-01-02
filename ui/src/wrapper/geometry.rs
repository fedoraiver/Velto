//! Resolve native editor slots after the workspace, floating panels and menus have drawn.
use egui::{Context, LayerId, Order, Pos2, Rect, Ui, ViewportId, containers::menu::MenuState};
use std::collections::HashMap;
use velto_protocol::editor_surface::{EditorSurface, Occlusion, Occlusions};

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
    occlusions: Occlusions::EMPTY,
    stream: None,
};

#[derive(Default)]
pub(crate) struct Geometry {
    slots: Vec<Slot>,
}

struct Slot {
    instance: String,
    layer: LayerId,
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
            origin,
            rect,
            scale,
        });
    }

    pub(crate) fn finish(&mut self, ctx: &Context) -> HashMap<String, EditorSurface> {
        if self.slots.is_empty() {
            return HashMap::new();
        }
        // Subtract the real overlays from the native hit region. The
        // preview stays in this layer and inherits the compositor's order.
        let blocked = ctx.viewport_id() != ViewportId::ROOT
            || ctx
                .input(|i| i.viewport().visible() == Some(false) || i.viewport().close_requested())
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
    menu: bool,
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
                    menu: layer.order == Order::Foreground
                        && m.data
                            .get_temp::<MenuState>(layer.id.with(MenuState::ID))
                            .is_some(),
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
                || (a.opening && a.layer.order == Order::Foreground && !a.menu)
        })
    }) {
        return Vec::new();
    }
    for area in &mut areas {
        area.transform = ctx
            .layer_transform_to_global(area.layer)
            .unwrap_or_default();
        area.rect = area.transform * area.rect;
        if area.menu && (!area.rect.is_finite() || !area.rect.is_positive()) {
            return Vec::new();
        }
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
        let mut surface = physical(
            rect,
            areas[owner].transform * self.origin,
            pixels,
            self.scale,
        )?;
        for area in &areas[owner + 1..] {
            let overlap = rect.intersect(area.rect);
            if !overlap.is_positive() {
                continue;
            }
            // Round occluding panels and menus outwards, then clamp to the viewport.
            // A fractional overlap can lie entirely outside its native pixels.
            let min = pixel_position(overlap.min, pixels);
            let max = pixel_position(overlap.max, pixels);
            let hole = Occlusion {
                left: (min.x.floor() as u16).max(surface.x as u16),
                top: (min.y.floor() as u16).max(surface.y as u16),
                right: (max.x.ceil() as u16).min((surface.x + surface.width as i32) as u16),
                bottom: (max.y.ceil() as u16).min((surface.y + surface.height as i32) as u16),
            };
            if hole.left < hole.right && hole.top < hole.bottom {
                // Never drop a menu when the wire limit is reached.
                surface.occlusions.push(hole).ok()?;
            }
        }
        Some(surface)
    }
}

/// Preserve exact device edges when a pixel-aligned position has made a
/// round trip through egui points. Genuine fractional overlaps must still count.
pub(super) fn pixel_position(pos: Pos2, pixels: f32) -> Pos2 {
    let edge = |point: f32| {
        let value = point * pixels;
        let nearest = value.round();
        if nearest / pixels == point {
            nearest
        } else {
            value
        }
    };
    egui::pos2(edge(pos.x), edge(pos.y))
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(super) fn contains_pixel(surface: &EditorSurface, p: Pos2) -> bool {
    surface.visible
        && p.x >= surface.x as f32
        && p.y >= surface.y as f32
        && p.x < (surface.x + surface.width as i32) as f32
        && p.y < (surface.y + surface.height as i32) as f32
        && !surface.occlusions.as_slice().iter().any(|o| {
            p.x >= o.left as f32
                && p.x < o.right as f32
                && p.y >= o.top as f32
                && p.y < o.bottom as f32
        })
}

fn physical(rect: Rect, origin: Pos2, pixels: f32, scale: f32) -> Option<EditorSurface> {
    // Round each edge inward so a fractional DPI never puts a native pixel on a control.
    let min = pixel_position(rect.min, pixels);
    let max = pixel_position(rect.max, pixels);
    let x = min.x.ceil();
    let y = min.y.ceil();
    let right = max.x.floor();
    let bottom = max.y.floor();
    // Measure the first included pixel from the same edge used by the image.
    // Rounding the distance separately can disagree with hit testing by one.
    let origin = pixel_position(origin, pixels);
    let scroll = egui::pos2(x, y) - egui::pos2(origin.x.ceil(), origin.y.ceil());
    if !pixels.is_finite() || pixels <= 0. || right <= x || bottom <= y || !scroll.is_finite() {
        return None;
    }
    let surface = EditorSurface {
        x: x as i32,
        y: y as i32,
        width: (right - x) as u32,
        height: (bottom - y) as u32,
        scroll_x: scroll.x.max(0.) as u32,
        scroll_y: scroll.y.max(0.) as u32,
        visible: true,
        scale,
        occlusions: Occlusions::EMPTY,
        stream: None,
    };
    surface.is_valid().then_some(surface)
}

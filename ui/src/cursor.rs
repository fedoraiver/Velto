//! Editors report the current gesture without registering widgets or consuming input.
//! Resolve the last visible mark or the hovered control once per viewport.
mod editor;
mod glyph;
#[cfg(test)]
mod tests;

pub(crate) use editor::Editor;
use egui::*;
use glyph::{Glyph, Orientation};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    #[default]
    Select,
    Pencil,
    Eraser,
    Scissors,
    Move,
    Stretch,
    Copy,
    Velocity,
    Curve,
    Audition,
    Forbidden,
}

impl crate::arrangement::Tool {
    pub(crate) fn cursor(self) -> Kind {
        match self {
            Self::Select => Kind::Select,
            Self::Draw => Kind::Pencil,
            Self::Erase => Kind::Eraser,
        }
    }
}

impl Kind {
    pub(crate) fn step(fill: bool) -> Self {
        if fill { Self::Pencil } else { Self::Eraser }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Settings {
    enabled: bool,
    color: Option<[u8; 3]>,
    size: u8,
    opacity: u8,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    assets: BTreeMap<Kind, Glyph>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            color: None,
            size: glyph::SIDE as u8,
            opacity: 100,
            assets: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn clearance(&self) -> f32 {
        f32::from(self.size).max(20.) + 4.
    }

    pub fn normalize(&mut self) {
        self.size = self.size.clamp(16, 48);
        self.opacity = self.opacity.clamp(20, 100);
        self.assets.retain(|_, glyph| glyph.valid());
    }

    fn sprite(&self, ctx: &Context, kind: Kind, inherited: [u8; 3]) -> Arc<Sprite> {
        self.oriented_sprite(ctx, kind, inherited, Orientation::Original)
    }

    fn oriented_sprite(
        &self,
        ctx: &Context,
        kind: Kind,
        inherited: [u8; 3],
        orientation: Orientation,
    ) -> Arc<Sprite> {
        let id = Id::new(("velto-cursor", ctx.viewport_id(), kind, orientation));
        let color = self.color.unwrap_or(inherited);
        let side = (self.size as f32 * ctx.pixels_per_point())
            .round()
            .clamp(12., 192.) as u16;
        let cached = ctx.data(|d| d.get_temp::<Arc<Sprite>>(id));
        if let Some(sprite) = &cached
            && sprite.image.size[0] == side
            && sprite.color == color
            && sprite.opacity == self.opacity
            && sprite.asset.as_ref() == self.assets.get(&kind)
        {
            return sprite.clone();
        }
        // Winit keys its native handle by RGBA allocation, including for hotspot changes.
        let sprite = Arc::new(Sprite {
            image: kind.builtin().image(
                self.assets.get(&kind),
                side,
                color,
                self.opacity,
                orientation,
            ),
            color,
            opacity: self.opacity,
            asset: self.assets.get(&kind).cloned(),
            texture: OnceLock::new(),
        });
        ctx.data_mut(|d| d.insert_temp(id, sprite.clone()));
        sprite
    }
}

struct Sprite {
    image: CustomCursorImage,
    color: [u8; 3],
    opacity: u8,
    asset: Option<Glyph>,
    texture: OnceLock<TextureHandle>,
}

impl Sprite {
    fn rect(&self, pos: Pos2, scale: f32) -> Rect {
        let [x, y] = self.image.hotspot.map(f32::from);
        Rect::from_min_size(
            pos - vec2(x, y) / scale,
            Vec2::splat(self.image.size[0] as f32 / scale),
        )
    }

    fn paint(&self, painter: &Painter, pos: Pos2) {
        let texture = self.texture.get_or_init(|| {
            let pixels = ColorImage::from_rgba_unmultiplied(
                self.image.size.map(usize::from),
                &self.image.rgba,
            );
            painter
                .ctx()
                .load_texture("Velto cursor", pixels, TextureOptions::NEAREST)
        });
        painter.image(
            texture.id(),
            self.rect(pos, painter.ctx().pixels_per_point()),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
    }
}

fn request_id(ctx: &Context) -> Id {
    Id::new(("canvas-cursor", ctx.viewport_id()))
}

pub(crate) fn mark(ui: &Ui, rect: Rect, kind: Kind) {
    if !ui.rect_contains_pointer(rect) || !ui.is_enabled() {
        return;
    }
    let [r, g, b, _] = ui.visuals().text_color().to_srgba_unmultiplied();
    request(ui, kind, [r, g, b]);
}

fn request(ui: &Ui, kind: Kind, color: [u8; 3]) {
    let id = request_id(ui.ctx());
    ui.data_mut(|d| d.insert_temp(id, (kind, color)));
}

pub(crate) fn horizontal_divider(ui: &Ui, response: &Response) {
    drag_control(ui, response, Kind::Velocity);
}

pub(crate) fn drag_control(ui: &Ui, response: &Response, kind: Kind) {
    if response.enabled()
        && (response.dragged()
            || (response.hovered() && ui.rect_contains_pointer(response.interact_rect)))
    {
        control(ui, kind);
    }
}

pub(crate) fn control(ui: &Ui, kind: Kind) {
    let [r, g, b, _] = ui.visuals().text_color().to_srgba_unmultiplied();
    let id = request_id(ui.ctx()).with("control");
    ui.data_mut(|d| d.insert_temp(id, (kind, [r, g, b])));
}

#[derive(Clone, Copy, Default)]
struct Pan {
    owns_middle: bool,
    move_color: Option<[u8; 3]>,
}

// A cancelled pan still owns its button until release, but yields to hover.
pub(crate) fn pan_capture(ui: &Ui, button: PointerButton, cancelled: bool) {
    let [r, g, b, _] = ui.visuals().text_color().to_srgba_unmultiplied();
    let pan = Pan {
        owns_middle: button == PointerButton::Middle,
        move_color: (!cancelled).then_some([r, g, b]),
    };
    let id = request_id(ui.ctx()).with("pan");
    ui.data_mut(|d| d.insert_temp(id, pan));
}

fn resize_cursor(ctx: &Context, icon: CursorIcon) -> Option<(Kind, Orientation)> {
    let shape = match icon {
        CursorIcon::ResizeHorizontal | CursorIcon::ResizeEast | CursorIcon::ResizeWest => {
            (Kind::Stretch, Orientation::Original)
        }
        CursorIcon::ResizeVertical | CursorIcon::ResizeNorth | CursorIcon::ResizeSouth => {
            (Kind::Velocity, Orientation::Original)
        }
        CursorIcon::ResizeNwSe => (Kind::Stretch, Orientation::NwSe),
        CursorIcon::ResizeNeSw => (Kind::Stretch, Orientation::NeSw),
        _ => return None,
    };
    // DragValue, Panel and Window set the platform icon themselves. Require
    // an egui drag target, including the captured widget outside its bounds.
    let hovered = ctx.interaction_snapshot(|s| s.hovered.clone());
    hovered
        .iter()
        .any(|&id| {
            ctx.read_response(id)
                .is_some_and(|r| r.enabled() && r.sense.senses_drag())
        })
        .then_some(shape)
}

fn moving_window(ctx: &Context) -> bool {
    // egui 0.36 moves titled windows through a separate title response.
    // The area's own drag response also fires over stationary body space.
    ctx.dragged_id()
        .and_then(|id| ctx.read_response(id))
        .is_some_and(|r| r.id == r.layer_id.id.with("__title_click"))
}

pub(crate) fn finish(ctx: &Context, settings: &Settings) {
    let id = request_id(ctx);
    // Consume all requests even on cancellation or viewport exit.
    let (mut request, pan) = ctx.data_mut(|d| {
        let canvas = d.remove_temp::<(Kind, [u8; 3])>(id);
        let control = d.remove_temp::<(Kind, [u8; 3])>(id.with("control"));
        let pan = d.remove_temp::<Pan>(id.with("pan")).unwrap_or_default();
        (control.or(canvas), pan)
    });
    ctx.set_cursor_image(None);
    let Some(pos) = ctx.pointer_hover_pos() else {
        return;
    };
    if (!settings.enabled && request.is_none() && pan.move_color.is_none())
        || !ctx.content_rect().contains(pos)
        || ctx.input(|i| {
            crate::widgets::pointer_cancelled(i)
                || i.viewport().minimized == Some(true)
                || (i.pointer.middle_down() && !pan.owns_middle)
        })
    {
        return;
    }
    // Keyboard focus can keep IME output alive after the pointer leaves the field.
    let (icon, editing) = ctx.output(|o| {
        (
            o.cursor_icon,
            o.mutable_text_under_cursor
                || o.ime
                    .as_ref()
                    .is_some_and(|ime| ime.rect.contains(pos) || ime.cursor_rect.contains(pos)),
        )
    });
    if editing || (icon == CursorIcon::Text && hovering_text_edit(ctx)) {
        return;
    }
    if let Some(color) = pan.move_color {
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        return paint_cursor(ctx, settings, pos, Kind::Move, color, Orientation::Original);
    }
    // A widget's resize or move gesture takes priority over the canvas
    // underneath. Keep the exact platform icon for native fallback.
    let (fallback, orientation) = match icon {
        CursorIcon::Default if moving_window(ctx) => {
            request = None;
            (Kind::Move, Orientation::Original)
        }
        CursorIcon::Default | CursorIcon::PointingHand => (Kind::Select, Orientation::Original),
        CursorIcon::Grab | CursorIcon::Grabbing | CursorIcon::Move => {
            (Kind::Move, Orientation::Original)
        }
        // Selectable labels also request Text on hover. Keep native text selection.
        CursorIcon::Text if request.is_none() && !ctx.input(|i| i.pointer.any_down()) => {
            (Kind::Select, Orientation::Original)
        }
        _ => {
            let Some(shape) = resize_cursor(ctx, icon) else {
                return;
            };
            request = None;
            shape
        }
    };
    let (kind, color) = if let Some((kind, color)) = request {
        // Keep a meaningful system icon when bitmap cursors are disabled or unsupported.
        ctx.set_cursor_icon(match kind {
            Kind::Select => CursorIcon::Default,
            Kind::Pencil | Kind::Scissors | Kind::Curve => CursorIcon::Crosshair,
            Kind::Move if ctx.input(|i| i.pointer.primary_down()) => CursorIcon::Grabbing,
            Kind::Move => CursorIcon::Grab,
            Kind::Stretch => CursorIcon::ResizeHorizontal,
            Kind::Velocity => CursorIcon::ResizeVertical,
            Kind::Copy => CursorIcon::Copy,
            Kind::Eraser | Kind::Audition => CursorIcon::PointingHand,
            Kind::Forbidden => CursorIcon::NotAllowed,
        });
        (kind, color)
    } else {
        if icon == CursorIcon::Text {
            ctx.set_cursor_icon(CursorIcon::Default);
        }
        let [r, g, b, _] = ctx
            .global_style()
            .visuals
            .text_color()
            .to_srgba_unmultiplied();
        (fallback, [r, g, b])
    };
    paint_cursor(ctx, settings, pos, kind, color, orientation);
}

fn paint_cursor(
    ctx: &Context,
    settings: &Settings,
    pos: Pos2,
    kind: Kind,
    color: [u8; 3],
    orientation: Orientation,
) {
    if !settings.enabled {
        return;
    }
    let sprite = settings.oriented_sprite(ctx, kind, color, orientation);
    if ctx.viewport_id() == ViewportId::ROOT {
        ctx.set_cursor_image(Some(sprite.image.clone()));
    } else {
        // eframe's immediate WGPU viewports submit platform output without a winit
        // event loop. Use the same bitmap there without creating a hit target.
        let layer = LayerId::new(Order::Tooltip, request_id(ctx));
        sprite.paint(&ctx.layer_painter(layer), pos);
        ctx.set_cursor_icon(CursorIcon::None);
    }
}

fn hovering_text_edit(ctx: &Context) -> bool {
    // TextEdit only sets mutable_text_under_cursor when it has an interaction
    // position. A plain hover still reports Text, just like a selectable label.
    let hovered = ctx.interaction_snapshot(|state| state.hovered.clone());
    hovered
        .iter()
        .any(|&id| TextEdit::load_state(ctx, id).is_some())
}

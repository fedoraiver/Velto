//! Editors report the current gesture without registering widgets or consuming input.
//! Resolve the last visible mark once per viewport, after text and IME widgets have run.
mod editor;
mod glyph;
#[cfg(test)]
mod tests;

pub(crate) use editor::Editor;
use egui::*;
use glyph::Glyph;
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
            size: 24,
            opacity: 100,
            assets: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn normalize(&mut self) {
        self.size = self.size.clamp(16, 48);
        self.opacity = self.opacity.clamp(20, 100);
        self.assets.retain(|_, glyph| glyph.valid());
    }

    fn glyph(&self, kind: Kind) -> Glyph {
        self.assets
            .get(&kind)
            .cloned()
            .unwrap_or_else(|| kind.builtin())
    }

    fn sprite(&self, ctx: &Context, kind: Kind, inherited: [u8; 3]) -> Arc<Sprite> {
        let id = Id::new(("velto-cursor", ctx.viewport_id(), kind));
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
            image: self.glyph(kind).image(side, color, self.opacity),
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
        let scale = painter.ctx().pixels_per_point();
        let [x, y] = self.image.hotspot.map(f32::from);
        let rect = Rect::from_min_size(
            pos - vec2(x, y) / scale,
            Vec2::splat(self.image.size[0] as f32 / scale),
        );
        painter.image(
            texture.id(),
            rect,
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
    let id = request_id(ui.ctx());
    let text = ui.visuals().text_color().to_srgba_unmultiplied();
    ui.data_mut(|d| d.insert_temp(id, (kind, [text[0], text[1], text[2]])));
}

pub(crate) fn finish(ctx: &Context, settings: &Settings) {
    let id = request_id(ctx);
    let request = ctx.data_mut(|d| d.remove_temp::<(Kind, [u8; 3])>(id));
    ctx.set_cursor_image(None);
    let Some((kind, color)) = request else { return };
    let Some(pos) = ctx.pointer_hover_pos() else {
        return;
    };
    if ctx.input(|i| crate::widgets::pointer_cancelled(i) || i.pointer.middle_down())
        || ctx.output(|o| {
            o.ime.is_some()
                || o.mutable_text_under_cursor
                || matches!(o.cursor_icon, CursorIcon::Text | CursorIcon::VerticalText)
        })
    {
        return;
    }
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
    if !settings.enabled {
        return;
    }
    let sprite = settings.sprite(ctx, kind, color);
    if ctx.viewport_id() == ViewportId::ROOT {
        ctx.set_cursor_image(Some(sprite.image.clone()));
    } else {
        // eframe's immediate WGPU viewports submit platform output without a winit
        // event loop. Use the same bitmap there without creating a hit target.
        sprite.paint(&ctx.layer_painter(LayerId::new(Order::Tooltip, id)), pos);
        ctx.set_cursor_icon(CursorIcon::None);
    }
}

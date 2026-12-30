//! The title runs before the toolbar, the image after it. Share the intent
//! within this window pass only, then measure the actual space left for pixels.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Corner {
    pub(super) origin: Rect,
    pub(super) reference: Vec2,
    anchor: Vec2,
}

impl Corner {
    pub(super) fn start(ctx: &Context, origin: Rect, at: Pos2, reference: Vec2) -> Option<Self> {
        let radius = ctx.global_style().interaction.resize_grab_radius_corner;
        [
            (origin.left_top(), vec2(1., 1.)),
            (origin.right_top(), vec2(0., 1.)),
            (origin.left_bottom(), vec2(1., 0.)),
            (origin.right_bottom(), Vec2::ZERO),
        ]
        .into_iter()
        .find(|(corner, _)| (at - *corner).abs().max_elem() <= radius)
        .map(|(_, anchor)| Self {
            origin,
            reference,
            anchor,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Preview {
    pub(super) corner: Corner,
    pub(super) percent: u16,
    released: Option<f64>,
    texture: Texture,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Texture {
    Missing,
    Preview(Vec2),
    Live,
}

#[derive(Clone, Copy)]
struct WindowPass(u64, Preview);

impl Preview {
    pub(super) fn publish(self, ui: &Ui) {
        let pass = WindowPass(ui.ctx().cumulative_pass_nr(), self);
        let id = ui.layer_id().id;
        ui.ctx().data_mut(|d| d.insert_temp(id, pass));
    }

    pub(super) fn drag(corner: Corner, percent: u16) -> Self {
        Self {
            corner,
            percent,
            released: None,
            texture: Texture::Missing,
        }
    }

    pub(super) fn release(self, ctx: &Context) -> Self {
        Self {
            released: Some(ctx.input(|i| i.time)),
            texture: Texture::Missing,
            ..self
        }
    }

    pub(super) fn dragging(&self) -> bool {
        self.released.is_none()
    }

    pub(super) fn measure(ui: &Ui, fit: NativeFit) -> Option<Self> {
        let id = ui.layer_id().id;
        let WindowPass(pass, mut preview) = ui.ctx().data(|d| d.get_temp::<WindowPass>(id))?;
        if pass != ui.ctx().cumulative_pass_nr() {
            return None;
        }
        if preview.dragging() {
            let body = ui.available_rect_before_wrap().intersect(ui.clip_rect());
            let percent = fit.viewport_percent(body.size(), preview.corner.reference);
            if percent != preview.percent {
                // A new toolbar row can change the readout in this very frame.
                ui.ctx()
                    .request_discard("Update the zoom after wrapping editor controls");
                preview.percent = percent;
            }
        } else if fit.zoom != f32::from(preview.percent) / 100. {
            // The zoom menu or a restored layout superseded the drag.
            return None;
        }
        Some(preview)
    }
}

impl NativeFit {
    /// A retained image may have a different aspect ratio from the new client.
    /// Neither matching metrics nor a first upload alone authorizes input.
    #[cfg_attr(not(all(windows, target_arch = "x86_64")), allow(dead_code))]
    pub(in crate::wrapper) fn with_texture(
        mut self,
        presented: bool,
        image_size: Option<[u32; 2]>,
    ) -> Self {
        if let Some(preview) = &mut self.preview
            && let Some([width, height]) = image_size
            && width > 0
            && height > 0
        {
            let current = presented
                && [width, height] == [self.metrics.width, self.metrics.height]
                && self.metrics.scale == self.zoom
                && self.metrics.scale_status != ScaleStatus::Unrequested
                && self.metrics.dpi == (self.display_scale * 96.).round() as u32;
            preview.texture = if preview.dragging() || !current {
                Texture::Preview(vec2(width as f32, height as f32))
            } else {
                Texture::Live
            };
        }
        self
    }

    pub(in crate::wrapper) fn previewing(self) -> bool {
        self.preview
            .is_some_and(|p| matches!(p.texture, Texture::Preview(_)))
    }

    pub(in crate::wrapper) fn anchor(self) -> Vec2 {
        self.preview
            .filter(|p| p.texture != Texture::Missing)
            .map_or(Vec2::ZERO, |p| p.corner.anchor)
    }

    pub(in crate::wrapper) fn preview_rect(self, ui: &Ui, body: Rect) -> Option<Rect> {
        let preview = self.preview?;
        let Texture::Preview(image) = preview.texture else {
            return None;
        };
        let base = preview.corner.reference * (self.display_scale / self.pixels_per_point);
        // Fit the actual image first. A previous stream can still have a
        // different aspect ratio during a rapid reversal.
        let mut scale = (body.size().min(base * 2.) / image).min_elem();
        if let Some(start) = preview.released {
            // Follow the pointer directly. Only settle the fractional remainder
            // on release, while the negotiated client is still in flight.
            let duration = f64::from(ui.style().animation_time);
            let t = if duration > 0. {
                ((ui.input(|i| i.time) - start) / duration).clamp(0., 1.) as f32
            } else {
                1.
            };
            let target = (base * self.zoom / image).min_elem();
            scale += (target.min(scale) - scale) * t * (2. - t);
            if t < 1. {
                ui.ctx().request_repaint();
            }
        }
        let size = image * scale;
        let min = body.min + (body.size() - size) * self.anchor();
        Some(Rect::from_min_size(min, size).intersect(body))
    }
}

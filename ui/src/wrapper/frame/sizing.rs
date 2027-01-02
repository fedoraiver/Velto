//! Only the final placement and the user's chosen percentage belong to the layout.
use super::*;
use egui::{Context, Pos2};
use velto_protocol::editor_surface::ScaleStatus;

mod preview;
use preview::{Corner, Preview};
#[cfg(test)]
mod live_resize;

const EXPAND_SECONDS: f64 = 0.2;
// Leave room for inward rounding of both viewport edges at a fractional origin.
const ROUNDING: Vec2 = Vec2::new(1.5, 1.5);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::wrapper) struct NativeFit {
    metrics: EditorMetrics,
    pixels_per_point: f32,
    display_scale: f32,
    zoom: f32,
    chrome: Vec2,
    preview: Option<Preview>,
}

impl NativeFit {
    pub(in crate::wrapper) fn measure(ui: &Ui, metrics: EditorMetrics, zoom: f32) -> Self {
        let controls = ui.available_rect_before_wrap().top() - ui.max_rect().top();
        let header = chrome::header_height(ui) + chrome::BODY_GAP + controls.max(0.);
        let mut fit = Self {
            metrics,
            pixels_per_point: ui.ctx().pixels_per_point(),
            display_scale: crate::wrapper::native::display_scale(ui),
            zoom,
            chrome: window_frame(ui.ctx()).total_margin().sum() + vec2(0., header),
            preview: None,
        };
        fit.preview = Preview::measure(ui, fit);
        fit
    }

    fn pixels(self) -> Vec2 {
        vec2(self.metrics.width as f32, self.metrics.height as f32)
    }

    /// The observed client is already scaled. Scroll and clip its actual pixels.
    pub(in crate::wrapper) fn client(self) -> Vec2 {
        self.pixels() / self.pixels_per_point
    }

    pub(super) fn size(self) -> Vec2 {
        ((self.pixels() + ROUNDING) / self.pixels_per_point + self.chrome)
            .ceil()
            .max(MIN_SIZE)
    }

    /// A refused request reports the requested factor, not the applied one.
    /// Normalize only a measured, known scale to the 96 DPI reference size.
    fn reference(self) -> Option<Vec2> {
        let scale = match self.metrics.scale_status {
            ScaleStatus::Applied => self.metrics.scale,
            ScaleStatus::Unrequested => 1.,
            ScaleStatus::Unsupported | ScaleStatus::Error => return None,
        };
        Some(self.pixels() * (96. / self.metrics.dpi as f32 / scale))
    }

    fn opening_size(self) -> Vec2 {
        let Some(reference) = self.reference() else {
            return self.size();
        };
        let pixels = reference * (self.display_scale * self.zoom);
        ((pixels + ROUNDING) / self.pixels_per_point + self.chrome)
            .ceil()
            .max(MIN_SIZE)
    }

    fn percent(self, outer: Vec2, reference: Vec2) -> u16 {
        self.viewport_percent(outer - self.chrome, reference)
    }

    fn viewport_percent(self, viewport: Vec2, reference: Vec2) -> u16 {
        let available = viewport * self.pixels_per_point - ROUNDING;
        let ratio = (available / (reference * self.display_scale)).min_elem();
        // A rounded-up client can exceed one edge by a few pixels and bring
        // back both scrollbars just as the first native frame takes over.
        (ratio * 100.).floor().clamp(50., 200.) as u16
    }
}

struct Opening {
    origin: Rect,
    metrics: EditorMetrics,
    started: Option<f64>,
}

#[derive(Default)]
pub(super) struct Sizing {
    opening: Option<Opening>,
    last: Option<NativeFit>,
    reference: Option<Vec2>,
    corner: Option<Corner>,
    released: Option<Preview>,
    manual: Option<u16>,
    center: Option<Pos2>,
}

impl Sizing {
    pub(super) fn opening(origin: Rect, metrics: EditorMetrics) -> Self {
        Self {
            opening: Some(Opening {
                origin,
                metrics,
                started: None,
            }),
            center: Some(origin.center()),
            ..Default::default()
        }
    }

    /// Measure the real controls once at the destination width. The hidden pass
    /// cannot handle input or register a native slot. Never run the body twice.
    pub(super) fn transition(
        &mut self,
        ui: &mut Ui,
        work: Rect,
        w: &Opened,
        p: &mut Placement,
        body: &mut impl FnMut(&mut Ui, &str, f32) -> Option<NativeFit>,
    ) -> Option<Rect> {
        let opening = self.opening.as_mut()?;
        let now = ui.input(|i| i.time);
        let animate = ui.style().animation_time > 0.;
        let from = constrain(opening.origin, Vec2::ZERO, work);
        if opening.started.is_none() {
            let zoom = f32::from(p.zoom) / 100.;
            let initial = NativeFit::measure(ui, opening.metrics, zoom);
            let width = initial.opening_size().x.min(work.width()) - initial.chrome.x;
            let mut probe = ui.new_child(
                UiBuilder::new()
                    .id_salt(("wrapper-measure", &w.instance))
                    .max_rect(Rect::from_min_size(
                        work.min,
                        vec2(width.max(1.), work.height()),
                    ))
                    .layout(egui::Layout::top_down(Align::Min)),
            );
            probe.set_invisible();
            probe.shrink_clip_rect(Rect::NOTHING);
            let Some(fit) = body(&mut probe, &w.instance, zoom) else {
                return Some(from);
            };
            self.last = Some(fit);
            self.reference = fit.reference();
            p.rect = Rect::from_center_size(opening.origin.center(), fit.opening_size());
            opening.started = Some(now);
            ui.ctx().request_repaint();
            // The first egui window pass can be invisible while it learns its size.
            ui.ctx().request_discard("Show the measured plug-in frame");
            if !animate {
                self.opening = None;
                return Some(p.fit(work));
            }
        }
        let t = ((now - opening.started.unwrap()) / EXPAND_SECONDS).clamp(0., 1.) as f32;
        if !animate || t >= 1. {
            self.opening = None;
            return None;
        }
        ui.ctx().request_repaint();
        let to = p.fit(work);
        let progress = t * t * (3. - 2. * t);
        Some(Rect::from_min_max(
            from.min.lerp(to.min, progress),
            from.max.lerp(to.max, progress),
        ))
    }

    fn reference_pixels(&self, measured: NativeFit) -> Vec2 {
        self.reference
            .unwrap_or_else(|| measured.pixels() * (96. / measured.metrics.dpi as f32))
    }

    fn start_corner(&self, ctx: &Context, before: Rect, outer: Vec2) -> Option<Corner> {
        let measured = self.last?;
        if !resized(ctx, before, outer) {
            return None;
        }
        let at = ctx.input(|i| {
            i.pointer
                .press_origin()
                .filter(|_| i.pointer.primary_down())
        })?;
        Corner::start(ctx, before, at, self.reference_pixels(measured))
    }

    pub(super) fn preview(&self, ui: &Ui, before: Rect, zoom_enabled: bool) -> Option<u16> {
        if zoom_enabled {
            let measured = self.last?;
            let outer = ui.available_rect_before_wrap().size()
                + window_frame(ui.ctx()).total_margin().sum();
            if let Some(corner) = self
                .corner
                .or_else(|| self.start_corner(ui.ctx(), before, outer))
            {
                let percent = measured.percent(outer, corner.reference);
                Preview::drag(corner, percent).publish(ui);
                return Some(percent);
            }
        }
        // The controls can disappear while a committed zoom awaits its
        // matching stream. Keep that read-only handoff separate from input.
        if let Some(release) = self.released {
            release.publish(ui);
        }
        None
    }

    pub(super) fn update(
        &mut self,
        ctx: &Context,
        p: &mut Placement,
        changed_from: Option<Rect>,
        fit: Option<NativeFit>,
        zoom_enabled: bool,
    ) {
        let drag = fit
            .and_then(|f| f.preview)
            .filter(|p| zoom_enabled && p.dragging());
        if let Some(corner) = self.corner.or(drag.map(|d| d.corner)) {
            let (down, released, cancelled) = ctx.input(|i| {
                (
                    i.pointer.primary_down(),
                    i.pointer.primary_released(),
                    crate::widgets::pointer_cancelled(i),
                )
            });
            if let Some(drag) = drag.filter(|_| !cancelled && (down || released)) {
                self.last = fit;
                self.corner = (!released).then_some(corner);
                if released {
                    self.center = None;
                    p.zoom = drag.percent;
                    self.released = Some(drag.release(ctx));
                    self.manual = Some(p.zoom);
                }
            } else {
                p.rect = corner.origin;
                self.corner = None;
                if down {
                    ctx.stop_dragging();
                }
            }
            ctx.request_repaint();
            return;
        }
        if let Some(before) = changed_from {
            // The window can report a size change after its body was laid out.
            // Capture the original corner before the next pass moves it away.
            if zoom_enabled
                && fit.is_some()
                && let Some(corner) = self.start_corner(ctx, before, p.rect.size())
                && !ctx.input(crate::widgets::pointer_cancelled)
            {
                self.corner = Some(corner);
                ctx.request_repaint();
                return;
            }
            self.center = None;
            if resized(ctx, before, p.rect.size()) {
                if !fit.is_some_and(NativeFit::previewing) {
                    self.released = None;
                }
                self.manual = Some(p.zoom);
            }
        }
        if let Some(next) = fit {
            self.fit_native(ctx, p, next);
        }
    }

    fn fit_native(&mut self, ctx: &Context, p: &mut Placement, mut next: NativeFit) {
        // Do not discard the target on an old-DPI observation while moving
        // between displays. Wait for both the negotiated client and its image.
        if next.previewing() {
            return;
        }
        next.preview = None;
        if self.manual.is_some_and(|zoom| zoom != p.zoom)
            || self.last.is_some_and(|old| {
                old.pixels_per_point != next.pixels_per_point
                    || old.display_scale != next.display_scale
            })
        {
            self.manual = None;
            self.released = None;
        }
        // A delayed reply for another zoom cannot resize the window or become
        // the reference for the next drag. Keep the user's viewport on refusal.
        if self.last.is_some() && next.metrics.scale != next.zoom {
            return;
        }
        let previous = self.last.replace(next);
        if let Some(reference) = next.reference() {
            self.reference = Some(reference);
        }
        if self.manual.is_some() || previous == Some(next) {
            return;
        }
        let size = next.size();
        if p.rect.size() != size {
            p.rect = match self.center {
                Some(center) => Rect::from_center_size(center, size),
                None => Rect::from_min_size(p.rect.min, size),
            };
            ctx.request_repaint();
        }
    }
}

fn resized(ctx: &Context, before: Rect, size: Vec2) -> bool {
    (size - before.size()).abs().max_elem() > 1. / ctx.pixels_per_point()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_sizing_removes_dpi_and_applied_zoom_once_and_refits_wrapped_tools() {
        let fit = NativeFit {
            metrics: EditorMetrics {
                width: 1500,
                height: 900,
                dpi: 144,
                scale: 1.25,
                scale_status: ScaleStatus::Applied,
            },
            pixels_per_point: 2.,
            display_scale: 1.5,
            zoom: 1.25,
            chrome: vec2(10., 73.),
            preview: None,
        };
        let reference = fit.reference().unwrap();
        assert!((reference - vec2(800., 480.)).length() < 0.001);
        assert_eq!(fit.client(), vec2(750., 450.));
        assert_eq!(fit.size(), vec2(761., 524.));
        assert_eq!(fit.size(), fit.opening_size());
        let outer = fit.size();
        assert_eq!(fit.percent(outer, reference), 125);
        let wrapped = NativeFit {
            chrome: fit.chrome + vec2(0., 72.),
            ..fit
        };
        assert_eq!(wrapped.percent(outer, reference), 105);
        assert_eq!(wrapped.percent(outer + vec2(0., 72.), reference), 125);
        assert_eq!(fit.percent(outer - vec2(60., 0.), reference), 115);
        assert_eq!(fit.percent(Vec2::ZERO, reference), 50);
        assert_eq!(fit.percent(outer * 3., reference), 200);
        for scale_status in [ScaleStatus::Error, ScaleStatus::Unsupported] {
            let refused = NativeFit {
                metrics: EditorMetrics {
                    scale_status,
                    scale: 0.65,
                    ..fit.metrics
                },
                zoom: 0.65,
                ..fit
            };
            assert!(refused.reference().is_none());
            assert_eq!(refused.opening_size(), fit.size());
        }
    }
}

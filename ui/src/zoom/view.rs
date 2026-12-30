//! All transforms use content units. Blank margins change the view only.
use super::{Axis, Command, Kind};
use egui::{Rect, Vec2, vec2};

const MARGIN: f32 = 0.05;

impl Axis {
    fn valid(self) -> bool {
        [self.total, self.min_visible, self.default_visible]
            .into_iter()
            .all(|n| n.is_finite() && n > 0.)
            && self.visible.is_finite()
            && self.offset.is_finite()
    }

    fn limit(self) -> f32 {
        (16. * self.total).min(f32::MAX).max(self.min_visible)
    }

    fn bounded(mut self) -> Self {
        let keep = MARGIN * self.visible.min(self.total);
        self.offset = self.offset.clamp(keep - self.visible, self.total - keep);
        self
    }

    /// A wheel or grip can leave extra space to preserve its anchor. Scrolling
    /// can bring that space back into view without jumping at the first tick.
    pub(super) fn pan(&mut self, by: f32) {
        let end = self.total - self.visible;
        self.offset =
            (self.offset + by).clamp(end.min(0.).min(self.offset), end.max(0.).max(self.offset));
    }

    fn anchored(self, visible: f32, pivot: f32) -> Self {
        Self {
            visible,
            offset: self.offset + (self.visible - visible) * pivot,
            ..self
        }
        .bounded()
    }

    /// The fixed end may itself be in a blank margin. Limit the moving
    /// end before applying the transform so the fixed end never slides.
    fn grip_span(self, span: f32, leading: bool) -> f32 {
        let fixed = if leading {
            self.offset + self.visible
        } else {
            self.total - self.offset
        };
        let gap = (fixed - self.total).max(0.);
        let min = (gap / (1. - MARGIN)).min(gap + MARGIN * self.total);
        let max = if fixed < MARGIN * self.total {
            fixed / MARGIN
        } else {
            f32::MAX
        };
        span.clamp(min.min(self.visible), max.max(self.visible))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct View {
    pub axes: [Axis; 2],
    pub kind: Kind,
}

impl View {
    pub fn new(x: Axis, y: Axis, kind: Kind) -> Option<Self> {
        if !x.valid() || (kind != Kind::Font && !y.valid()) {
            return None;
        }
        let view = Self { axes: [x, y], kind };
        Some(view.resize(view.spans(), Vec2::splat(0.5), 0))
    }

    fn spans(self) -> Vec2 {
        vec2(self.axes[0].visible, self.axes[1].visible)
    }

    pub fn scale(self) -> f32 {
        self.axes[0].default_visible / self.axes[0].visible
    }

    /// Uniform canvases use one inverse scale, even when only one axis hits
    /// a limit. A viewport wider than the content is a valid persistent view.
    fn resize(mut self, mut spans: Vec2, pivot: Vec2, driver: usize) -> Self {
        let [x, y] = self.axes;
        if self.kind == Kind::Font {
            self.axes[0].visible = spans.x.clamp(x.min_visible.min(x.total), x.total);
            return self;
        }
        if self.kind == Kind::Uniform {
            let min = (x.min_visible / x.default_visible).max(y.min_visible / y.default_visible);
            // The longer dimension determines Fit. Limiting the short axis
            // independently would prevent a long, thin graph from fitting.
            let fit = (x.total / x.default_visible).max(y.total / y.default_visible);
            let ratio = (spans[driver] / self.axes[driver].default_visible)
                .clamp(min, (16. * fit).max(min));
            spans = vec2(x.default_visible, y.default_visible) * ratio;
        }
        for (i, axis) in self.axes.iter_mut().enumerate() {
            let span = if self.kind == Kind::Uniform {
                spans[i]
            } else {
                spans[i].clamp(axis.min_visible, axis.limit())
            };
            *axis = axis.anchored(span, pivot[i]);
        }
        self
    }

    pub fn zoom(self, factors: Vec2, pivot: Vec2) -> Self {
        if !factors.is_finite() || factors.x <= 0. || factors.y <= 0. {
            return self;
        }
        let driver = usize::from(factors.x == 1.);
        let [x, y] = self.axes;
        self.resize(
            vec2(x.visible / factors.x, y.visible / factors.y),
            pivot,
            driver,
        )
    }

    pub fn wheel(self, shown: Self, factors: Vec2, pivot: Vec2) -> Self {
        // Accumulate wheel steps on the goal, but take the content anchor
        // from the frame the user can see, even if the pointer has moved.
        let mut next = self.zoom(factors, pivot);
        for (i, a) in next.axes.iter_mut().enumerate() {
            if self.kind != Kind::Font && a.visible != self.axes[i].visible {
                *a = shown.axes[i].anchored(a.visible, pivot[i]);
            }
        }
        next
    }

    pub fn grip(self, i: usize, leading: bool, delta: f32) -> Self {
        let a = self.axes[i];
        let mut span = self.spans();
        span[i] = a.grip_span(a.visible + if leading { -delta } else { delta }, leading);
        let mut pivot = Vec2::splat(0.5);
        pivot[i] = if leading { 1. } else { 0. };
        self.resize(span, pivot, i)
    }

    pub fn pan(mut self, points: Vec2, size: Vec2) -> Self {
        if self.kind != Kind::Font && points.is_finite() {
            for (i, a) in self.axes.iter_mut().enumerate() {
                a.pan(points[i] / size[i] * a.visible);
            }
        }
        self
    }

    fn frame(self, rect: Rect, fill: f32) -> Self {
        let [x, y] = self.axes;
        if !rect.is_finite() || self.kind == Kind::Font {
            return self;
        }
        let rect = rect.intersect(Rect::from_min_size(
            egui::Pos2::ZERO,
            vec2(x.total, y.total),
        ));
        if rect.width() < 0. || rect.height() < 0. {
            return self;
        }
        let spans = rect.size() / fill;
        let driver = usize::from(spans.y / y.default_visible > spans.x / x.default_visible);
        let mut next = self.resize(spans, Vec2::splat(0.5), driver);
        for (i, a) in next.axes.iter_mut().enumerate() {
            a.offset = rect.center()[i] - a.visible * 0.5;
            *a = a.bounded();
        }
        next
    }

    fn reset(self, axis: Option<usize>) -> Self {
        let mut spans = self.spans();
        for (i, a) in self.axes.iter().enumerate() {
            if axis.is_none_or(|driver| i == driver) {
                spans[i] = a.default_visible;
            }
        }
        let mut next = self.resize(spans, Vec2::splat(0.5), axis.unwrap_or(0));
        for (i, a) in next.axes.iter_mut().enumerate() {
            if self.kind == Kind::Uniform
                || (self.kind == Kind::Axes && axis.is_none_or(|j| i == j))
            {
                let end = a.total - a.visible;
                a.offset = a.offset.clamp(end.min(0.), end.max(0.));
            }
        }
        next
    }

    pub fn command(self, command: Command, selection: Option<Rect>, bounds: Option<Rect>) -> Self {
        use Command::*;
        let center = Vec2::splat(0.5);
        let step = 1.4;
        match command {
            In | InBoth => self.zoom(Vec2::splat(step), center),
            Out | OutBoth => self.zoom(Vec2::splat(1. / step), center),
            InX => self.zoom(vec2(step, 1.), center),
            OutX => self.zoom(vec2(1. / step, 1.), center),
            InY => self.zoom(vec2(1., step), center),
            OutY => self.zoom(vec2(1., 1. / step), center),
            Fit if self.kind != Kind::Font => match bounds {
                Some(rect) => self.frame(rect, 1. - 2. * MARGIN),
                None => self.frame(
                    Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(self.axes[0].total, self.axes[1].total),
                    ),
                    1.,
                ),
            },
            Selection => selection.map_or(self, |r| self.frame(r, 1. - 2. * MARGIN)),
            Fit | Reset => self.reset(None),
            ResetX => self.reset(Some(0)),
            ResetY => self.reset(Some(1)),
        }
    }

    /// Account for a caller converting spans to pixels per unit and back.
    /// A new document, resize, or explicit reposition supersedes old motion.
    pub fn matches(self, other: Self) -> bool {
        let count = if self.kind == Kind::Font { 1 } else { 2 };
        self.kind == other.kind
            && (0..count).all(|i| {
                let a = self.axes[i];
                let b = other.axes[i];
                let near = |x: f32, y: f32| {
                    (x - y).abs() <= 8. * f32::EPSILON * x.abs().max(y.abs()).max(a.visible)
                };
                near(a.visible, b.visible)
                    && near(a.offset, b.offset)
                    && near(a.total, b.total)
                    && near(a.min_visible, b.min_visible)
                    && near(a.default_visible, b.default_visible)
            })
    }

    pub fn interpolate(mut self, goal: Self, t: f32) -> Self {
        // Interpolate both span and origin with the same progress so the
        // content under the pointer remains stationary on every frame.
        for (a, b) in self.axes.iter_mut().zip(goal.axes) {
            a.visible += (b.visible - a.visible) * t;
            a.offset += (b.offset - a.offset) * t;
        }
        self
    }
}

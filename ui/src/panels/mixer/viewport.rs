//! The graph origin can move when a card is dragged, folded or removed.
//! Store the top left in world points, never relative to that moving origin.
use crate::{
    theme::Theme,
    zoom::{self, Axis, Kind},
};
use egui::{Id, Pos2, Rect, Ui, Vec2, emath::TSTransform, pos2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Camera {
    pub origin: Pos2,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            origin: pos2(-22., -12.),
            zoom: 1.,
        }
    }
}

pub(super) fn body(area: Rect) -> Rect {
    Rect::from_min_max(area.min, area.max - Vec2::splat(zoom::BAR))
}

impl Camera {
    pub fn transform(self, view: Rect) -> TSTransform {
        TSTransform {
            scaling: self.zoom,
            translation: view.min.to_vec2() - self.origin.to_vec2() * self.zoom,
        }
    }

    fn axes(self, view: Rect, bounds: Rect) -> [Axis; 2] {
        let offset = self.origin - bounds.min;
        let axis = |total, offset, span| Axis {
            total,
            offset,
            visible: span / self.zoom,
            default_visible: span,
            min_visible: span / 4.,
        };
        [
            axis(bounds.width(), offset.x, view.width()),
            axis(bounds.height(), offset.y, view.height()),
        ]
    }

    pub fn navigate(
        &mut self,
        ui: &mut Ui,
        id: Id,
        panel: &str,
        view: Rect,
        bounds: Rect,
        selection: Option<Rect>,
        theme: &Theme,
    ) -> bool {
        // Include the sockets and cable gutters in the fitted area. In a
        // single long row the short axis also needs room for the whole row
        // at fit and for the same amount of zoom-out beyond it.
        let bounds = bounds.expand(18.);
        let fit = (bounds.size() / view.size()).max_elem();
        let bounds = Rect::from_center_size(bounds.center(), view.size() * fit);
        let selection = selection.map(|r| r.expand(18.).translate(-bounds.min.to_vec2()));
        let before = self.axes(view, bounds);
        let [mut x, mut y] = before;
        let active = zoom::navigate(
            ui,
            id,
            panel,
            view,
            &mut x,
            &mut y,
            Kind::Uniform,
            selection,
            theme,
        );
        // Avoid a round trip through large offsets on idle frames. Both
        // axes always use one scale, including during animated navigation.
        if x.offset != before[0].offset {
            self.origin.x = bounds.left() + x.offset;
        }
        if y.offset != before[1].offset {
            self.origin.y = bounds.top() + y.offset;
        }
        if x.visible != before[0].visible {
            self.zoom = view.width() / x.visible;
        }
        active
    }
}

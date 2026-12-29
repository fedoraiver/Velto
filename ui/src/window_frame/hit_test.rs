use egui::{Rect, ResizeDirection};

/// WM_NCHITTEST packs signed screen coordinates, including on monitors to the left or above.
pub(super) fn screen_point(lparam: isize) -> [i32; 2] {
    [lparam as i16 as i32, (lparam >> 16) as i16 as i32]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Client,
    Maximize,
    Resize(ResizeDirection),
}

/// Physical client pixels for one completed egui layout, including application zoom.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    size: [i32; 2],
    dpi: u32,
    scale: f32,
    maximize: Option<[i32; 4]>,
}

impl Layout {
    pub(super) fn new(
        viewport: Rect,
        scale: f32,
        native_scale: f32,
        maximize: Option<Rect>,
    ) -> Option<Self> {
        if !viewport.is_finite()
            || !viewport.is_positive()
            || !scale.is_finite()
            || scale <= 0.
            || !native_scale.is_finite()
            || native_scale <= 0.
        {
            return None;
        }
        let px = |v: f32| (v * scale).round() as i32;
        let maximize = maximize
            .filter(|r| r.is_finite() && r.is_positive())
            .map(|r| {
                let min = r.min - viewport.min;
                let max = r.max - viewport.min;
                [px(min.x), px(min.y), px(max.x), px(max.y)]
            });
        Some(Self {
            size: [px(viewport.width()), px(viewport.height())],
            dpi: (96. * native_scale).round() as u32,
            scale,
            maximize,
        })
    }
}

pub(super) struct Window {
    pub size: [i32; 2],
    pub dpi: u32,
    pub can_resize: bool,
    pub can_maximize: bool,
}

impl Window {
    pub(super) fn hit(&self, [x, y]: [i32; 2], layout: Option<Layout>) -> Option<Hit> {
        let [w, h] = self.size;
        if !(0..w).contains(&x) || !(0..h).contains(&y) {
            return None;
        }
        // During a resize or monitor change Windows can ask before egui has laid out again.
        let layout = layout.filter(|l| l.size == self.size && l.dpi == self.dpi);
        if self.can_maximize
            && let Some([left, top, right, bottom]) = layout.and_then(|l| l.maximize)
            && (left..right).contains(&x)
            && (top..bottom).contains(&y)
        {
            return Some(Hit::Maximize);
        }
        if !self.can_resize {
            return Some(Hit::Client);
        }

        // Stay inside the four points reserved by the title bar, even when zoomed out.
        let native = self.dpi as f32 / 96.;
        let scale = layout.map_or(native, |l| native.min(l.scale));
        let edge = (4. * scale).round().max(1.) as i32;
        let right = w - 1 - x;
        let bottom = h - 1 - y;
        if x.min(right).min(y).min(bottom) >= edge {
            return Some(Hit::Client);
        }
        // Extend each diagonal grip along both edges without taking more client space.
        let corner = edge * 2;
        use ResizeDirection::*;
        Some(Hit::Resize(
            match (x < corner, right < corner, y < corner, bottom < corner) {
                (true, _, true, _) => NorthWest,
                (_, true, true, _) => NorthEast,
                (true, _, _, true) => SouthWest,
                (_, true, _, true) => SouthEast,
                (true, _, _, _) => West,
                (_, true, _, _) => East,
                (_, _, true, _) => North,
                _ => South,
            },
        ))
    }
}

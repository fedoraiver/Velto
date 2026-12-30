use egui::{CursorIcon, Rect, ResizeDirection, Sense, Ui, ViewportCommand};

/// WM_NCHITTEST packs signed screen coordinates, including on monitors to the left or above.
pub(super) fn screen_point(lparam: isize) -> [i32; 2] {
    [lparam as i16 as i32, (lparam >> 16) as i16 as i32]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Client,
    Resize(ResizeDirection),
}

/// Physical client pixels for one completed egui layout, including application zoom.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    size: [i32; 2],
    dpi: u32,
    scale: f32,
}

impl Layout {
    pub(super) fn new(viewport: Rect, scale: f32, native_scale: f32) -> Option<Self> {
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
        Some(Self {
            size: [px(viewport.width()), px(viewport.height())],
            dpi: (96. * native_scale).round() as u32,
            scale,
        })
    }
}

pub(super) struct Window {
    pub size: [i32; 2],
    pub dpi: u32,
    pub can_resize: bool,
}

impl Window {
    fn edge(&self, layout: Option<Layout>) -> i32 {
        // During a resize or monitor change Windows can ask before egui has laid out again.
        let layout = layout.filter(|l| l.size == self.size && l.dpi == self.dpi);
        // Stay inside the four points reserved by the title bar, even when zoomed out.
        let native = self.dpi as f32 / 96.;
        let scale = layout.map_or(native, |l| native.min(l.scale));
        (4. * scale).round().max(1.) as i32
    }

    pub(super) fn hit(&self, [x, y]: [i32; 2], layout: Option<Layout>) -> Option<Hit> {
        let [w, h] = self.size;
        if !(0..w).contains(&x) || !(0..h).contains(&y) {
            return None;
        }
        if !self.can_resize {
            return Some(Hit::Client);
        }
        let edge = self.edge(layout);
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

/// Without a subclass, claim just the resize strips. Let egui arbitrate
/// overlapping widgets and keep each gesture with the target of its press.
pub(super) fn resize_from_client(ui: &Ui) {
    let (rect, scale, native, maximized) = ui.input(|i| {
        let v = i.viewport();
        (
            i.viewport_rect(),
            i.pixels_per_point(),
            v.native_pixels_per_point.unwrap_or(i.pixels_per_point()),
            v.maximized.unwrap_or(false),
        )
    });
    if maximized {
        return;
    }
    let Some(layout) = Layout::new(rect, scale, native) else {
        return;
    };
    let window = Window {
        size: layout.size,
        dpi: layout.dpi,
        can_resize: true,
    };
    let edge = window.edge(Some(layout)) as f32 / scale;
    let strips = [
        rect.with_max_y(rect.top() + edge),
        rect.with_min_y(rect.bottom() - edge),
        rect.with_max_x(rect.left() + edge),
        rect.with_min_x(rect.right() - edge),
    ];
    let mut start = false;
    let mut hover = None;
    for (index, strip) in strips.into_iter().enumerate() {
        let target = ui.interact(
            strip,
            ui.id().with(("window-edge", index)),
            Sense::CLICK | Sense::DRAG,
        );
        start |= target.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
        hover = hover.or_else(|| target.hover_pos());
    }
    let pos = if start {
        ui.input(|i| i.pointer.press_origin())
    } else {
        hover
    };
    let Some(pos) = pos else { return };
    let p = (pos - rect.min) * scale;
    let Some(Hit::Resize(direction)) =
        window.hit([p.x.round() as i32, p.y.round() as i32], Some(layout))
    else {
        return;
    };
    use ResizeDirection::*;
    ui.ctx().set_cursor_icon(match direction {
        North | South => CursorIcon::ResizeVertical,
        East | West => CursorIcon::ResizeHorizontal,
        NorthEast | SouthWest => CursorIcon::ResizeNeSw,
        NorthWest | SouthEast => CursorIcon::ResizeNwSe,
    });
    if start {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

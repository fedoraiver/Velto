//! Navigation is local to the standalone panel. One time and value window serves
//! both automation tabs and every visible lane, including overlaid instances.
use super::*;
use crate::zoom::{self, Axis};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Viewport {
    pub time: Axis,
    pub values: Axis,
}

fn axis(total: f32) -> Axis {
    Axis {
        total,
        visible: total,
        offset: 0.,
        min_visible: total / 4096.,
        default_visible: total,
    }
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            time: axis(1.),
            values: axis(1.),
        }
    }
}

impl Viewport {
    pub fn set_length(&mut self, beats: f64) {
        let total = beats as f32;
        if self.time.total != total {
            let scale = total / self.time.total;
            self.time = Axis {
                offset: self.time.offset * scale,
                visible: self.time.visible * scale,
                ..axis(total)
            };
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn navigate(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        body: Rect,
        plot: Rect,
        selection: Option<Rect>,
        theme: &Theme,
        editing: bool,
    ) -> bool {
        let bounds = Rect::from_min_max(body.min, body.max + Vec2::splat(zoom::BAR));
        let mut controls = ui.new_child(
            UiBuilder::new()
                .id_salt("curve-navigation")
                .max_rect(bounds),
        );
        if editing {
            controls.disable();
        }
        let mut next = *self;
        let owned = zoom::navigate_with_plot(
            &mut controls,
            handoff::project_key(doc).with("viewport"),
            "curves",
            body,
            plot,
            &mut next.time,
            &mut next.values,
            zoom::Kind::Axes,
            selection,
            theme,
        );
        // A pressed knot, handle or brush keeps its original coordinate system
        // through release, even if a queued command or animation is in flight.
        if editing || !ui.is_enabled() {
            return false;
        }
        *self = next;
        owned
    }

    pub fn ruler(self, body: Rect) -> Ruler {
        let ([left, right], [start, end]) = project(self.time, body.left(), body.right());
        Ruler {
            snap_origin: 0.,
            left,
            right,
            visible: BeatRange { start, end },
        }
    }

    pub fn plot(self, body: Rect) -> Plot {
        self.ruler(body)
            .plot(body.top(), body.bottom(), Some(self.values))
    }
}

/// Clip only the projection. The navigation axes retain the entire window,
/// including negative offsets and empty margins on either side of the data.
fn project(axis: Axis, left: f32, right: f32) -> ([f32; 2], [f64; 2]) {
    let offset = f64::from(axis.offset);
    let span = f64::from(axis.visible);
    let data = [offset.max(0.), (offset + span).min(f64::from(axis.total))];
    let screen = data.map(|v| position(left, right, (v - offset) / span));
    (screen, data)
}

// Do the division and translation in source precision. Only the final screen
// coordinate is a logical pixel, including where the window cuts a segment.
fn position(a: f32, b: f32, fraction: f64) -> f32 {
    (f64::from(a) + fraction * (f64::from(b) - f64::from(a))) as f32
}

fn fraction(a: f32, b: f32, p: f32) -> f64 {
    ((f64::from(p) - f64::from(a)) / (f64::from(b) - f64::from(a))).clamp(0., 1.)
}

#[derive(Clone, Copy)]
pub(super) struct Plot {
    pub rect: Rect,
    pub visible: BeatRange,
    pub low: f64,
    pub high: f64,
}

impl Ruler {
    pub(super) fn plot(self, top: f32, bottom: f32, values: Option<Axis>) -> Plot {
        let ([top, bottom], [start, end]) = values
            .map(|axis| project(axis, top, bottom))
            .unwrap_or(([top, bottom], [0., 1.]));
        Plot {
            rect: Rect::from_min_max(pos2(self.left, top), pos2(self.right, bottom)),
            visible: self.visible,
            low: 1. - end,
            high: 1. - start,
        }
    }
}

impl Plot {
    pub fn width(self) -> f64 {
        self.visible.end - self.visible.start
    }

    pub fn x(self, beat: f64) -> f32 {
        position(
            self.rect.left(),
            self.rect.right(),
            (beat - self.visible.start) / self.width(),
        )
    }

    pub fn pos(self, beat: f64, value: f64) -> Pos2 {
        let y = (value - self.low) / (self.high - self.low);
        pos2(
            self.x(beat),
            position(self.rect.bottom(), self.rect.top(), y),
        )
    }

    pub fn sample(self, p: Pos2) -> Sample {
        let x = fraction(self.rect.left(), self.rect.right(), p.x);
        let y = fraction(self.rect.bottom(), self.rect.top(), p.y);
        Sample {
            beat: self.visible.start + self.width() * x,
            value: self.low + (self.high - self.low) * y,
        }
    }
}

/// The navigation origin is at the top. Curve values increase upwards.
pub(super) fn content(beat: f64, value: f64) -> Pos2 {
    pos2(beat as f32, (1. - value) as f32)
}

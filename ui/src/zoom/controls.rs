use super::{Axis, BAR, Command, Kind, View};
use crate::{
    cursor,
    theme::{State, TextRole, Theme},
};
use egui::{Align2, Context, Id, LayerId, Painter, Pos2, Rect, Response, Sense, Ui, Vec2, vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    Pan,
    Edge(usize, bool),
    Thumb(usize),
    Track(usize),
    Corner(Command),
}

impl Hit {
    pub fn wheel_axis(self) -> Option<crate::zoom_bindings::Axis> {
        match self {
            Self::Pan => None,
            Self::Edge(1, _) | Self::Thumb(1) | Self::Track(1) => {
                Some(crate::zoom_bindings::Axis::Vertical)
            }
            _ => Some(crate::zoom_bindings::Axis::Horizontal),
        }
    }

    pub fn cursor(self, ui: &Ui) {
        let kind = match self {
            Self::Pan => return,
            Self::Thumb(_) => cursor::Kind::Move,
            Self::Edge(0, _) => cursor::Kind::Stretch,
            Self::Edge(_, _) => cursor::Kind::Velocity,
            Self::Track(_) | Self::Corner(_) => cursor::Kind::Select,
        };
        cursor::control(ui, kind);
    }
}

#[derive(Clone, Copy)]
pub(super) struct Bar {
    i: usize,
    pub track: Rect,
    thumb: Rect,
    grip: f32,
    pub units_per_point: f32,
}

impl Bar {
    pub fn new(body: Rect, i: usize, axis: Axis) -> Self {
        let mut track = body;
        track.min[1 - i] = body.max[1 - i];
        track.max[1 - i] += BAR;
        let length = track.size()[i];
        // Reserve room for two grips and a pan target even for microscopic
        // ranges. The remainder maps linearly to content, including margins.
        let minimum = (length * 0.5).min(27.);
        let start = axis.offset.min(0.);
        let end = axis.total.max(axis.offset + axis.visible);
        let scale = (length - minimum) / (end - start);
        let mut thumb = track;
        thumb.min[i] += (axis.offset - start) * scale;
        thumb.max[i] = (thumb.min[i] + minimum + axis.visible * scale).min(track.max[i]);
        Self {
            i,
            track,
            thumb,
            grip: (thumb.size()[i] / 3.).min(10.),
            units_per_point: scale.recip(),
        }
    }

    pub fn hit(self, pos: Pos2) -> Hit {
        let i = self.i;
        if !self.thumb.contains(pos) {
            Hit::Track(i)
        } else if pos[i] <= self.thumb.min[i] + self.grip {
            Hit::Edge(i, true)
        } else if pos[i] >= self.thumb.max[i] - self.grip {
            Hit::Edge(i, false)
        } else {
            Hit::Thumb(i)
        }
    }

    pub fn jump(self, pos: Pos2) -> f32 {
        (pos[self.i] - self.thumb.center()[self.i]) * self.units_per_point
    }

    fn paint(self, ui: &Ui, axis: Axis, hot: Option<Hit>, pressed: bool, theme: &Theme) {
        let p = ui.painter_at(self.track);
        let i = self.i;
        let color = if pressed {
            theme.color(State::Pressed)
        } else {
            theme.color(State::Hover)
        };
        let active = hot == Some(Hit::Thumb(i));
        let fill = if active { color } else { theme.raised };
        let radius = theme.radius.min(4);
        p.rect_filled(self.track, 0, theme.bg);
        let mut thumb = self.thumb;
        thumb.min[1 - i] += 1.;
        thumb.max[1 - i] -= 1.;
        p.rect_filled(thumb, radius, fill);
        for leading in [true, false] {
            let mut edge = thumb;
            if leading {
                edge.max[i] = edge.min[i] + self.grip;
            } else {
                edge.min[i] = edge.max[i] - self.grip;
            }
            let hovered = hot == Some(Hit::Edge(i, leading));
            let bg = if hovered {
                theme.feedback()
            } else {
                theme.line
            };
            p.rect_filled(edge, radius, bg);
            let ink = theme.interaction_text(bg, theme.muted);
            let mut stroke = [edge.center(); 2];
            stroke[0][1 - i] -= 2.5;
            stroke[1][1 - i] += 2.5;
            p.line_segment(stroke, (self.grip.min(1.5), ink));
        }
        // While the thumb covers the track, the inset line still tells the
        // user where the actual domain lies and which way it is moving.
        let mut line = [thumb.center(); 2];
        let start = thumb.min[i] + self.grip;
        let scale = (thumb.size()[i] - 2. * self.grip) / axis.visible;
        line[0][i] = start + (-axis.offset).max(0.) * scale;
        line[1][i] = start + (axis.total - axis.offset).min(axis.visible) * scale;
        if line[1][i] > line[0][i] {
            let ink = if active {
                theme.feedback()
            } else {
                theme.muted
            };
            p.line_segment(line, (1.5, ink));
        }
    }
}

#[derive(Clone, Copy)]
struct Corner {
    rect: Rect,
    button: f32,
}

impl Corner {
    fn new(body: Rect, theme: &Theme) -> Self {
        let height = (theme.font + 10.).min(body.height());
        let width = (height * 4.8).min(body.width());
        let gap = Vec2::splat(4.).min(body.size() - vec2(width, height));
        let max = body.max - gap;
        Self {
            rect: Rect::from_min_max(max - vec2(width, height), max),
            button: height.min(width * 0.22),
        }
    }

    fn parts(self) -> [(Rect, Command); 3] {
        let mut left = self.rect;
        let mut right = self.rect;
        left.max.x = left.min.x + self.button;
        right.min.x = right.max.x - self.button;
        let label = Rect::from_min_max(left.right_top(), right.left_bottom());
        [
            (left, Command::Out),
            (right, Command::In),
            (label, Command::Reset),
        ]
    }

    fn paint(self, painter: &Painter, theme: &Theme, scale: f32, hot: Option<Hit>, pressed: bool) {
        painter.rect_filled(self.rect, theme.radius, theme.panel);
        for (rect, command) in self.parts() {
            let fill = if hot == Some(Hit::Corner(command)) {
                theme.color(if pressed {
                    State::Pressed
                } else {
                    State::Hover
                })
            } else {
                theme.raised
            };
            painter.rect_filled(rect, theme.radius, fill);
            let text = match command {
                Command::In => "+".to_owned(),
                Command::Out => "−".to_owned(),
                _ => format!("{:.0}%", scale * 100.),
            };
            let mut font = theme.font_id(TextRole::Value);
            let fit = rect.width() * 1.5 / text.chars().count() as f32;
            font.size = font.size.min(fit).min(rect.height() * 0.8).max(1.);
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                font,
                theme.interaction_text(fill, theme.text),
            );
        }
    }
}

// Callers need the new transform before drawing their content. Append the
// corner to the same clipped panel layer after drawing, below raised windows.
struct PaintCorners;

#[derive(Clone)]
struct Overlay {
    layer: LayerId,
    clip: Rect,
    corner: Corner,
    theme: Theme,
    scale: f32,
    hot: Option<Hit>,
    pressed: bool,
}

fn overlays(ctx: &Context) -> Id {
    Id::new(("zoom-corners", ctx.viewport_id()))
}

impl egui::Plugin for PaintCorners {
    fn debug_name(&self) -> &'static str {
        "Velto zoom controls"
    }

    fn setup(&mut self, ctx: &Context) {
        // The per-frame plugin list is already frozen on first use. The
        // built-in callback plugin can still paint this frame's overlay.
        ctx.on_end_pass("Velto zoom controls", std::sync::Arc::new(paint_corners));
    }
}

fn paint_corners(ui: &mut Ui) {
    let ctx = ui.ctx();
    let id = overlays(ctx);
    let entries = ctx.data_mut(|d| d.remove_temp::<Vec<Overlay>>(id));
    for item in entries.into_iter().flatten() {
        let p = ctx.layer_painter(item.layer).with_clip_rect(item.clip);
        item.corner
            .paint(&p, &item.theme, item.scale, item.hot, item.pressed);
    }
}

pub(super) struct Controls {
    bars: [Response; 2],
    corner: Option<Corner>,
}

impl Controls {
    pub fn new(ui: &Ui, id: Id, body: Rect, view: View, theme: &Theme) -> Self {
        let bars = [0, 1].map(|i| {
            let bar = Bar::new(body, i, view.axes[i]);
            ui.interact(bar.track, id.with(("zoom-bar", i)), Sense::click_and_drag())
        });
        let corner = (view.kind == Kind::Uniform).then(|| Corner::new(body, theme));
        if let Some(corner) = corner {
            ui.interact(corner.rect, id.with("zoom-corner"), Sense::click_and_drag());
        }
        Self { bars, corner }
    }

    pub fn hit(&self, pos: Pos2, body: Rect, view: View) -> Option<Hit> {
        for (i, response) in self.bars.iter().enumerate() {
            if response.interact_rect.contains(pos) {
                return Some(Bar::new(body, i, view.axes[i]).hit(pos));
            }
        }
        if let Some(corner) = self.corner {
            for (rect, command) in corner.parts() {
                if rect.contains(pos) {
                    return Some(Hit::Corner(command));
                }
            }
        }
        body.contains(pos).then_some(Hit::Pan)
    }

    pub fn reset(&self, i: usize, leading: bool) -> bool {
        crate::mouse::dispatch_at(&self.bars[i], crate::mouse::Target::Divider, (i, leading))
    }

    pub fn paint(
        &self,
        ui: &Ui,
        body: Rect,
        view: View,
        hot: Option<Hit>,
        pressed: bool,
        theme: &Theme,
    ) {
        for (i, axis) in view.axes.into_iter().enumerate() {
            Bar::new(body, i, axis).paint(ui, axis, hot, pressed, theme);
        }
        if let Some(corner) = self.corner {
            let ctx = ui.ctx();
            ctx.add_plugin(PaintCorners);
            let id = overlays(ctx);
            let overlay = Overlay {
                layer: ui.layer_id(),
                clip: ui.clip_rect().intersect(body),
                corner,
                theme: *theme,
                scale: view.scale(),
                hot,
                pressed,
            };
            ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Overlay>>(id).push(overlay));
        }
    }
}

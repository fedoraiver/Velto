//! Panel-local navigation. The caller owns the axes and uses the returned
//! transform for both painting and hit testing. Only gestures and easing live
//! in egui memory. Nothing here changes a project, selection or undo stack.
mod controls;
#[cfg(test)]
mod tests;
mod view;

use crate::{
    theme::{Theme, Transition},
    widgets, zoom_bindings,
};
use controls::{Bar, Controls, Hit};
use egui::{Context, Id, PointerButton, Pos2, Rect, Ui, Vec2, ViewportId};
use view::View;
use zoom_bindings::Wheel;

pub const BAR: f32 = 12.;

/// The visible interval is [offset, offset + visible] in content units.
/// It may extend beyond either end of the real domain [0, total].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Axis {
    pub total: f32,
    pub visible: f32,
    pub offset: f32,
    pub min_visible: f32,
    pub default_visible: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Axes,
    Uniform,
    Font,
}

#[derive(Clone, Copy)]
pub(crate) struct Navigation {
    pub kind: Kind,
    /// Extra travel on either side, in fractions of the visible span.
    pub pan_margin: f32,
}

impl From<Kind> for Navigation {
    fn from(kind: Kind) -> Self {
        Self {
            kind,
            pan_margin: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Command {
    In,
    Out,
    Fit,
    Selection,
    Reset,
    InX,
    OutX,
    InY,
    OutY,
    InBoth,
    OutBoth,
    ResetX,
    ResetY,
}

fn commands(panel: &str) -> Id {
    Id::new(("zoom-commands", panel))
}

pub(crate) fn queue(ctx: &Context, panel: &str, command: Command) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<Command>>(commands(panel))
            .push(command)
    });
    ctx.request_repaint();
}

#[derive(Clone, Copy)]
struct Motion {
    from: View,
    goal: View,
    shown: View,
    start: f64,
}

#[derive(Clone, Copy)]
struct Capture {
    hit: Hit,
    origin: Pos2,
    button: PointerButton,
    view: View,
    last: View,
    body: Rect,
    viewport: ViewportId,
    frame: u64,
    cancelled: bool,
}

impl Capture {
    fn moved(self, pos: Pos2) -> View {
        let delta = pos - self.origin;
        let mut view = self.view;
        match self.hit {
            Hit::Pan => view.pan(-delta, self.body.size()),
            Hit::Edge(i, leading) => {
                let bar = Bar::new(self.body, i, view.axes[i]);
                view.grip(i, leading, delta[i] * bar.units_per_point)
            }
            Hit::Thumb(i) => {
                let bar = Bar::new(self.body, i, view.axes[i]);
                view.axes[i].pan(delta[i] * bar.units_per_point);
                view
            }
            _ => view,
        }
    }

    fn clicked(self, controls: &Controls) -> View {
        let mut view = self.view;
        match self.hit {
            Hit::Edge(i, leading) if controls.reset(i, leading) => {
                let cmd = if i == 0 {
                    Command::ResetX
                } else {
                    Command::ResetY
                };
                view = view.command(cmd, None);
            }
            Hit::Track(i) if self.button == PointerButton::Primary => {
                let bar = Bar::new(self.body, i, view.axes[i]);
                view.axes[i].pan(bar.jump(self.origin));
            }
            Hit::Corner(command) if self.button == PointerButton::Primary => {
                view = view.command(command, None);
            }
            _ => {}
        }
        view
    }
}

#[derive(Clone, Default)]
struct State {
    motion: Option<Motion>,
    capture: Option<Capture>,
}

impl State {
    fn advance(&mut self, ui: &Ui, shown: View, goal: View, animate: bool) -> View {
        if !animate || shown == goal {
            self.motion = None;
            return goal;
        }
        let now = ui.input(|i| i.time);
        let mut motion = self.motion.filter(|m| m.goal == goal).unwrap_or(Motion {
            from: shown,
            goal,
            shown,
            start: now,
        });
        let t = Transition::Reorder.progress(now - motion.start);
        if t >= 1. {
            self.motion = None;
            return goal;
        }
        motion.shown = motion.from.interpolate(goal, t);
        self.motion = Some(motion);
        ui.ctx().request_repaint();
        motion.shown
    }
}

fn blocked(ui: &Ui, kind: Kind, body: Rect) -> bool {
    let ctx = ui.ctx();
    if !ui.is_enabled()
        || ui.input(widgets::pointer_cancelled)
        || egui::Popup::is_any_open(ctx)
        || ctx.any_popup_open()
        || ctx.memory(|m| m.top_modal_layer().is_some())
        || egui::DragAndDrop::has_any_payload(ctx)
    {
        return true;
    }
    // Source keeps its own text focus while zooming. An unrelated text or
    // numeric editor still takes precedence, including in a floating panel.
    ctx.text_edit_focused()
        && !(kind == Kind::Font
            && ctx
                .memory(|m| m.focused())
                .and_then(|id| ctx.read_response(id))
                .is_some_and(|r| r.layer_id == ui.layer_id() && r.interact_rect.intersects(body)))
}

fn child_input(ui: &Ui, kind: Kind) -> bool {
    if kind == Kind::Font {
        return false;
    }
    let ctx = ui.ctx();
    if ctx.output(|o| {
        o.mutable_text_under_cursor || o.cursor_icon == egui::CursorIcon::ResizeHorizontal
    }) {
        return true;
    }
    let hovered = ctx.interaction_snapshot(|s| s.hovered.clone());
    hovered
        .iter()
        .any(|&id| egui::TextEdit::load_state(ctx, id).is_some())
}

fn anchor(hit: Hit, pos: Pos2, body: Rect) -> Vec2 {
    let offset = body.clamp(pos) - body.min;
    let mut pivot = egui::vec2(offset.x / body.width(), offset.y / body.height());
    match hit {
        Hit::Edge(i, _) | Hit::Thumb(i) | Hit::Track(i) => pivot[1 - i] = 0.5,
        Hit::Corner(_) => pivot = Vec2::splat(0.5),
        Hit::Pan => {}
    }
    pivot
}

/// Draw the bars below and to the right of body. Return true from a
/// navigation press through its release, including outside the original hit.
/// Call before processing content gestures or an enclosing scroll area.
#[allow(clippy::too_many_arguments)]
pub(crate) fn navigate(
    ui: &mut Ui,
    id: Id,
    panel: &str,
    body: Rect,
    x: &mut Axis,
    y: &mut Axis,
    navigation: impl Into<Navigation>,
    selection: Option<Rect>,
    theme: &Theme,
) -> bool {
    navigate_with_plot(
        ui, id, panel, body, body, x, y, navigation, selection, theme,
    )
}

/// A panel can have several plots sharing one set of scrollbars. Keep the
/// wheel pivot and scroll distance relative to the plot under the pointer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn navigate_with_plot(
    ui: &mut Ui,
    id: Id,
    panel: &str,
    body: Rect,
    plot: Rect,
    x: &mut Axis,
    y: &mut Axis,
    navigation: impl Into<Navigation>,
    selection: Option<Rect>,
    theme: &Theme,
) -> bool {
    let ctx = ui.ctx();
    let state_id = id.with("zoom-input");
    if !body.is_positive() || !body.is_finite() || !ui.is_visible() || ui.is_sizing_pass() {
        return false;
    }
    let Navigation { kind, pan_margin } = navigation.into();
    let Some(mut shown) = View::new(*x, *y, kind) else {
        return false;
    };
    shown = shown.with_pan_margin(pan_margin);
    let mut state = ctx
        .data_mut(|d| d.remove_temp::<State>(state_id))
        .unwrap_or_default();
    let animate = theme.transitions_enabled(ui);
    state.motion = state.motion.filter(|m| m.shown.matches(shown));
    let mut goal = state.motion.map_or(shown, |m| m.goal);
    if !animate {
        shown = goal;
    }
    let controls = (kind != Kind::Font).then(|| Controls::new(ui, id, body, shown, theme));
    let hit_at = |pos: Pos2| {
        if !ui.clip_rect().contains(pos) || ctx.layer_id_at(pos) != Some(ui.layer_id()) {
            return None;
        }
        match &controls {
            Some(c) => c.hit(pos, body, shown),
            None => body.contains(pos).then_some(Hit::Pan),
        }
    };
    let frame = ctx.cumulative_frame_nr();
    let viewport = ctx.viewport_id();
    let blocked = blocked(ui, kind, body);
    let busy = ctx.dragged_id().is_some() || ctx.drag_stopped_id().is_some();
    let (pos, origin, pressed, down, released) = ui.input(|i| {
        let p = &i.pointer;
        (
            p.interact_pos(),
            p.press_origin().or(p.interact_pos()),
            p.any_pressed(),
            p.any_down(),
            p.any_released(),
        )
    });
    let hover = ctx
        .pointer_hover_pos()
        .and_then(|p| hit_at(p).map(|hit| (p, hit)));
    let mut capture = state
        .capture
        .take()
        .filter(|c| c.viewport == viewport && frame <= c.frame + 1 && c.view.kind == kind);
    let mut owned = false;
    if !blocked
        && capture.is_none()
        && !busy
        && pressed
        && let Some(origin) = origin
        && let Some(hit) = hit_at(origin)
        && kind != Kind::Font
    {
        // A business gesture must see a stationary viewport from its first
        // press. A navigation drag also starts from the last painted frame.
        goal = shown;
        let button = match hit {
            Hit::Pan if child_input(ui, kind) => None,
            Hit::Pan => zoom_bindings::pan(ctx, panel),
            _ => [PointerButton::Primary, PointerButton::Secondary]
                .into_iter()
                .find(|&b| ui.input(|i| i.pointer.button_pressed(b))),
        };
        if let Some(button) = button.filter(|&b| ui.input(|i| i.pointer.button_pressed(b))) {
            capture = Some(Capture {
                hit,
                origin,
                button,
                view: shown,
                last: shown,
                body,
                viewport,
                frame,
                cancelled: false,
            });
        }
    }
    let mut hot = None;
    if let Some(mut drag) = capture {
        owned = true;
        drag.cancelled |= blocked
            || drag.body != body
            || !drag.last.matches(shown)
            || (pressed && drag.frame != frame);
        let (held, up, clicked) = ui.input(|i| {
            let p = &i.pointer;
            (
                p.button_down(drag.button),
                p.button_released(drag.button),
                p.button_clicked(drag.button),
            )
        });
        if drag.cancelled {
            goal = shown;
        } else if clicked
            && let Some(c) = &controls
            && pos.and_then(hit_at) == Some(drag.hit)
        {
            goal = drag.clicked(c);
        } else if (held || up)
            && (drag.hit == Hit::Pan || drag.button == PointerButton::Primary)
            && let Some(pos) = pos
        {
            shown = drag.moved(pos);
            goal = shown;
        }
        if drag.hit == Hit::Pan {
            // Navigation owns the final delta, but only a held pan owns the cursor.
            if held {
                crate::cursor::pan_capture(ui, drag.button, drag.cancelled);
            }
            if !blocked && (!held || drag.cancelled) {
                hot = hover.and_then(|(pos, _)| controls.as_ref()?.hit(pos, body, shown));
            }
        } else if !drag.cancelled {
            hot = Some(drag.hit);
        }
        if held {
            drag.frame = frame;
            drag.last = shown;
            state.capture = Some(drag);
        }
    } else if !blocked && !busy && !down && !pressed {
        let pending = ctx
            .data_mut(|d| d.remove_temp::<Vec<Command>>(commands(panel)))
            .unwrap_or_default();
        for command in pending {
            goal = goal.command(command, selection);
            owned = true;
        }
        if !released
            && let Some((pos, hit)) = hover
            && (hit != Hit::Pan || !child_input(ui, kind))
        {
            hot = (hit != Hit::Pan).then_some(hit);
            let area = if hit == Hit::Pan && plot.is_positive() {
                plot
            } else {
                body
            };
            let mut reference = shown;
            for wheel in zoom_bindings::wheel(ctx, panel, kind, hit.wheel_axis()) {
                match wheel {
                    Wheel::Zoom(factors) => {
                        goal = goal.wheel(reference, factors, anchor(hit, pos, area));
                        owned = true;
                    }
                    Wheel::Pan(delta) if kind != Kind::Font => {
                        goal = goal.pan(delta, area.size());
                        owned = true;
                    }
                    Wheel::Pan(_) => {}
                }
                reference = goal;
            }
        }
    }
    let view = state.advance(ui, shown, goal, animate);
    if let Some(hit) = hot {
        hit.cursor(ui);
    }
    if let Some(c) = controls {
        let pressed = state.capture.is_some_and(|drag| !drag.cancelled);
        c.paint(ui, body, view, hot, pressed, theme);
    }
    ctx.data_mut(|d| d.insert_temp(state_id, state));
    [*x, *y] = view.content().axes;
    owned
}

//! Resolve navigation against the hovered surface, independently of keyboard focus.
mod editor;
#[cfg(test)]
mod tests;

use crate::{
    Action,
    actions::Keymap,
    preferences::Desktop,
    tr,
    zoom::{Command, Kind},
};
pub(crate) use editor::editor;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Axis {
    Horizontal,
    Vertical,
}
use egui::{Context, Event, Id, MouseWheelUnit, PointerButton, Vec2, vec2};
use std::{collections::HashMap, sync::Arc};
use velto_protocol::{
    keyboard::zoom::{self, Gesture, Input, Operation, Operation::*},
    mouse::Modifiers,
};

pub(crate) fn command(action: Action) -> Option<Command> {
    Some(match action {
        Action::ZoomIn => Command::In,
        Action::ZoomOut => Command::Out,
        Action::Fit => Command::Fit,
        Action::ZoomSelection => Command::Selection,
        Action::ZoomReset => Command::Reset,
        Action::ZoomInX => Command::InX,
        Action::ZoomOutX => Command::OutX,
        Action::ZoomInY => Command::InY,
        Action::ZoomOutY => Command::OutY,
        Action::ZoomInBoth => Command::InBoth,
        Action::ZoomOutBoth => Command::OutBoth,
        Action::ZoomResetX => Command::ResetX,
        Action::ZoomResetY => Command::ResetY,
        _ => return None,
    })
}

type Winners = Arc<[(Gesture, Operation)]>;

#[derive(Clone, Default)]
struct Prepared {
    rows: Keymap,
    reverse: bool,
    surfaces: HashMap<Id, Winners>,
}

fn state(ctx: &Context) -> Id {
    Id::new(("zoom_bindings", ctx.viewport_id()))
}

pub(crate) fn prepare(ctx: &Context, desktop: &Desktop) {
    let id = state(ctx);
    ctx.data_mut(|data| {
        let prepared = data.get_temp_mut_or_default::<Prepared>(id);
        if prepared.rows != desktop.zoom_bindings {
            prepared.rows.clone_from(&desktop.zoom_bindings);
            prepared.surfaces.clear();
        }
        prepared.reverse = desktop.gestures.reverse_zoom;
    });
}

fn target(kind: Kind, hover: Option<Axis>) -> &'static str {
    match (kind, hover) {
        (_, None) | (Kind::Font, _) => "content",
        (Kind::Uniform, _) => "zoom_control",
        (_, Some(Axis::Horizontal)) => "horizontal_bar",
        (_, Some(Axis::Vertical)) => "vertical_bar",
    }
}

fn effective(ctx: &Context, panel: &str, kind: Kind, hover: Option<Axis>) -> (Winners, bool) {
    let target = target(kind, hover);
    let id = state(ctx);
    let key = Id::new((panel, kind == Kind::Font, target));
    ctx.data_mut(|data| {
        let prepared = data.get_temp_mut_or_default::<Prepared>(id);
        let winners = prepared.surfaces.entry(key).or_insert_with(|| {
            zoom::resolve(&prepared.rows, panel, target, |op| match op {
                Scroll | ScrollX | ScrollY => kind != Kind::Font,
                Pan => kind != Kind::Font && hover.is_none(),
                ZoomControl => kind != Kind::Font && hover.is_some(),
                _ => true,
            })
            .into()
        });
        (winners.clone(), prepared.reverse)
    })
}

fn modifiers(m: egui::Modifiers) -> Modifiers {
    Modifiers {
        ctrl: m.command || m.ctrl,
        alt: m.alt,
        shift: m.shift,
    }
}

fn button(input: Input) -> Option<PointerButton> {
    Some(match input {
        Input::DragLeft => PointerButton::Primary,
        Input::DragMiddle => PointerButton::Middle,
        Input::DragRight => PointerButton::Secondary,
        _ => return None,
    })
}

/// The viewport owns the chosen button from this press through release.
pub(crate) fn pan(ctx: &Context, panel: &str) -> Option<PointerButton> {
    let (winners, _) = effective(ctx, panel, Kind::Axes, None);
    ctx.input(|i| {
        let press = i.events.iter().find_map(|event| match event {
            Event::PointerButton {
                button,
                pressed: true,
                modifiers,
                ..
            } => Some((*button, *modifiers)),
            _ => None,
        });
        let mods = modifiers(press.map_or(i.modifiers, |(_, m)| m));
        winners.iter().find_map(|(gesture, _)| {
            let button = button(gesture.input)?;
            (gesture.modifiers == mods && press.is_none_or(|(b, _)| b == button)).then_some(button)
        })
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wheel {
    /// Logical points, positive towards increasing content offsets.
    Pan(Vec2),
    /// Multipliers, with one on any unchanged axis.
    Zoom(Vec2),
}

// Accumulate a frame in logical points. Applying the exponential once makes
// zoom independent of event batching and bounds even a burst of page steps.
enum Distance {
    Pan(Vec2),
    Zoom(Vec2),
}

fn motion(operation: Operation, kind: Kind, hover: Option<Axis>, delta: Vec2) -> Distance {
    // Some platforms already put the Shift-wheel distance on the x axis.
    let distance = if delta.y != 0. { delta.y } else { delta.x };
    match operation {
        Scroll => return Distance::Pan(-delta),
        ScrollX => return Distance::Pan(vec2(-distance, 0.)),
        ScrollY => return Distance::Pan(vec2(0., -distance)),
        Pan => unreachable!("Drag bindings cannot match wheel events"),
        _ => {}
    }
    let axis = match (kind, operation) {
        (Kind::Uniform, _) | (Kind::Axes, ZoomBoth) => None,
        (Kind::Axes, ZoomControl) => hover,
        (Kind::Axes, ZoomY) => Some(Axis::Vertical),
        _ => Some(Axis::Horizontal),
    };
    Distance::Zoom(match axis {
        Some(Axis::Horizontal) => vec2(distance, 0.),
        Some(Axis::Vertical) => vec2(0., distance),
        None => vec2(distance, distance),
    })
}

const POINTS_PER_E_FOLD: f32 = 240.;

pub(crate) fn wheel(ctx: &Context, panel: &str, kind: Kind, hover: Option<Axis>) -> Option<Wheel> {
    let (winners, reverse) = effective(ctx, panel, kind, hover);
    let page = ctx.content_rect().size();
    ctx.input_mut(|i| {
        let mut result = None;
        let mut consumed_scroll = false;
        let current = i.modifiers;
        i.events.retain(|event| {
            let (input, delta, mods) = match event {
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    phase,
                } if *phase != egui::TouchPhase::Cancel => {
                    let points = match unit {
                        MouseWheelUnit::Point => *delta,
                        MouseWheelUnit::Line => *delta * 40.,
                        MouseWheelUnit::Page => *delta * page,
                    };
                    (Input::Wheel, points, *modifiers)
                }
                Event::Zoom(factor) if *factor > 0. => (
                    Input::Pinch,
                    vec2(0., factor.ln() * POINTS_PER_E_FOLD),
                    current,
                ),
                _ => return true,
            };
            if !delta.is_finite() || delta == Vec2::ZERO {
                return true;
            }
            let gesture = Gesture {
                input,
                modifiers: modifiers(mods),
            };
            let Some(&(_, op)) = winners.iter().find(|(key, _)| *key == gesture) else {
                return true;
            };
            let next = motion(op, kind, hover, delta);
            result = Some(match (result.take(), next) {
                (None, value) => value,
                (Some(Distance::Pan(a)), Distance::Pan(b)) => Distance::Pan(a + b),
                (Some(Distance::Zoom(a)), Distance::Zoom(b)) => Distance::Zoom(a + b),
                _ => return true,
            });
            consumed_scroll |= input == Input::Wheel;
            false
        });
        if consumed_scroll
            && !i
                .events
                .iter()
                .any(|e| matches!(e, Event::MouseWheel { .. }))
        {
            // ScrollArea also reads egui's aggregate after the raw event is gone.
            i.smooth_scroll_delta = Vec2::ZERO;
        }
        result.map(|distance| match distance {
            Distance::Pan(delta) => Wheel::Pan(delta),
            Distance::Zoom(delta) => {
                let factor = |d: f32| (d / POINTS_PER_E_FOLD).clamp(-4., 4.).exp();
                let delta = if reverse { -delta } else { delta };
                Wheel::Zoom(vec2(factor(delta.x), factor(delta.y)))
            }
        })
    })
}

fn gesture_name(gesture: Gesture, zh: bool) -> String {
    let m = gesture.modifiers;
    let label = zoom::INPUTS
        .iter()
        .find(|i| i.0 == gesture.input)
        .unwrap()
        .2;
    format!(
        "{}{}{}{}",
        if m.ctrl { "Ctrl+" } else { "" },
        if m.alt { "Alt+" } else { "" },
        if m.shift { "Shift+" } else { "" },
        tr(zh, label)
    )
}

pub(crate) fn hint(
    ctx: &Context,
    panel: &str,
    kind: Kind,
    hover: Option<Axis>,
    zh: bool,
) -> String {
    let (winners, _) = effective(ctx, panel, kind, hover);
    winners
        .iter()
        .map(|&(gesture, op)| {
            let name = match (kind, op) {
                (Kind::Uniform, ZoomX | ZoomY | ZoomBoth | ZoomControl) => "Zoom uniformly",
                (Kind::Font, _) => "Zoom text",
                (_, ZoomControl) if hover == Some(Axis::Vertical) => "Zoom vertically",
                (_, ZoomControl) => "Zoom horizontally",
                _ => zoom::COMMANDS.iter().find(|c| c.0 == op).unwrap().2,
            };
            format!("{}   {}", gesture_name(gesture, zh), tr(zh, name))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

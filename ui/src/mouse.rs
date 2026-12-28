//! One release belongs to one widget in one viewport. Widgets supply object
//! identity and coordinates, the window supplies bindings and permissions.
mod editor;
#[cfg(test)]
mod tests;
pub(crate) use editor::editor;
pub(crate) use velto_protocol::mouse::Target;

use crate::{
    Action, Desktop, Studio,
    actions::{self, Binding},
    custom_panels,
    extensions::Extensions,
    tap_tempo,
};
use egui::{Context, Id, PointerButton, Response};
use serde_json::{Value, json};
use std::{fmt::Debug, hash::Hash};
use velto_protocol::mouse::{self, Gesture, Modifiers};

#[derive(Clone)]
struct Click {
    window: String,
    revision: u64,
    previous: Option<Id>,
    winners: Vec<(Target, Binding, Gesture)>,
}

#[derive(Clone, Default)]
struct Window {
    press: Option<u64>,
    previous: Option<Id>,
    click: Option<Click>,
    queued: Option<Invocation>,
}

#[derive(Clone)]
struct Invocation {
    window: String,
    target: Target,
    binding: Binding,
    object: Value,
}

fn state(ctx: &Context) -> Id {
    Id::new(("mouse_bindings", ctx.viewport_id()))
}

fn arguments(ext: &Extensions, binding: &Binding) -> Option<Value> {
    let entry = ext.registry.iter().find(|a| a["id"] == binding.command)?;
    let args = if binding.args.is_null() {
        ext.arguments_for(entry)?
    } else {
        binding.args.clone()
    };
    custom_panels::valid_arguments(entry, &args).then_some(args)
}

fn available(ext: &Extensions, binding: &Binding, view: &Value) -> bool {
    if !ext.available(&binding.command, view) {
        return false;
    }
    if actions::resolve(&binding.command).is_some_and(|a| a != Action::TapTempo) {
        binding.args.is_null() || binding.args.as_object().is_some_and(|o| o.is_empty())
    } else {
        arguments(ext, binding).is_some()
    }
}

pub(crate) fn prepare(
    ctx: &Context,
    desktop: &Desktop,
    ext: &Extensions,
    view: &Value,
    blocked: bool,
) {
    let (clicked, released, pressed, modifiers) = ctx.input(|i| {
        (
            i.pointer.button_clicked(PointerButton::Primary),
            i.pointer.any_released(),
            i.pointer.primary_pressed(),
            i.modifiers,
        )
    });
    let id = state(ctx);
    let blocked = blocked || view["windowFocus"] != true || ctx.text_edit_focused();
    let revision = view["revision"].as_u64().unwrap_or_default();
    let Some(previous) = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Window>(id);
        state.click = None;
        state.queued = None;
        if blocked || (released && !clicked) {
            *state = Window::default();
            return None;
        }
        if pressed {
            state.press = Some(revision);
        }
        if !clicked {
            return None;
        }
        let previous = state.previous.take();
        (state.press.take() == Some(revision)).then_some(previous)
    }) else {
        return;
    };
    let modifiers = Modifiers {
        ctrl: modifiers.ctrl || modifiers.command,
        shift: modifiers.shift,
        alt: modifiers.alt,
    };
    let mut view = view.clone();
    // Knobs and other focusable controls can own keyboard focus without editing text.
    view["textInputFocus"] = json!(false);
    let winners = mouse::CATALOG
        .iter()
        .filter_map(|&(target, ..)| {
            let (b, gesture) = mouse::resolve(
                &desktop.mouse_bindings,
                &view,
                target,
                modifiers,
                |binding, context| available(ext, binding, context),
            )?;
            Some((target, b.clone(), gesture))
        })
        .collect();
    let click = Click {
        window: view["window"].as_str().unwrap_or_default().to_owned(),
        revision,
        previous,
        winners,
    };
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).click = Some(click));
}

/// Return true only for the target's own action. Other actions are routed to
/// Studio once the panel has finished borrowing its editor state.
pub(crate) fn dispatch(response: &Response, target: Target) -> bool {
    dispatch_at(response, target, ())
}

pub(crate) fn dispatch_at(response: &Response, target: Target, object: impl Hash + Debug) -> bool {
    hit(response, target, object, Value::Null)
}

pub(crate) fn hit(
    response: &Response,
    target: Target,
    object: impl Hash + Debug,
    mut mouse: Value,
) -> bool {
    if !response.enabled()
        || !response.clicked_by(PointerButton::Primary)
        || response.dragged()
        || response.drag_stopped()
        || response.ctx.text_edit_focused()
    {
        return false;
    }
    let Some(pos) = response.interact_pointer_pos() else {
        return false;
    };
    let ctx = &response.ctx;
    let id = state(ctx);
    let Some(click) = ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).click.take()) else {
        return false;
    };
    let Some((_, binding, gesture)) = click.winners.into_iter().find(|w| w.0 == target) else {
        return false;
    };
    let identity = response.id.with((
        click.revision,
        target,
        object,
        &binding.id,
        &binding.command,
        gesture.modifiers,
    ));
    let double = response.double_clicked() && click.previous == Some(identity);
    if !double {
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).previous = Some(identity));
    }
    if gesture.double != double || response.triple_clicked() {
        return false;
    }
    let local = mouse::local(&binding.command).is_some();
    if !local || matches!(target, Target::MidiClip | Target::MediaClip) {
        mouse["x"] = json!(pos.x);
        mouse["y"] = json!(pos.y);
        let run = Invocation {
            window: click.window,
            target,
            binding,
            object: mouse,
        };
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).queued = Some(run));
    }
    local
}

impl Studio {
    pub(crate) fn finish_mouse(
        &mut self,
        ctx: &Context,
        doc: &crate::Document,
        action: &mut Option<Action>,
        request: Option<Value>,
    ) -> Option<Value> {
        let id = state(ctx);
        let Some(run) = ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).queued.take())
        else {
            return request;
        };
        let Some(view) = self.views.iter().find(|v| v["window"] == run.window) else {
            return request;
        };
        match mouse::local(&run.binding.command) {
            Some(Target::MidiClip) => *action = Some(Action::Piano),
            Some(Target::MediaClip) => {
                *action = Some(Action::Inspector);
                self.clip_editor.reveal = run.object["clip_uid"].as_str().map(str::to_owned);
            }
            _ => {
                let mut view = view.clone();
                view["textInputFocus"] = json!(false);
                view["mouseTarget"] = json!(run.target.id());
                view["mouse"] = run.object;
                if !available(&self.extensions, &run.binding, &view) {
                    return None;
                }
                if let Some(local) =
                    actions::resolve(&run.binding.command).filter(|&a| a != Action::TapTempo)
                {
                    // A rebound single click may arrive before the engine has selected
                    // this placement. Never apply an edit to the previously focused clip.
                    if matches!(
                        run.target,
                        Target::MidiClip
                            | Target::MediaClip
                            | Target::EmptyLane
                            | Target::TrackName
                    ) && matches!(
                        local,
                        Action::Delete
                            | Action::DeleteClip
                            | Action::Duplicate
                            | Action::SplitClip
                            | Action::ToggleMute
                            | Action::ToggleSolo
                            | Action::OctaveUp
                            | Action::OctaveDown
                            | Action::Up
                            | Action::Down
                            | Action::Quantize
                            | Action::AddClip
                    ) {
                        let mut target = self.state.clone();
                        target.track = view["mouse"]["track"].as_str().map(str::to_owned);
                        target.clip = view["mouse"]["clip"].as_str().map(str::to_owned);
                        return self.execute_at(local, doc, ctx, Some(&target));
                    }
                    *action = Some(local);
                } else {
                    let args = arguments(&self.extensions, &run.binding)?;
                    let mut command = json!({"id":run.binding.command,"arguments":args});
                    tap_tempo::stamp(ctx, &view, &mut command, false);
                    // Keep press timing, but stamp the exact hit rather than last frame's hover.
                    command["ui"] = view;
                    self.extensions.pending = Some(command);
                }
                return None;
            }
        }
        request
    }
}

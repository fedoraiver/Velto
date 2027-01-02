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
use velto_protocol::mouse::{self, Button, Gesture, Modifiers};

#[derive(Clone)]
struct Click {
    window: String,
    revision: u64,
    button: PointerButton,
    modifiers: Modifiers,
    previous: Option<(Id, bool)>,
    winners: Vec<(Target, Binding, Gesture)>,
}

#[derive(Clone, Default)]
struct Window {
    press: Option<(Id, bool)>,
    previous: Option<(Id, bool)>,
    click: Option<Click>,
    queued: Option<Invocation>,
    ruler_hints: std::collections::BTreeMap<Action, [String; 2]>,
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
    if custom_panels::local_action(&binding.command).is_some() {
        binding.args.is_null() || binding.args.as_object().is_some_and(|o| o.is_empty())
    } else {
        arguments(ext, binding).is_some()
    }
}

fn eligible(
    ext: &Extensions,
    binding: &Binding,
    target: Target,
    view: &Value,
    context: &Value,
) -> bool {
    // The resolver passes only "when" keys in context. The full view also
    // knows whether a local marquee or the session clip can be cleared.
    let can_deselect = view["canDeselectClip"] == true;
    (!target.is_ruler() || binding.command != Action::Deselect.id() || can_deselect)
        && available(ext, binding, context)
}

// An embedded viewport shares the main window's input pass. The ruler still
// belongs to Arrangement even if a docked editor has keyboard focus.
fn ruler_view<'a>(desktop: &Desktop, view: &'a Value) -> std::borrow::Cow<'a, Value> {
    if view["window"] == "main"
        && desktop
            .workspace
            .windows
            .iter()
            .any(|w| w.panel == crate::layout::Panel::Arrangement)
    {
        let mut view = view.clone();
        view["window"] = json!("detached:arrangement");
        view["panel"] = json!("arrangement");
        view["arrangementFocus"] = json!(true);
        view["pianoRollFocus"] = json!(false);
        return std::borrow::Cow::Owned(view);
    }
    std::borrow::Cow::Borrowed(view)
}

pub(crate) fn ruler_hint(ctx: &Context, action: Action, keys: String, zh: bool) -> String {
    let id = state(ctx);
    let mouse = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Window>(id)
            .ruler_hints
            .get(&action)
            .cloned()
            .unwrap_or_default()
    });
    ["Ruler", "Loop band"]
        .into_iter()
        .zip(mouse)
        .filter(|(_, gesture)| !gesture.is_empty())
        .map(|(label, gesture)| format!("{} · {gesture}", crate::tr(zh, label)))
        .chain([keys])
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}

/// A competing desktop or trusted action can own the same button and modifiers.
pub(crate) fn local_hint(
    desktop: &Desktop,
    ext: &Extensions,
    view: &Value,
    target: Target,
) -> String {
    mouse_hint(desktop, ext, view, target, |command| target.owns(command))
}

fn mouse_hint(
    desktop: &Desktop,
    ext: &Extensions,
    view: &Value,
    target: Target,
    matches: impl Fn(&str) -> bool,
) -> String {
    desktop
        .mouse_bindings
        .iter()
        .filter(|b| matches(&b.command))
        .filter_map(|binding| {
            let gesture = mouse::parse(&binding.key)?;
            let (winner, _) = mouse::resolve_button(
                &desktop.mouse_bindings,
                view,
                target,
                gesture.button,
                gesture.modifiers,
                |b, context| eligible(ext, b, target, view, context),
            )?;
            std::ptr::eq(winner, binding).then_some(binding.key.as_str())
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

// A press on a search result also ends text editing. Remember which field
// owned focus so the first click of a double click can reach that list only.
pub(crate) fn catalog_search(response: &Response) {
    if response.has_focus() {
        response
            .ctx
            .data_mut(|d| d.insert_temp(state_id(response.id), true));
    }
}

fn state_id(field: Id) -> Id {
    field.with("plugin-catalog-search")
}

pub(crate) fn prepare(
    ctx: &Context,
    desktop: &Desktop,
    ext: &Extensions,
    view: &Value,
    blocked: bool,
) {
    crate::zoom_bindings::prepare(ctx, desktop);
    let (pressed, clicked, cancelled, modifiers) = ctx.input(|i| {
        let buttons = [PointerButton::Primary, PointerButton::Secondary];
        let pressed = buttons.into_iter().find(|&b| i.pointer.button_pressed(b));
        let clicked = buttons.into_iter().find(|&b| i.pointer.button_clicked(b));
        let modifiers = i
            .events
            .iter()
            .rev()
            .find_map(|event| match event {
                egui::Event::PointerButton { modifiers, .. } => Some(*modifiers),
                _ => None,
            })
            .unwrap_or(i.modifiers);
        (
            pressed,
            clicked,
            crate::widgets::pointer_cancelled(i)
                || (i.pointer.any_released() && clicked.is_none())
                || (i.pointer.any_pressed() && pressed.is_none())
                || (i.pointer.primary_down() && i.pointer.secondary_down()),
            Modifiers {
                ctrl: modifiers.ctrl || modifiers.command,
                shift: modifiers.shift,
                alt: modifiers.alt,
            },
        )
    });
    let id = state(ctx);
    let editing = ctx.text_edit_focused();
    let from_search = editing
        && ctx
            .memory(|m| m.focused())
            .is_some_and(|field| ctx.data(|d| d.get_temp::<bool>(state_id(field))) == Some(true));
    let blocked = blocked
        || cancelled
        || view["windowFocus"] != true
        || view["terminalFocus"] != false
        || (editing && !from_search)
        || (view["textInputFocus"] == true && !ctx.egui_wants_keyboard_input());
    let revision = view["revision"].as_u64().unwrap_or_default();
    // The selection or the bindings can change while a menu is open.
    if !blocked && (clicked == Some(PointerButton::Secondary) || egui::Popup::is_any_open(ctx)) {
        let mut ruler = ruler_view(desktop, view);
        if ruler["textInputFocus"] != false {
            ruler.to_mut()["textInputFocus"] = json!(false);
        }
        let hints = [Action::Deselect, Action::ResetLoopRange]
            .into_iter()
            .map(|action| {
                let hints = [Target::ArrangementRuler, Target::ArrangementLoopBand]
                    .map(|target| mouse_hint(desktop, ext, &ruler, target, |id| id == action.id()));
                (action, hints)
            })
            .collect();
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).ruler_hints = hints);
    }
    let identity = |button: PointerButton| {
        Id::new((
            button as u8,
            modifiers,
            revision,
            view["window"].as_str(),
            view["tool"].as_str(),
            view["track"].as_str(),
            view["clip"].as_str(),
        ))
    };
    let Some((button, previous, catalog_only)) = ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Window>(id);
        state.click = None;
        state.queued = None;
        if blocked {
            *state = Window::default();
            return None;
        }
        if let Some(button) = pressed {
            state.press = Some((identity(button), from_search));
        }
        let button = clicked?;
        let previous = state.previous.take();
        let (press, catalog_only) = state.press.take()?;
        (press == identity(button)).then_some((button, previous, catalog_only || from_search))
    }) else {
        return;
    };
    let mut view = view.clone();
    // Knobs and other focusable controls can own keyboard focus without editing text.
    view["textInputFocus"] = json!(false);
    let ruler = ruler_view(desktop, &view);
    let winners = mouse::CATALOG
        .iter()
        .filter_map(|&(target, ..)| {
            if catalog_only && target != Target::PluginCatalog {
                return None;
            }
            let context = if target.is_ruler() {
                ruler.as_ref()
            } else {
                &view
            };
            let (b, gesture) = mouse::resolve_button(
                &desktop.mouse_bindings,
                context,
                target,
                if button == PointerButton::Primary {
                    Button::Left
                } else {
                    Button::Right
                },
                modifiers,
                |binding, keys| eligible(ext, binding, target, context, keys),
            )?;
            Some((target, b.clone(), gesture))
        })
        .collect();
    let click = Click {
        window: view["window"].as_str().unwrap_or_default().to_owned(),
        revision,
        button,
        modifiers,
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
    mouse: Value,
) -> bool {
    route(response, target, object, mouse, false) == Dispatch::Local
}

/// A pending double click and a queued action both own the release. Neither
/// should open a context menu or run the old right-click erase preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dispatch {
    Unbound,
    Pending,
    Consumed,
    Local,
    ResetLoop,
    LegacyErase,
}

pub(crate) fn route(
    response: &Response,
    target: Target,
    object: impl Hash + Debug,
    mut mouse: Value,
    right_erase: bool,
) -> Dispatch {
    if !response.enabled()
        || !(response.clicked_by(PointerButton::Primary)
            || response.clicked_by(PointerButton::Secondary))
        || response.dragged()
        || response.drag_stopped()
        || response.ctx.text_edit_focused()
    {
        return Dispatch::Unbound;
    }
    let Some(pos) = response.interact_pointer_pos() else {
        return Dispatch::Unbound;
    };
    let ctx = &response.ctx;
    let id = state(ctx);
    let Some(click) = ctx.data_mut(|d| d.get_temp_mut_or_default::<Window>(id).click.take()) else {
        return Dispatch::Unbound;
    };
    let winner = click.winners.into_iter().find(|w| w.0 == target);
    let erase = right_erase
        && click.button == PointerButton::Secondary
        && click.modifiers == Modifiers::default();
    if winner.is_none() && !erase {
        return Dispatch::Unbound;
    }
    if click.button == PointerButton::Secondary {
        egui::Popup::close_id(ctx, egui::Popup::default_response_id(response));
    }
    let identity = response.id.with((
        click.revision,
        &click.window,
        target,
        object,
        winner
            .as_ref()
            .map(|(_, b, gesture)| (&b.id, &b.command, gesture)),
    ));
    // Egui counts clicks across buttons and objects. A global triple may
    // actually be the second click on this note, or the first on another.
    let previous = click.previous.filter(|(last, _)| {
        *last == identity
            && (response.double_clicked_by(click.button)
                || response.triple_clicked_by(click.button))
    });
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Window>(id).previous = Some((identity, previous.is_some()))
    });
    let double = winner
        .as_ref()
        .is_some_and(|(_, _, gesture)| gesture.double);
    if double && previous.is_none() {
        return Dispatch::Pending;
    }
    if previous.is_some_and(|(_, completed)| completed || !double) {
        return Dispatch::Consumed;
    }
    let Some((_, binding, _)) = winner else {
        return Dispatch::LegacyErase;
    };
    if target.is_ruler() {
        if binding.command == Action::ResetLoopRange.id() {
            return Dispatch::ResetLoop;
        }
        if binding.command == Action::Deselect.id() {
            return Dispatch::Local;
        }
    }
    let local = target.owns(&binding.command);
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
    if local {
        Dispatch::Local
    } else {
        Dispatch::Consumed
    }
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
                let mut view = if run.target.is_ruler() {
                    ruler_view(&self.desktop, view).into_owned()
                } else {
                    view.clone()
                };
                view["textInputFocus"] = json!(false);
                view["mouseTarget"] = json!(run.target.id());
                view["mouse"] = run.object;
                if !available(&self.extensions, &run.binding, &view) {
                    return None;
                }
                if let Some(local) = custom_panels::local_action(&run.binding.command) {
                    // A rebound single click may arrive before the engine has selected
                    // this placement. Never apply an edit to the previously focused clip.
                    if matches!(
                        run.target,
                        Target::MidiClip
                            | Target::MediaClip
                            | Target::EmptyLane
                            | Target::TrackName
                            | Target::PluginDevice
                            | Target::PluginCatalog
                    ) && matches!(
                        local,
                        Action::Delete
                            | Action::DeleteClip
                            | Action::Duplicate
                            | Action::SplitClip
                            | Action::ToggleMute
                            | Action::ToggleSolo
                            | Action::StopTrackSounds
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
                    let mut args = arguments(&self.extensions, &run.binding)?;
                    if run.target == Target::PluginDevice
                        && actions::resolve(&run.binding.command).is_some_and(Action::is_wrapper)
                        && args.get("instance").is_none()
                    {
                        args["instance"] = view["mouse"]["instance"].clone();
                    }
                    let mut command = json!({"id":run.binding.command,"arguments":args});
                    tap_tempo::stamp(ctx, &view, &mut command, false);
                    command["input"]["source"] = json!("pointer");
                    // Keep press timing, but stamp the exact hit rather than last frame's hover.
                    command["window"] = view["window"].clone();
                    command["ui"] = view;
                    self.extensions.pending = Some(command);
                }
                return None;
            }
        }
        request
    }
}

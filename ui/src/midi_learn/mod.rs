//! The focused desktop owns controller gestures. Read on the existing worker,
//! and only dispatch after this frame's windows have published their context.
mod editor;
#[cfg(test)]
mod tests;

use crate::{
    Action, Studio, actions, custom_panels::valid_arguments, extensions::Extensions, remote::Remote,
};
pub use editor::Editor;
use egui::Context;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use velto_protocol::{
    Document,
    midi_learn::{Edge, Kind, Mapping, Source, Target, action_target},
    midi_ports::MidiPage,
    parameters::Parameter,
};

#[derive(PartialEq)]
enum Mode {
    Learn,
    Window(String),
}

#[derive(Default)]
pub(super) struct Controller {
    mode: Option<Mode>,
    since: Option<u64>,
    reading: Option<Instant>,
    ready: Option<MidiPage>,
    last: Option<Instant>,
    gestures: Gestures,
}

impl Controller {
    pub fn receive(&mut self, at: Instant, mut reply: Value) {
        // Focus, configuration or connection may have changed since the read.
        if self.reading != Some(at) {
            return;
        }
        self.reading = None;
        self.ready = serde_json::from_value(reply["result"].take()).ok();
        if self.ready.is_none() || at.elapsed() > Duration::from_millis(250) {
            *self = Self::default();
        }
    }

    fn poll(
        &mut self,
        mode: Option<Mode>,
        now: Instant,
        read: impl FnOnce(Option<u64>, Instant) -> bool,
    ) -> Option<MidiPage> {
        if self.mode != mode
            || self
                .last
                .is_some_and(|t| now.duration_since(t) > Duration::from_millis(250))
        {
            *self = Self {
                mode,
                ..Default::default()
            };
        }
        self.mode.as_ref()?;
        let page = self.ready.take().filter(|page| {
            // A new reader starts at the live tail. Never replay a partial
            // press/release pair from old history or a backlogged client.
            let fresh = self.since.replace(page.head).is_some() && !page.truncated && !page.more;
            if !fresh {
                self.gestures = Default::default();
            }
            fresh
        });
        if self.reading.is_none()
            && self
                .last
                .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(20))
            && read(self.since, now)
        {
            self.reading = Some(now);
            self.last = Some(now);
        }
        page
    }
}

enum Dispatch {
    Overflow,
    Local(Action),
    Request(Value),
}

fn valid_action(ext: &Extensions, command: &str, args: &Value) -> bool {
    action_target(command)
        && match actions::resolve(command) {
            Some(action) if action != Action::TapTempo => args == &json!({}),
            _ => ext.registry.iter().any(|a| {
                a["id"] == command && crate::extensions::registered(a) && valid_arguments(a, args)
            }),
        }
}

#[derive(Default)]
struct Gestures(velto_protocol::midi_learn::Gestures);

impl Gestures {
    fn update(
        &mut self,
        mappings: &[Mapping],
        ext: &Extensions,
        view: &Value,
        doc: &Document,
        page: Option<MidiPage>,
        now: Instant,
    ) -> Vec<Dispatch> {
        use velto_protocol::midi_learn::Effect;
        self.0
            .advance(mappings, view, doc, page, now, |command, args| {
                ext.available(command, view) && valid_action(ext, command, args)
            })
            .into_iter()
            .map(|effect| match effect {
                Effect::Edit(edit) => Dispatch::Request(edit),
                Effect::Overflow => Dispatch::Overflow,
                Effect::Action {
                    command,
                    args,
                    time_us,
                } => {
                    if let Some(action) =
                        actions::resolve(&command).filter(|a| *a != Action::TapTempo)
                    {
                        Dispatch::Local(action)
                    } else {
                        Dispatch::Request(json!({"op":"execute_action","origin":"gui",
                        "window":view["window"],"ui":view,"revision":doc.revision,
                        "input":{"source":"client","time_us":time_us},
                        "id":command,"arguments":args}))
                    }
                }
            })
            .collect()
    }
}

impl Studio {
    pub(super) fn midi_frame(&mut self, ctx: &Context, remote: &Remote) {
        let main_ready = ctx.input(|i| {
            i.focused
                && !i.viewport().close_requested()
                && !i
                    .events
                    .iter()
                    .any(|e| matches!(e, egui::Event::WindowFocused(false)))
        });
        let focused = self.views.iter().find(|v| {
            actions::enabled(v)
                && if v["window"] == "main" {
                    main_ready && !ctx.egui_wants_keyboard_input()
                } else {
                    self.desktop
                        .workspace
                        .windows
                        .iter()
                        .any(|w| v["window"] == format!("detached:{}", w.panel.id()))
                }
        });
        let mode = if self.settings.error.is_some() || self.settings.ports.inputs().next().is_none()
        {
            None
        } else if self.settings.open {
            (self.settings.learn.listening && main_ready).then_some(Mode::Learn)
        } else if self.file_action.is_none()
            && self.time_map.is_none()
            && !self.panel_editor.open
            && self.desktop.midi_bindings.iter().any(|m| m.enabled)
        {
            focused.and_then(|v| Some(Mode::Window(v["window"].as_str()?.into())))
        } else {
            None
        };
        if mode != Some(Mode::Learn) {
            self.settings.learn.cancel();
        }
        let now = Instant::now();
        let mut page = self
            .controller
            .poll(mode, now, |since, at| remote.read_midi(since, at));
        // A newer sync may already have reported a closed input.
        if let Some(page) = &mut page {
            page.streams
                .retain(|port, _| self.settings.ports.inputs().any(|p| p.id == *port));
        }
        let Some(mode) = &self.controller.mode else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(20));
        if *mode == Mode::Learn {
            self.settings.learn.armed = self.controller.since.is_some();
            if let Some(page) = page {
                self.settings
                    .learn
                    .capture(&page, &self.desktop.midi_bindings);
            }
            return;
        }
        let Some(view) = focused else { return };
        let Some(doc) = self.doc.take() else { return };
        let commands = self.controller.gestures.update(
            &self.desktop.midi_bindings,
            &self.extensions,
            view,
            &doc,
            page,
            now,
        );
        for command in commands {
            let request = match command {
                Dispatch::Overflow => {
                    self.fail(crate::tr(
                        self.settings.zh,
                        "Too many MIDI actions in one page. Release controls and try again.",
                    ));
                    break;
                }
                Dispatch::Local(action) => self.execute(action, &doc, ctx),
                Dispatch::Request(request) => Some(request),
            };
            if let Some(request) = request {
                if let Err(error) = remote.send(request) {
                    self.fail(error);
                    break;
                }
                self.grid_history.sent();
            }
            if self.settings.open || self.file_action.is_some() {
                break;
            }
        }
        self.doc = Some(doc);
    }
}

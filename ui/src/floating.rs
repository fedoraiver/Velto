//! Keep activation history on the desktop. A pass reports which windows
//! actually survived their title buttons, tab moves and layout changes.
use crate::{Action, Document, Op, Panel, Studio, titlebar, tr, wrapper};
use egui::{Context, DragAndDrop, Event, Frame, Id, InnerResponse, LayerId, Popup, Ui, Window};

#[cfg(test)]
pub(crate) mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Settings,
    Messages,
    Panels,
    File(Action),
    TapTempo,
    TimeMap,
    PianoKeys,
    Network(Id),
    Detached(Panel),
    Wrapper(String, u64),
    Loading(u64),
}

#[derive(Clone, Default)]
struct Pass {
    collecting: bool,
    visible: Vec<(LayerId, Target)>,
    activated: Vec<Target>,
}

fn pass_id() -> Id {
    Id::new("floating-windows")
}

impl Target {
    pub(crate) fn show<R>(
        self,
        ctx: &Context,
        window: Window<'_>,
        frame: Frame,
        open: &mut bool,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> Option<InnerResponse<Option<R>>> {
        let shown = crate::detached::show_window(ctx, window, frame, open, contents)?;
        if *open {
            self.visible(ctx, shown.response.layer_id);
        }
        Some(shown)
    }

    pub(crate) fn visible(self, ctx: &Context, layer: LayerId) {
        ctx.data_mut(|d| {
            let pass = d.get_temp_mut_or_default::<Pass>(pass_id());
            if pass.collecting {
                pass.visible.push((layer, self));
            }
        });
    }

    pub(crate) fn activate(self, ctx: &Context) {
        ctx.data_mut(|d| {
            d.get_temp_mut_or_default::<Pass>(pass_id())
                .activated
                .push(self)
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Local,
    Workspace,
}

struct Request {
    frame: u64,
    target: Target,
    source: Source,
}

#[derive(Default)]
pub(crate) struct Windows {
    order: Vec<(LayerId, Target)>,
    widget: Option<Id>,
    frame: Option<u64>,
    blocked: bool,
    overlay: bool,
    repeated: bool,
    requested: Option<Request>,
}

impl Windows {
    pub(crate) fn restore_layout(&mut self) {
        self.order
            .retain(|(_, w)| !matches!(w, Target::Detached(_)));
        self.requested = None;
    }

    fn promote(&mut self, index: usize) {
        let entry = self.order.remove(index);
        self.order.push(entry);
    }

    pub(crate) fn activate(&mut self, target: Target) {
        if let Some(index) = self.order.iter().position(|(_, w)| *w == target) {
            self.promote(index);
        }
    }

    fn activate_layer(&mut self, layer: LayerId) {
        if let Some(index) = self.order.iter().position(|(id, _)| *id == layer) {
            self.promote(index);
        }
    }

    pub(crate) fn blocked(&self) -> bool {
        self.blocked || self.repeated
    }

    pub(crate) fn repeated(&self) -> bool {
        self.repeated
    }

    pub(crate) fn awaiting_loading_input(&self, ctx: &Context, ticket: u64) -> bool {
        self.order
            .last()
            .is_some_and(|(_, w)| *w == Target::Loading(ticket))
            && (self.requested.is_some()
                || ctx.input(|i| {
                    i.events.iter().any(|e| {
                        matches!(
                            e,
                            Event::Key {
                                pressed: true,
                                repeat: false,
                                ..
                            }
                        )
                    })
                }))
    }

    pub(crate) fn request(&mut self, ctx: &Context, source: Source) {
        if let Some((_, target)) = self.order.last() {
            self.requested = Some(Request {
                frame: ctx.cumulative_frame_nr(),
                target: target.clone(),
                source,
            });
        }
    }
}

fn overlay_owns_input(ctx: &Context) -> bool {
    Popup::is_any_open(ctx)
        || ctx.any_popup_open()
        || ctx.memory(|m| m.top_modal_layer().is_some())
        || DragAndDrop::has_any_payload(ctx)
}

impl Studio {
    fn input_owned(&self, ctx: &Context) -> bool {
        self.offline.is_some()
            || titlebar::confirming_close(ctx)
            || self.dock.drag.is_some()
            || self.dock.previewing()
            || self.settings.keyboard.recording()
            || ctx.egui_wants_keyboard_input()
            || overlay_owns_input(ctx)
            || ctx.dragged_id().is_some()
            || ctx.drag_stopped_id().is_some()
            || ctx.input(|i| {
                !i.focused
                    || i.viewport().close_requested()
                    || i.viewport().minimized == Some(true)
                    || i.pointer.any_down()
                    || i.events
                        .iter()
                        .any(|e| matches!(e, Event::WindowFocused(false)))
            })
    }

    pub(super) fn begin_floating(&mut self, ctx: &Context) {
        ctx.data_mut(|d| {
            d.insert_temp(
                pass_id(),
                Pass {
                    collecting: true,
                    ..Default::default()
                },
            )
        });
        let frame = ctx.cumulative_frame_nr();
        let blocked = self.input_owned(ctx);
        let windows = &mut self.detached.floating;
        // egui can surrender a text field's focus before the UI sees Escape.
        // Remember that owner, and never reconsider a key in a discarded pass.
        windows.repeated = windows.frame == Some(frame);
        if !windows.repeated {
            windows.frame = Some(frame);
            let previous_owner = windows.widget.is_some_and(|id| {
                // The focused search field may have just surrendered focus.
                // Keep the normal shortcut resolver and all other input guards.
                !self.settings.search_can_clear(id)
                    || !matches!(windows.order.last(), Some((_, Target::Settings)))
                    || ctx.input(|i| i.events.iter().any(|e| matches!(e, Event::Ime(_))))
            });
            windows.blocked = blocked || previous_owner || windows.overlay;
            let presses = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|event| match event {
                        Event::PointerButton {
                            pos, pressed: true, ..
                        } => Some(*pos),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            });
            for pos in presses {
                if let Some(layer) = ctx.layer_id_at(pos) {
                    windows.activate_layer(layer);
                }
            }
        }
    }

    pub(super) fn finish_floating(&mut self, ctx: &Context, doc: &Document) {
        let mut pass = ctx
            .data_mut(|d| d.remove_temp::<Pass>(pass_id()))
            .unwrap_or_default();
        let blocked = self.input_owned(ctx);
        let windows = &mut self.detached.floating;
        pass.visible.retain(|(_, target)| match target {
            Target::Detached(panel) => self
                .desktop
                .workspace
                .windows
                .iter()
                .any(|w| w.panel == *panel),
            Target::File(action) => self.file_action == Some(*action),
            _ => true,
        });
        windows.order.retain(|entry| pass.visible.contains(entry));
        for entry in pass.visible {
            if !windows.order.contains(&entry) {
                windows.order.push(entry);
            }
        }
        let focus = ctx.memory(|m| m.focused());
        if focus != windows.widget
            && let Some(widget) = focus.and_then(|id| ctx.read_response(id))
            && ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, Event::Key { pressed: true, .. }))
            })
        {
            windows.activate_layer(widget.layer_id);
        }
        windows.widget = focus;
        windows.overlay = overlay_owns_input(ctx);
        for target in pass.activated {
            windows.activate(target);
        }
        let Some(Request {
            frame,
            target,
            source,
        }) = windows.requested.take()
        else {
            return;
        };
        // A disappearing or newly covered target never redirects the request
        // to another window. A denied request is consumed just like a close.
        if frame != ctx.cumulative_frame_nr()
            || blocked
            || windows.blocked()
            || windows.order.last().is_none_or(|(_, w)| *w != target)
            || self.views.iter().any(|v| {
                v["windowFocus"] == true
                    && (v["textInputFocus"] == true
                        || v["terminalFocus"] == true
                        || v["window"].as_str().is_some_and(|name| {
                            self.extensions.prefix(name).is_some()
                                || self.extensions.keyboard.owns_input(name)
                        }))
            })
        {
            return;
        }
        match target {
            Target::Settings if self.settings.clear_search() => {
                ctx.request_repaint();
                return;
            }
            Target::Settings if !self.settings.has_draft(&self.desktop) => self.settings.close(),
            Target::Messages => self.notifications.close(),
            Target::Panels => self.panel_editor.close(),
            Target::File(_) => self.cancel_file_dialog(),
            Target::TapTempo => self.tap.close(),
            Target::TimeMap if self.time_map.as_ref().is_some_and(|e| !e.dirty(doc)) => {
                self.time_map = None;
            }
            Target::PianoKeys if !self.canvas.key_map.dirty(doc) => {
                self.canvas.key_map = Default::default()
            }
            Target::Network(id) => crate::panels::mixer::close_network(ctx, id),
            Target::Detached(panel) => {
                self.desktop.workspace.apply(Op::Return(panel));
                self.focus = Some(panel);
                self.extensions.blur(&crate::detached::name(panel));
                self.extensions.keyboard.retain_windows(&self.desktop);
            }
            Target::Wrapper(id, generation) => {
                if !self.close_floating_wrapper(doc, &id, generation, source) {
                    return;
                }
            }
            Target::Loading(ticket) => {
                self.plugin_launches
                    .act(ticket, wrapper::loading::Action::Close, doc)
            }
            _ => {
                self.fail(tr(
                    self.settings.zh,
                    "Apply or discard your changes before closing this window.",
                ));
                return;
            }
        };
        self.detached.floating.order.pop();
        ctx.request_repaint();
    }
}

//! Floating panels share the root input pass and retain their logical window IDs.
use crate::{
    Action, Document, Studio,
    layout::{self, Detached, Op, Panel, Side},
    theme::Theme,
    tr, widgets,
};
use egui::*;
use serde_json::Value;
use std::collections::HashMap;

mod window;
pub(crate) use window::show_window;

#[cfg(test)]
mod tests;

fn layer(panel: Panel) -> LayerId {
    // Reuse the panel's stable ID without creating an OS viewport.
    LayerId::new(Order::Background, panel.viewport().0)
}

pub fn name(panel: Panel) -> String {
    format!("detached:{}", panel.id())
}

pub fn owner(ui: &Ui) -> Option<Panel> {
    ui.stack()
        .iter()
        .find_map(|node| node.tags().get_downcast::<Panel>("floating-panel").copied())
}

pub fn content(ui: &mut Ui, panel: Panel, rect: Rect) -> Ui {
    let mut content = ui.new_child(
        UiBuilder::new()
            .ui_stack_info(UiStackInfo::default().with_tag_value("floating-panel", panel))
            .max_rect(rect),
    );
    content.set_clip_rect(rect.intersect(ui.clip_rect()));
    content
}

fn minimum(panel: Panel) -> Vec2 {
    vec2(
        245.,
        if panel == Panel::Transport {
            124.
        } else {
            168.
        },
    )
}

fn placement(window: &Detached, work: Rect, index: usize) -> Rect {
    let size = window.size.max(minimum(window.panel)).min(work.size());
    let pos = window
        .pos
        .unwrap_or_else(|| work.center() - size * 0.5 + Vec2::splat(24. * (index % 7) as f32));
    Rect::from_min_size(pos.max(work.min).min(work.max - size), size)
}

#[derive(Default)]
pub struct Windows {
    pub(crate) floating: crate::floating::Windows,
    frames: HashMap<Panel, Rect>,
    focused: Option<Panel>,
    widget: Option<Id>,
    drop_point: Option<(Panel, Pos2)>,
}

impl Windows {
    pub fn restore_layout(&mut self) {
        self.floating.restore_layout();
        self.frames.clear();
        self.focused = None;
        self.drop_point = None;
    }

    pub fn snapshot(&self, windows: &mut [Detached]) {
        for window in windows {
            if let Some(rect) = self.frames.get(&window.panel) {
                window.pos = Some(rect.min);
                window.size = rect.size();
            }
        }
    }

    pub fn begin(
        &mut self,
        ui: &Ui,
        windows: &[Detached],
        jobs: &[(Panel, Rect)],
        focus: &mut Option<Panel>,
        previewing: bool,
    ) -> Option<Panel> {
        let ctx = ui.ctx();
        self.frames
            .retain(|p, _| windows.iter().any(|w| w.panel == *p));
        let widget = ctx.memory(|m| m.focused());
        let point = ui.input(|i| i.pointer.interact_pos().filter(|_| i.pointer.any_pressed()));
        let target = if let Some(pos) = point {
            ctx.layer_id_at(pos).map(|layer| (layer, pos))
        } else if widget != self.widget
            && focus.filter(|p| windows.iter().any(|w| w.panel == *p)) == self.focused
        {
            widget
                .and_then(|id| ctx.read_response(id))
                .map(|r| (r.layer_id, r.rect.center()))
        } else {
            None
        };
        self.widget = widget;
        if !previewing && let Some((target, pos)) = target {
            if let Some(window) = windows.iter().find(|w| layer(w.panel) == target) {
                *focus = Some(window.panel);
            } else if target == ui.layer_id()
                && let Some((panel, _)) = jobs.iter().find(|(_, rect)| rect.contains(pos))
            {
                *focus = Some(*panel);
            }
        }
        if jobs.is_empty()
            && !previewing
            && let Some(last) = windows.last()
            && !windows.iter().any(|w| Some(w.panel) == *focus)
        {
            *focus = Some(last.panel);
        }
        let active = focus.filter(|p| windows.iter().any(|w| w.panel == *p));
        if active != self.focused {
            // A menu, script or inspector link can switch the active panel
            // without a pointer press in the destination window.
            if let Some(id) = widget
                && let Some(r) = ctx.read_response(id)
                && r.layer_id.order == Order::Background
                && r.layer_id != active.map_or(ui.layer_id(), layer)
            {
                r.surrender_focus();
            }
            if let Some(p) = active {
                crate::wrapper::geometry::raise(ctx, layer(p));
            }
            self.focused = active;
        }
        active
    }

    fn prepare<'a>(
        &self,
        ctx: &Context,
        window: &Detached,
        work: Rect,
        rect: Rect,
        title: String,
    ) -> Window<'a> {
        let id = layer(window.panel);
        // Ordinary panels are siblings immediately above the workspace. Pinned
        // panels can rise above that group. All dialogs and popups stay above both.
        if !window.pinned {
            ctx.set_sublayer(LayerId::background(), id);
        }
        let mut frame = Window::new(title)
            .id(id.id)
            .order(id.order)
            .fade_in(false)
            .fade_out(false)
            .constrain_to(work)
            .default_rect(rect)
            .min_size(minimum(window.panel).min(work.size()))
            .max_size(work.size());
        // A constrained edge can be rounded to the nearest physical pixel.
        // Don't keep forcing the size while the user tries to move away from it.
        let pixel = 1. / ctx.pixels_per_point();
        if self.frames.get(&window.panel).is_none_or(|last| {
            last.min.distance(rect.min) > pixel || last.max.distance(rect.max) > pixel
        }) {
            // A named layout can restore an already open window. Override egui's
            // remembered size for this pass only. Placement already bounds the
            // new rect, so don't constrain it a second time using the old size.
            frame = frame
                .constrain(false)
                // A movable title bar restores its cached pivot after positioning.
                .fixed_pos(rect.min)
                .min_size(rect.size())
                .max_size(rect.size());
        }
        frame
    }
}

impl Studio {
    fn floating_controls(&mut self, ui: &mut Ui, panel: Panel, pinned: &mut bool, theme: &Theme) {
        let zh = self.settings.zh;
        let handle = ui.add(widgets::Control::new(theme, &tr(zh, "Dock")).draggable());
        if handle.clicked() {
            self.dock.op = Some(Op::Return(panel));
        }
        if layout::dragging_tab(&handle) {
            let point = ui.input(|i| i.pointer.interact_pos());
            let next = point.map(|pos| (panel, pos));
            let released = handle.drag_stopped();
            if released || next != self.detached.drop_point {
                self.dock.drop_at(ui, theme, panel, point, released, false);
                self.detached.drop_point = if released { None } else { next };
            }
        } else {
            if self.detached.drop_point.is_some_and(|(p, _)| p == panel) {
                self.detached.drop_point = None;
            }
            self.dock.cancel_window_drag(ui.ctx(), panel);
        }
        widgets::menu(
            ui,
            widgets::Control::new(theme, &tr(zh, "Layout"))
                .quiet()
                .icon(widgets::Icon::More),
            |ui| {
                for (side, label) in [
                    (Side::Left, "Left"),
                    (Side::Right, "Right"),
                    (Side::Above, "Top"),
                    (Side::Below, "Bottom"),
                    (Side::Center, "As tab"),
                ] {
                    if ui.button(tr(zh, label)).clicked() {
                        let target = (side == Side::Center).then_some(if panel == Panel::Piano {
                            Panel::Arrangement
                        } else {
                            Panel::Piano
                        });
                        self.dock.op = Some(Op::Move(panel, target, side));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(tr(zh, "Hide")).clicked() {
                    self.dock.op = Some(Op::Hide(panel));
                    ui.close();
                }
            },
        );
        if ui
            .add(
                widgets::Control::new(theme, &tr(zh, "Always on top"))
                    .selected(*pinned)
                    .quiet(),
            )
            .clicked()
        {
            *pinned = !*pinned;
            ui.ctx().request_repaint();
        }
        if let Some(view) = self.views.last() {
            self.extensions
                .keyboard
                .status(ui, &self.desktop, view, zh, &self.extensions.hints);
            if view["windowFocus"] == true
                && let Some(label) = self.extensions.pending_label(&name(panel), zh)
            {
                ui.label(label);
            }
        }
    }

    pub(super) fn floating_panel(
        &mut self,
        ctx: &Context,
        work: Rect,
        index: usize,
        preview: bool,
        doc: &Document,
        action: &mut Option<Action>,
    ) -> Option<Value> {
        if !work.is_positive() || ctx.input(|i| i.viewport().minimized == Some(true)) {
            return None;
        }
        let window = &self.desktop.workspace.windows[index];
        let panel = window.panel;
        let mut pinned = window.pinned;
        let theme = self.desktop.theme.for_panel(panel);
        let title = panel.title(self.settings.zh, &self.desktop.panels);
        let mut open = true;
        let mut command = None;
        let expanded = placement(window, work, index);
        let window = self.detached.prepare(ctx, window, work, expanded, title);
        let frame = Frame::window(&ctx.global_style())
            .inner_margin(4)
            .fill(theme.bg);
        let frame =
            crate::floating::Target::Detached(panel).show(ctx, window, frame, &mut open, |ui| {
                let rect = ui.available_rect_before_wrap();
                ui.set_min_size(rect.size());
                if ui.is_sizing_pass() {
                    return;
                }
                let mut content = content(ui, panel, rect);
                theme.apply_style(content.style_mut());
                content.horizontal_wrapped(|ui| {
                    self.floating_controls(ui, panel, &mut pinned, &theme)
                });
                content.separator();
                let body = content.available_rect_before_wrap();
                if preview {
                    content.label(tr(self.settings.zh, "Previewing in main window"));
                } else if body.width() >= 32. && body.height() >= 18. {
                    let mut child = layout::child(
                        &mut content,
                        body,
                        Id::new(("panel", panel)),
                        Layout::top_down(Align::Min),
                    );
                    command = self.panel(&mut child, panel, doc, action);
                }
            });
        if !open {
            self.dock.op = Some(Op::Return(panel));
        }
        if let Some(frame) = frame {
            let mut rect = frame.response.rect;
            // egui still runs the body while clipping it during the transition.
            // Keep the expanded size in the layout and only track title drags.
            let collapse = layer(panel).id.with("collapsing");
            if frame.inner.is_none()
                || collapsing_header::CollapsingState::load(ctx, collapse)
                    .is_some_and(|state| !state.is_open() || state.openness(ctx) < 1.)
            {
                let pos = rect.min.max(work.min).min(work.max - expanded.size());
                rect = Rect::from_min_size(pos, expanded.size());
            }
            if rect.is_positive() && rect.is_finite() {
                self.detached.frames.insert(panel, rect);
            }
        }
        if let Some(window) = self
            .desktop
            .workspace
            .windows
            .iter_mut()
            .find(|w| w.panel == panel)
        {
            window.pinned = pinned;
        }
        command
    }
}

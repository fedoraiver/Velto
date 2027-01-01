//! Shortcuts, menus, custom controls and trusted UI requests share these operations.
use super::*;
use velto_protocol::keyboard::actions::{SELECTION_EDITS, WORKSPACE_ACTIONS};

pub(super) fn handles(action: Action) -> bool {
    WORKSPACE_ACTIONS.contains(&action) || SELECTION_EDITS.contains(&action)
}

fn wrapper_target(arguments: &Value) -> Option<(&str, u64)> {
    let id = arguments["instance"].as_str()?;
    let generation = arguments["generation"].as_u64()?;
    (arguments.as_object()?.len() == 2 && velto_protocol::identifier(id) && generation > 0)
        .then_some((id, generation))
}

impl Desktop {
    pub(crate) fn toggle_snap(&mut self) {
        use velto_protocol::time_snap::SnapMode;
        self.snap_mode = match self.snap_mode {
            SnapMode::Continuous => self
                .extra
                .remove("last_snap_mode")
                .and_then(|v| serde_json::from_value(v).ok())
                .filter(|mode| *mode != SnapMode::Continuous)
                .unwrap_or(SnapMode::Grid),
            mode => {
                self.extra.insert("last_snap_mode".into(), json!(mode));
                SnapMode::Continuous
            }
        };
    }
}

impl Studio {
    pub(super) fn common_edit(
        &mut self,
        ctx: &Context,
        action: Action,
        doc: &Document,
        target: Option<&Status>,
    ) -> Option<Value> {
        // Detached shortcuts are collected before execute runs in the main viewport.
        let focused = self.views.iter().find(|v| v["windowFocus"] == true);
        if action.is_wrapper() {
            return Some(
                json!({"op":"execute_action","origin":"gui","id":action.id(),
                "revision":doc.revision,"window":focused.and_then(|v| v["window"].as_str()),
                "arguments":{}}),
            );
        }
        let panel = focused
            .and_then(|v| v["panel"].as_str())
            .map(str::to_owned)
            .or_else(|| self.focus.map(Panel::id))
            .unwrap_or_default();
        if SELECTION_EDITS.contains(&action) {
            let selection = if let Some(hit) = target {
                // A mouse binding can run before the engine sees the new focus.
                let track = hit.track.as_ref()?;
                if matches!(action, ToggleMute | ToggleSolo) {
                    json!({"track":track})
                } else {
                    let (_, clip) = crate::arrangement::selected(doc, hit)?;
                    json!({"track":track, "clip":clip.uid})
                }
            } else {
                self.canvas
                    .edit_selection(doc, &self.state, &panel, action)?
            };
            return Some(
                json!({"op":"execute_action","origin":"gui","id":action.id(),
                "revision":doc.revision,"selection":selection}),
            );
        }
        if action == Deselect && panel == "arrangement" {
            return self.canvas.deselect_clip(doc, &self.state);
        }
        self.apply_workspace_action(ctx, action, &panel, Some(doc));
        None
    }

    pub(super) fn workspace_event(&mut self, ctx: &Context, data: &Value) -> bool {
        let Some(action) = data["id"]
            .as_str()
            .and_then(actions::resolve)
            .filter(|a| WORKSPACE_ACTIONS.contains(a))
        else {
            return false;
        };
        if self
            .doc
            .as_ref()
            .is_some_and(|doc| data["revision"] == doc.revision)
            && let Some(view) = self.views.iter().find(|v| v["window"] == data["window"])
            && view["panel"] == data["panel"]
            && view["textInputFocus"] != true
            && view["terminalFocus"] != true
        {
            if action == CloseLastFloatingWindow {
                if view["windowFocus"] == true
                    && view["revision"] == data["revision"]
                    && view["window"].as_str().is_some_and(|name| {
                        self.extensions.prefix(name).is_none()
                            && !self.extensions.keyboard.owns_input(name)
                    })
                    && data["arguments"].as_object().is_some_and(|a| a.is_empty())
                {
                    self.detached
                        .floating
                        .request(ctx, floating::Source::Workspace);
                }
            } else if action.is_wrapper() {
                if view["revision"] == data["revision"]
                    && let Some((instance, generation)) = wrapper_target(&data["arguments"])
                {
                    self.apply_wrapper_action(action, instance, generation);
                }
            } else {
                self.apply_workspace_action(
                    ctx,
                    action,
                    data["panel"].as_str().unwrap_or_default(),
                    None,
                );
            }
        }
        true
    }

    fn apply_workspace_action(
        &mut self,
        ctx: &Context,
        action: Action,
        panel: &str,
        doc: Option<&Document>,
    ) {
        if let Some(command) = crate::zoom_bindings::command(action) {
            let target = if crate::panels::mixer::network_focused(ctx) {
                "network".to_owned()
            } else if panel == "curves" {
                self.curves
                    .embedded_host(ctx)
                    .map(Panel::id)
                    .unwrap_or_else(|| panel.to_owned())
            } else {
                panel.to_owned()
            };
            if action == ZoomSelection && matches!(target.as_str(), "piano" | "arrangement") {
                if let Some(doc) = doc.or(self.doc.as_deref()) {
                    self.canvas.zoom_selection(doc, &self.state, &target);
                    ctx.request_repaint();
                }
            } else if matches!(
                target.as_str(),
                "piano" | "arrangement" | "curves" | "steps" | "mixer" | "network" | "source"
            ) {
                crate::zoom::queue(ctx, &target, command);
            }
            return;
        }
        if let Some(p) = actions::toggle_panel(action) {
            if self.desktop.workspace.toggle(p) {
                self.focus = Some(p);
            } else if self.focus == Some(p) {
                self.focus = None;
            }
            return;
        }
        match action {
            SessionView | Score => {
                if let Some(p) = actions::panel(action)
                    && !self.score.modal_open()
                    && !self.desktop.workspace.disabled.contains(&p)
                {
                    self.desktop.workspace.apply(Op::Show(p));
                    self.focus = Some(p);
                    self.detached
                        .floating
                        .activate(floating::Target::Detached(p));
                    ctx.request_repaint();
                }
            }
            ToggleGhostNotes => self.canvas.toggle_ghost_notes(),
            AutomateLastParameter => {
                let held = if doc.is_none() { self.doc.take() } else { None };
                if let Some(document) = doc.or(held.as_deref())
                    && let Err(message) = self.automate_last_parameter(document)
                {
                    self.fail(message);
                }
                if held.is_some() {
                    self.doc = held;
                }
            }
            SearchSettings => {
                self.settings.focus_search();
                self.detached.floating.activate(floating::Target::Settings);
            }
            CloseLastFloatingWindow => self.detached.floating.request(ctx, floating::Source::Local),
            Deselect => self.canvas.deselect(panel),
            ToggleDraw => {
                self.canvas.tool = if self.canvas.tool == Tool::Draw {
                    Tool::Select
                } else {
                    Tool::Draw
                }
            }
            ToggleSnap => self.edit_grid(Desktop::toggle_snap),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;

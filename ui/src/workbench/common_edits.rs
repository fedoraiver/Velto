//! Shortcuts, menus, custom controls and trusted UI requests share these operations.
use super::*;
use velto_protocol::keyboard::actions::{SELECTION_EDITS, WORKSPACE_ACTIONS};

pub(super) fn handles(action: Action) -> bool {
    WORKSPACE_ACTIONS.contains(&action) || SELECTION_EDITS.contains(&action)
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
        action: Action,
        doc: &Document,
        target: Option<&Status>,
    ) -> Option<Value> {
        // Detached shortcuts are collected before execute runs in the main viewport.
        let panel = self
            .views
            .iter()
            .find(|v| v["windowFocus"] == true)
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
        self.apply_workspace_action(action, &panel, Some(doc));
        if action == Deselect && panel == "arrangement" && self.state.clip.is_some() {
            return Some(json!({"op":"select","track":self.state.track.as_ref()?}));
        }
        None
    }

    pub(super) fn workspace_event(&mut self, data: &Value) -> bool {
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
            self.apply_workspace_action(action, data["panel"].as_str().unwrap_or_default(), None);
        }
        true
    }

    fn apply_workspace_action(&mut self, action: Action, panel: &str, doc: Option<&Document>) {
        if let Some(p) = actions::toggle_panel(action) {
            if self.desktop.workspace.toggle(p) {
                self.focus = Some(p);
            } else if self.focus == Some(p) {
                self.focus = None;
            }
            return;
        }
        match action {
            Deselect => self.canvas.deselect(panel),
            ToggleDraw => {
                self.canvas.tool = if self.canvas.tool == Tool::Draw {
                    Tool::Select
                } else {
                    Tool::Draw
                }
            }
            ToggleSnap => self.desktop.toggle_snap(),
            ZoomSelection => {
                if let Some(doc) = doc.or(self.doc.as_deref()) {
                    self.canvas.zoom_selection(doc, &self.state, panel);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;

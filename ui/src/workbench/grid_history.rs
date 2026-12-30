//! The desktop owns only the grid steps. Project stack IDs stay with the
//! engine, including across undo, redo and revisions with no history step.
use super::*;
use velto_protocol::time_snap::SnapMode;

const LIMIT: usize = 20;

#[derive(PartialEq)]
struct Grid {
    spacing: f64,
    mode: SnapMode,
    previous: Option<Value>,
}

impl Grid {
    fn read(d: &Desktop) -> Self {
        Self {
            spacing: d.grid,
            mode: d.snap_mode,
            previous: d.extra.get("last_snap_mode").cloned(),
        }
    }

    fn apply(&self, d: &mut Desktop) {
        d.grid = self.spacing;
        d.snap_mode = self.mode;
        if let Some(mode) = &self.previous {
            d.extra.insert("last_snap_mode".into(), mode.clone());
        } else {
            d.extra.remove("last_snap_mode");
        }
    }

    fn detail(&self, target: &Self, zh: bool) -> String {
        let spacing = |n: f64| {
            transport::GRID
                .iter()
                .find(|(v, _)| *v == n)
                .map_or_else(|| n.to_string(), |(_, label)| label.to_string())
        };
        let mode = |m| tr(zh, transport::mode_label(m));
        if self.spacing != target.spacing {
            format!(
                "{} · {} → {}",
                tr(zh, "Grid spacing (beats)"),
                spacing(self.spacing),
                spacing(target.spacing)
            )
        } else {
            format!(
                "{} · {} → {}",
                tr(zh, "Time snap"),
                mode(self.mode),
                mode(target.mode)
            )
        }
    }
}

struct Step {
    before: Grid,
    after: Grid,
    // The last project step preceding this gesture. Several local gestures
    // can share this anchor and retain their own order in the two stacks.
    anchor: Option<u64>,
    preceding_commands: usize,
}

struct Feedback {
    redo: bool,
    detail: String,
    origin: Origin,
}

#[derive(Default)]
pub(crate) struct GridHistory {
    undo: Vec<Step>,
    redo: Vec<Step>,
    // A new local edit forks this desktop's redo path. Other clients still
    // own the full engine stacks, so never send an operation to clear them.
    hidden_redo: Option<u64>,
    feedback: Option<Feedback>,
    session: Option<String>,
    commands: usize,
    replied: Option<bool>,
}

impl GridHistory {
    fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.hidden_redo = None;
        self.feedback = None;
    }

    pub(crate) fn session(&mut self, id: Option<&str>) {
        if self.session.as_deref() != id {
            self.clear();
            self.session = id.map(str::to_owned);
        }
    }

    pub(crate) fn sent(&mut self) {
        self.commands += 1;
    }

    pub(crate) fn response(&mut self, ok: bool) {
        if self.commands != 0 {
            self.replied = Some(ok);
        }
    }

    pub(crate) fn snapshot(
        &mut self,
        old: Option<&Document>,
        doc: Option<&Document>,
        next: &Status,
    ) {
        if let (Some(old), Some(doc)) = (old, doc)
            && (old.file != doc.file
                || doc.revision < old.revision
                || old.project.as_ref().map(|p| &p.id) != doc.project.as_ref().map(|p| &p.id))
        {
            self.clear();
        }
        // A freshly created project step cuts off local redo. Restoring a
        // previously undone step retains its original creation revision.
        if let Some(id) = next.undo_id
            && (old.is_some_and(|d| id > d.revision)
                || self.hidden_redo.is_some_and(|first| id >= first))
        {
            self.redo.clear();
            self.hidden_redo = None;
        }

        // The remote worker performs one sync after each command, including
        // failures. A click between send and sync belongs after that command
        // and before any commands sent later, even if both are in the queue.
        if let Some(ok) = self.replied.take() {
            self.commands -= 1;
            for step in self
                .undo
                .iter_mut()
                .rev()
                .take_while(|s| s.preceding_commands != 0)
            {
                step.preceding_commands -= 1;
                if ok {
                    step.anchor = next.undo_id;
                    self.hidden_redo = next.redo_id;
                }
            }
        }
    }

    pub(crate) fn awaiting_save(&self) -> bool {
        self.feedback.is_some()
    }
}

#[derive(PartialEq)]
enum Route {
    Grid,
    Project,
    EmptyUndo,
}

impl Studio {
    pub(super) fn can_edit_grid(&self) -> bool {
        self.offline.is_none()
            && self.settings.error.is_none()
            && self.saved.is_some()
            && !self.grid_history.awaiting_save()
    }

    // Only explicit menu choices and the shared ToggleSnap action enter
    // here. Redisplay, temporary bypass and preference sync cannot add steps.
    pub(super) fn edit_grid(&mut self, edit: impl FnOnce(&mut Desktop)) {
        if !self.can_edit_grid() {
            return;
        }
        let before = Grid::read(&self.desktop);
        edit(&mut self.desktop);
        let after = Grid::read(&self.desktop);
        if before == after {
            return;
        }
        let h = &mut self.grid_history;
        if h.undo.len() == LIMIT {
            h.undo.remove(0);
        }
        h.undo.push(Step {
            before,
            after,
            anchor: self.state.undo_id,
            preceding_commands: h.commands,
        });
        h.redo.clear();
        h.hidden_redo = self.state.redo_id;
    }

    fn history_route(&self, action: Action) -> Option<Route> {
        let h = &self.grid_history;
        let s = &self.state;
        if self.offline.is_some() || h.commands != 0 || h.awaiting_save() {
            return None;
        }
        let (project, local) = match action {
            Undo => (
                s.can_undo,
                h.undo
                    .last()
                    .is_some_and(|step| !s.can_undo || step.anchor >= s.undo_id),
            ),
            Redo => {
                let project =
                    s.can_redo && !h.hidden_redo.is_some_and(|first| s.redo_id >= Some(first));
                let local = h
                    .redo
                    .last()
                    .is_some_and(|step| !project || step.anchor < s.redo_id);
                (project, local)
            }
            _ => return None,
        };
        if local {
            self.can_edit_grid().then_some(Route::Grid)
        } else if project {
            Some(Route::Project)
        } else {
            (action == Undo && s.undo_id.is_none() && self.in_flight.is_none())
                .then_some(Route::EmptyUndo)
        }
    }

    pub(super) fn history_available(&self, action: Action) -> bool {
        matches!(
            self.history_route(action),
            Some(Route::Grid | Route::Project)
        )
    }

    pub(crate) fn project_history_available(&self, action: Action) -> bool {
        self.history_route(action) == Some(Route::Project)
    }

    pub(super) fn replay_history(
        &mut self,
        action: Action,
        revision: u64,
        origin: Origin,
    ) -> Option<Value> {
        let redo = action == Redo;
        match self.history_route(action)? {
            Route::Project => {
                return Some(json!({"op": if redo {"redo"} else {"undo"}, "revision":revision}));
            }
            Route::EmptyUndo => {
                self.report_empty_history(revision, Some(origin));
                return None;
            }
            Route::Grid => {}
        }
        let h = &mut self.grid_history;
        let (from, to) = if redo {
            (&mut h.redo, &mut h.undo)
        } else {
            (&mut h.undo, &mut h.redo)
        };
        let step = from.pop()?;
        let (current, target) = if redo {
            (&step.before, &step.after)
        } else {
            (&step.after, &step.before)
        };
        if Grid::read(&self.desktop) != *current {
            h.clear();
            self.fail_from(
                tr(
                    self.settings.zh,
                    "Settings changed elsewhere. The latest settings were reloaded.",
                ),
                Some(origin),
            );
            return None;
        }
        target.apply(&mut self.desktop);
        h.feedback = Some(Feedback {
            redo,
            detail: current.detail(target, self.settings.zh),
            origin,
        });
        to.push(step);
        self.confirm_grid();
        None
    }

    // Undo before autosave may already match disk. Otherwise wait for the
    // matching version-checked write, including any older write in flight.
    pub(crate) fn confirm_grid(&mut self) {
        if self.grid_history.awaiting_save()
            && self.in_flight.is_none()
            && self
                .saved
                .as_ref()
                .is_some_and(|saved| Grid::read(saved) == Grid::read(&self.desktop))
            && let Some(feedback) = self.grid_history.feedback.take()
        {
            self.history_success(feedback.redo, &feedback.detail, Some(feedback.origin));
        }
    }

    pub(crate) fn grid_reload(&mut self, loaded: &Desktop) {
        let incoming = Grid::read(loaded);
        if incoming != Grid::read(&self.desktop)
            || self
                .saved
                .as_ref()
                .is_none_or(|saved| incoming != Grid::read(saved))
        {
            self.grid_history.clear();
        }
    }

    pub(crate) fn reject_grid(&mut self) -> Option<Origin> {
        let origin = self.grid_history.feedback.take().map(|f| f.origin);
        self.grid_history.clear();
        if let Some(saved) = &self.saved {
            Grid::read(saved).apply(&mut self.desktop);
        }
        origin
    }
}

#[cfg(test)]
mod tests;

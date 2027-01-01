//! Session View is a projection of the same placements and selection as Arrangement.
mod grid;
mod preferences;
#[cfg(test)]
mod tests;

use crate::{Studio, layout, layout::Panel, theme::Theme, tr};
use egui::{Align, Layout, Rect, Ui};
use serde_json::Value;
use velto_protocol::{
    Document, Status,
    session_view::{Direction, Placement, Preferences},
};

#[derive(Default)]
pub(crate) struct View {
    placement: Placement,
    align: bool,
    lanes: Option<Lanes>,
    rows: Vec<(usize, f32)>,
    draft: Option<Preferences>,
    pub(crate) selection: Option<Value>,
}

#[derive(Clone, Copy)]
struct Lanes {
    body: Rect,
    height: f32,
}

impl Studio {
    pub(crate) fn prepare_session_view(&mut self, ui: &Ui, jobs: &mut [(Panel, Rect)]) {
        let view = &mut self.canvas.session_view;
        let placement = self.dock.session_placement(ui.ctx(), jobs);
        if let Some(committed) = placement {
            view.placement = committed;
        }
        // The preview may place previously adjacent panels in different groups.
        // Do not reuse screen coordinates from either a preview or a previous pass.
        view.lanes = None;
        view.rows.clear();
        view.selection = None;
        view.align = !self.dock.previewing()
            && view.placement == Placement::SideBySide
            && self.desktop.session_view.direction(view.placement) == Direction::Rows;
        if view.align
            && let Some(matrix) = jobs.iter().position(|(p, _)| *p == Panel::SessionView)
            && let Some(arrange) = jobs.iter().position(|(p, _)| *p == Panel::Arrangement)
            && matrix < arrange
        {
            // A left-docked matrix needs the same pass's scroll, zoom and track order.
            jobs[matrix..=arrange].rotate_left(1);
        }
    }

    pub(crate) fn session_view_panel(&mut self, ui: &mut Ui, doc: &Document) -> Option<Value> {
        let theme = self.desktop.theme.for_panel(Panel::SessionView);
        let request = self.canvas.session_view.show(
            ui,
            doc,
            &self.state,
            &mut self.desktop.session_view,
            self.settings.zh,
            &theme,
            self.offline.is_none() && doc.error.is_none(),
        );
        // Another panel can win the frame or the bounded queue can reject it.
        self.canvas.session_view.selection.clone_from(&request);
        request
    }
}

impl View {
    /// Called by Arrangement after resolving the displayed order and automation lanes.
    /// Source indices are valid only within the pass that owns this snapshot.
    pub(crate) fn record_rows(
        &mut self,
        body: Rect,
        height: f32,
        visible: impl Iterator<Item = (usize, f32)>,
    ) {
        if self.align {
            self.lanes = Some(Lanes { body, height });
            self.rows.clear();
            self.rows.extend(visible);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        preferences: &mut Preferences,
        zh: bool,
        theme: &Theme,
        selectable: bool,
    ) -> Option<Value> {
        let rect = ui.available_rect_before_wrap();
        let direction = preferences.direction(self.placement);
        let lanes = self.lanes.filter(|_| direction == Direction::Rows);
        let mut body = rect;
        if let Some(lanes) = lanes {
            body.min.y = lanes.body.top().max(rect.top());
            body.max.y = lanes.body.bottom().min(rect.bottom());
        } else {
            body.min.y += (ui.spacing().interact_size.y + 8.).max(34.);
        }
        let mut tools = rect;
        tools.max.y = body.top().min(rect.bottom());
        if tools.is_positive() {
            let mut bar = layout::child(
                ui,
                tools,
                ui.id().with("direction"),
                Layout::left_to_right(Align::Center),
            );
            self.toolbar(&mut bar, preferences, zh, theme);
        }
        if !body.is_positive() {
            return None;
        }
        let mut matrix = layout::child(
            ui,
            body,
            ui.id().with("matrix"),
            Layout::top_down(Align::Min),
        );
        let Some(project) = doc.project.as_ref().filter(|p| !p.tracks.is_empty()) else {
            matrix.centered_and_justified(|ui| ui.label(tr(zh, "No tracks to display")));
            return None;
        };
        if !selectable {
            matrix.disable();
        }
        grid::Matrix::new(project, status, theme, zh).show(
            &mut matrix,
            direction,
            lanes,
            &self.rows,
        )
    }
}

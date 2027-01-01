//! Track automation and shared curves in the desktop curve editor.
mod automation;
mod bind;
mod canvas;
mod chain;
mod edit;
mod grid;
mod handoff;
mod lane_sizes;
mod point_tools;
#[cfg(test)]
mod tests;
mod toolbar;
mod tracks;
mod transfer;
mod viewport;

pub(crate) use tracks::{TrackRow, Tracks};

use crate::{
    Action, Studio,
    actions::Hints,
    layout::{self, Panel},
    theme::Theme,
    tr,
};
use edit::{Batch, Edit, Lane, Sample, Selection, Transform};
use egui::*;
use grid::GridOptions;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use velto_protocol::time_snap::{SnapMode, TimeSnap};
use velto_protocol::{BeatRange, Document, Project, Status, curves::*, quantize as q};
use viewport::{Plot, Viewport};

fn same(a: f64, b: f64) -> bool {
    BeatRange::same_beat(a, b)
}

fn graph_active(response: &Response) -> bool {
    response.enabled()
        && (response.is_pointer_button_down_on()
            || response.clicked()
            || response.secondary_clicked())
}

#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
enum Tool {
    Select,
    #[default]
    Pencil,
    Line,
    Bezier,
    Step,
    Pick,
    Erase,
    Smooth,
}

const TOOLS: [(Tool, Action); 8] = [
    (Tool::Select, Action::CurveSelect),
    (Tool::Pencil, Action::CurvePencil),
    (Tool::Line, Action::CurveLine),
    (Tool::Bezier, Action::CurveBezier),
    (Tool::Step, Action::CurveStep),
    (Tool::Pick, Action::CurvePick),
    (Tool::Erase, Action::CurveErase),
    (Tool::Smooth, Action::CurveSmooth),
];

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    tool: Tool,
    track_tool: Tool,
    grid: GridOptions,
    overlay: bool,
    piano: bool,
    width: f32,
    radius: f32,
    tint: Option<Color32>,
    lane_height: f32,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    lane_heights: BTreeMap<String, BTreeMap<String, f32>>,
    spacing: f32,
    pressure: f32,
    brush: f32,
    mode: BrushMode,
    mix: f64,
    tension: f64,
    smoothing: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tool: Tool::Pencil,
            track_tool: Tool::Select,
            grid: Default::default(),
            overlay: false,
            piano: false,
            width: 2.,
            radius: 3.,
            tint: None,
            lane_height: 140.,
            lane_heights: BTreeMap::new(),
            spacing: 0.,
            pressure: 0.,
            brush: 7.,
            mode: BrushMode::Replace,
            mix: 0.5,
            tension: 0.4,
            smoothing: 0.65,
        }
    }
}

impl Settings {
    pub(crate) fn describe_tool(&self, host: Option<Panel>) -> &str {
        let active = if host == Some(Panel::Arrangement) {
            self.track_tool
        } else {
            self.tool
        };
        let action = TOOLS.iter().find(|(tool, _)| *tool == active).unwrap().1;
        action.id().trim_start_matches("curve.")
    }

    pub(crate) fn time_snapping(&self) -> bool {
        self.grid.live[0]
    }

    pub fn normalize(&mut self) {
        self.width = self.width.clamp(0.5, 6.);
        self.radius = self.radius.clamp(1., 8.);
        self.lane_height = self.lane_height.clamp(72., 380.);
        self.normalize_lane_heights();
        self.spacing = self.spacing.clamp(0., 32.);
        self.pressure = self.pressure.clamp(0., 1.);
        self.brush = self.brush.clamp(1., 60.);
        self.mix = self.mix.clamp(0., 1.);
        self.tension = self.tension.clamp(0., 0.5);
        self.smoothing = self.smoothing.clamp(0., 1.);
    }
}

struct Preview {
    display: handoff::Display,
    batch: Batch,
}

#[derive(Default)]
pub(crate) struct Editor {
    revision: Option<u64>,
    automation: Option<automation::TrackPoints>,
    touched: bool,
    lanes: Vec<String>,
    pending_lane: Option<(u64, String)>,
    focus: String,
    multi: bool,
    selected: Selection,
    clipboard: Vec<CurvePoint>,
    draft: Option<Curves>,
    track_binding: Option<CurveInstance>,
    shared_edit: Option<(Id, u64, String)>,
    binding: bind::Binding,
    transfer: transfer::Transfer,
    chain: chain::Draft,
    transform: Transform,
    picked: Option<Sample>,
    drag: Option<canvas::Drag>,
    preview: Option<Preview>,
    submitted: handoff::Submitted,
    message: String,
    embedded: Option<(Panel, ViewportId, Rect)>,
    embedded_graphs: Vec<(Panel, Id)>,
    viewport: Viewport,
}

/// Confirmation boundary shared by gestures, operations and imported path previews.
/// Keep the revision returned by the preview even if a new snapshot arrives.
pub(crate) fn edit_request(
    doc: &Document,
    revision: u64,
    changes: Vec<CurveChange>,
) -> Result<Value, String> {
    if doc.revision != revision || doc.error.is_some() {
        return Err("Project changed. Reopen the preview.".into());
    }
    let project = doc.project.as_ref().ok_or("No project.")?;
    project.curves.edited(project, changes.clone())?;
    Ok(json!({"op":"edit_curves","revision":revision,"changes":changes}))
}

impl Editor {
    pub(crate) fn rejected(&mut self, reply: &Value) {
        self.pending_lane = None;
        self.message = reply["error"]
            .as_str()
            .unwrap_or("Operation failed")
            .to_string();
    }

    pub fn refresh(&mut self, doc: &Document, status: &Status) {
        self.touched = false;
        if self
            .drag
            .as_ref()
            .is_some_and(|g| g.revision != doc.revision)
            || self.preview.as_ref().is_some_and(|p| !p.display.valid(doc))
            || doc.error.is_some()
        {
            self.cancel();
        }
        let Some(project) = &doc.project else { return };
        if self.revision.is_none() && project.curves.instances.is_empty() {
            self.automation = automation::TrackPoints::initial(project, status);
        }
        if self.revision.replace(doc.revision) == Some(doc.revision) {
            return;
        }
        if let Some(points) = &mut self.automation {
            points.cancel();
        }
        let editing_track = self.embedded.is_some_and(|(p, ..)| p == Panel::Arrangement);
        self.draft = self
            .draft
            .take()
            .filter(|_| editing_track)
            .and_then(|draft| tracks::target::refresh_draft(project, draft.instances.first()?));
        self.shared_edit = None;
        self.embedded_graphs.clear();
        let c = &project.curves;
        if let Some((revision, id)) = &self.pending_lane
            && *revision != doc.revision
        {
            let id = id.clone();
            self.pending_lane = None;
            if (!editing_track || self.focus == id) && Lane::get(c, &id).is_some() {
                if !self.lanes.contains(&id) {
                    self.lanes.push(id.clone());
                }
                self.focus_lane(&id);
            }
        }
        self.lanes
            .retain(|id| c.instances.iter().any(|i| i.id == *id));
        if self.lanes.is_empty()
            && let Some(i) = c
                .instances
                .iter()
                .find(|i| {
                    Target::parse(&i.target)
                        .is_some_and(|t| Some(t.track()) == status.track.as_deref())
                })
                .or_else(|| c.instances.first())
        {
            self.lanes.push(i.id.clone());
        }
        if editing_track {
            // The first lane in the separate Curves panel can belong to another
            // track. Never direct Arrangement shortcuts there after a refresh.
            let current = Lane::get(self.draft.as_ref().unwrap_or(c), &self.focus);
            if !current.is_some_and(|lane| self.track_binding.as_ref() == Some(lane.i)) {
                self.focus_lane("");
            }
        } else if !self.lanes.contains(&self.focus) {
            self.focus = self.lanes.first().cloned().unwrap_or_default();
        }
        let c = self.draft.as_ref().unwrap_or(c);
        self.selected.retain(|id, ids| {
            let Some(s) = c.source(id) else { return false };
            let valid: HashSet<_> = s.points.iter().map(|p| p.id.as_str()).collect();
            ids.retain(|id| valid.contains(id.as_str()));
            !ids.is_empty()
                && (self.draft.is_some()
                    || self
                        .lanes
                        .iter()
                        .any(|i| Lane::get(c, i).is_some_and(|l| l.s.id == *id)))
        });
    }

    pub fn cancel(&mut self) {
        if let Some(points) = &mut self.automation {
            points.cancel();
        }
        self.drag = None;
        self.preview = None;
        self.message.clear();
    }

    pub fn finish_frame(&mut self) {
        if let Some(points) = &mut self.automation {
            points.finish_frame();
        }
        if self.drag.is_some() && !self.touched {
            self.cancel();
        }
    }

    pub fn context_panel(&mut self, ctx: &Context, panel: Panel) -> Panel {
        // Mouse bindings capture the tool before panels draw. Use egui's hit on
        // the displayed graph so the first press already belongs to its lane.
        if ctx.input(|i| i.pointer.any_pressed())
            && let Some(graph) = self
                .embedded_graphs
                .iter()
                .filter(|(host, _)| *host == panel)
                .filter_map(|&(_, id)| ctx.read_response(id))
                .find(graph_active)
        {
            self.embedded = Some((panel, ctx.viewport_id(), graph.interact_rect));
        }
        self.embedded_graphs.clear();
        if panel == Panel::Curves && ctx.input(|i| i.focused) {
            self.embedded = None;
            if (self.draft.is_some() || self.focus.is_empty())
                && self.drag.is_none()
                && self.preview.is_none()
            {
                self.focus_lane(&self.lanes.first().cloned().unwrap_or_default());
            }
        }
        if let Some((host, view, rect)) = self.embedded
            && view == ctx.viewport_id()
        {
            if panel != host
                || ctx.input(|i| {
                    i.pointer.any_pressed()
                        && i.pointer
                            .interact_pos()
                            .is_none_or(|pos| !rect.contains(pos))
                })
            {
                self.embedded = None;
            } else {
                return Panel::Curves;
            }
        }
        panel
    }

    /// Editing shortcuts target Curves, but timeline navigation belongs to the host.
    pub(crate) fn embedded_host(&self, ctx: &Context) -> Option<Panel> {
        let (host, view, _) = self.embedded?;
        (view == ctx.viewport_id()).then_some(host)
    }

    fn targets(&self) -> Vec<String> {
        std::iter::once(&self.focus)
            .filter(|s| !s.is_empty())
            .chain(
                self.lanes
                    .iter()
                    .filter(|s| self.multi && self.draft.is_none() && **s != self.focus),
            )
            .cloned()
            .collect()
    }

    fn focus_lane(&mut self, id: &str) {
        if self.focus != id {
            self.focus = id.into();
            self.draft = None;
            self.track_binding = None;
            self.selected.clear();
            self.picked = None;
            self.cancel();
        }
    }

    fn stage(&mut self, ctx: &Context, doc: &Document, op: Edit<'_>, settings: &Settings) {
        self.stage_at(ctx, doc, op, settings, None);
    }

    fn stage_at(
        &mut self,
        ctx: &Context,
        doc: &Document,
        op: Edit<'_>,
        settings: &Settings,
        snap: Option<TimeSnap>,
    ) {
        self.preview = None;
        let Some(project) = doc.project.as_ref() else {
            return;
        };
        let submitted = self.submitted.read(ctx, doc);
        let draft = self
            .draft
            .as_ref()
            .filter(|c| Lane::get(c, &self.focus).is_some());
        let curves = draft.unwrap_or(&project.curves);
        if self.embedded.is_some_and(|(p, ..)| p == Panel::Arrangement)
            && let Some(lane) = Lane::get(curves, &self.focus)
            && !self.shared_allowed(doc, lane)
        {
            self.message =
                "Choose Points to edit the shared source or detach this instance.".into();
            return;
        }
        let lanes = self
            .targets()
            .into_iter()
            .map(|id| submitted.lane(curves, &id));
        let result = Batch::build(project, lanes, &self.selected, op, settings, snap).and_then(
            |mut batch| {
                if batch.changes.is_empty() {
                    return Ok(None);
                }
                if let Some(draft) = draft {
                    batch.changes.splice(
                        0..0,
                        [
                            CurveChange::AddSource {
                                source: draft.sources[0].clone(),
                            },
                            CurveChange::AddInstance {
                                instance: draft.instances[0].clone(),
                            },
                        ],
                    );
                }
                let curves = project.curves.edited(project, batch.changes.clone())?;
                Ok(Some(Preview {
                    display: handoff::Display::new(doc, &batch, curves),
                    batch,
                }))
            },
        );
        match result {
            Ok(preview) => {
                self.preview = preview;
                self.message.clear();
            }
            Err(message) => self.message = message,
        }
    }

    fn request(
        &mut self,
        doc: &Document,
        revision: u64,
        changes: Vec<CurveChange>,
    ) -> Option<Value> {
        match edit_request(doc, revision, changes) {
            Ok(cmd) => {
                self.message.clear();
                Some(cmd)
            }
            Err(msg) => {
                self.message = msg;
                None
            }
        }
    }

    fn apply(&mut self, ctx: &Context, doc: &Document) -> Option<Value> {
        let p = self.preview.take()?;
        if !p.display.valid(doc) {
            self.message = "Project changed. Reopen the preview.".into();
            return None;
        }
        let native = self
            .draft
            .as_ref()
            .and_then(|draft| tracks::target::native_edit(doc, draft, &p.display.curves));
        let request = if let Some(edit) = native {
            edit
        } else {
            let request = self.request(doc, doc.revision, p.batch.changes)?;
            if self.draft.is_some() {
                self.pending_lane = Some((doc.revision, self.focus.clone()));
            }
            request
        };
        self.submitted.stage(ctx, &request, p.display);
        Some(request)
    }

    pub fn command(
        &mut self,
        ctx: &Context,
        action: Action,
        doc: &Document,
        settings: &mut Settings,
    ) -> Option<Value> {
        use Action::*;
        if self.transfer.showing(ctx, doc) {
            match action {
                CurveApply => return self.transfer.apply(ctx, doc),
                CurveCancel | CurveTransfer => self.transfer.close(),
                _ => {}
            }
            return None;
        }
        if action == CurveTransfer && self.drag.is_none() {
            self.cancel();
            self.automation = None;
            self.transfer.open = true;
            return None;
        }
        if action == CurveCancel {
            self.cancel();
            return None;
        }
        // A shortcut in Track points must never edit a hidden shared source.
        if self.automation.is_some() && self.embedded.is_none() {
            return None;
        }
        if self.drag.is_some() {
            return None;
        }
        if action == CurveApply {
            return self.apply(ctx, doc);
        }
        if let Some((tool, _)) = TOOLS.iter().find(|(_, a)| *a == action) {
            self.cancel();
            if self.embedded.is_some_and(|(p, ..)| p == Panel::Arrangement) {
                settings.track_tool = *tool;
            } else {
                settings.tool = *tool;
            }
            return None;
        }
        let project = doc.project.as_ref()?;
        self.cancel();
        match action {
            CurveAll => {
                self.selected.clear();
                let submitted = self.submitted.read(ctx, doc);
                for id in self.targets() {
                    let lane =
                        submitted.lane(self.draft.as_ref().unwrap_or(&project.curves), &id)?;
                    self.selected.insert(
                        lane.s.id.clone(),
                        lane.s.points.iter().map(|p| p.id.clone()).collect(),
                    );
                }
            }
            CurveSnapX => settings.grid.live[0] ^= true,
            CurveSnapY => settings.grid.live[1] ^= true,
            CurveQuantize => self.stage(ctx, doc, Edit::Quantize, settings),
            CurveResample => self.stage(ctx, doc, Edit::Resample, settings),
            CurveStaircase => self.stage(ctx, doc, Edit::Staircase, settings),
            CurveDelete => {
                self.stage(ctx, doc, Edit::Delete, settings);
                return self.apply(ctx, doc);
            }
            CurveDetach => {
                let lane = Lane::get(&project.curves, &self.focus)?;
                let source = bind::unused(&project.curves, &format!("shape_{}_", doc.revision));
                return self.request(
                    doc,
                    doc.revision,
                    vec![CurveChange::Detach {
                        id: lane.i.id.clone(),
                        source,
                    }],
                );
            }
            _ => {}
        }
        None
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Ruler {
    pub snap_origin: f64,
    pub left: f32,
    pub right: f32,
    pub visible: BeatRange,
}

impl Studio {
    pub(crate) fn timeline_panel(
        &mut self,
        ui: &mut Ui,
        host: Panel,
        doc: &Document,
    ) -> Option<Value> {
        let mut t = self.desktop.theme.for_panel(host);
        let zh = self.settings.zh;
        self.canvas.curve_ruler = None;
        self.canvas.snap_mode = self.desktop.snap_mode;
        let hints = &self.extensions.hints;
        if host == Panel::Arrangement {
            if self.offline.is_some() {
                ui.disable();
            }
            let command = self.canvas.arrangement(
                ui,
                doc,
                &self.state,
                zh,
                &t,
                self.desktop.grid,
                t.row,
                &mut self.desktop.workspace.track_header_width,
                hints,
            );
            return self.track_automation(ui, doc, &t).or(command);
        }
        if let (Some(project), Some(track)) = (&doc.project, self.state.track.as_deref()) {
            self.canvas
                .set_ghost_note_defaults(project.other_group_tracks(track));
        }
        self.canvas
            .ghost_notes_toolbar(ui, doc, &self.state, zh, hints);
        let enabled = !self.desktop.workspace.disabled.contains(&Panel::Curves);
        let show = &mut self.desktop.curves.piano;
        let rect = ui.available_rect_before_wrap();
        let mut top = rect;
        let was_shown = *show;
        let open = enabled && was_shown && rect.height() > 142.;
        if open {
            top.max.y -= (rect.height() * 0.45).clamp(85., self.desktop.curves.lane_height + 32.);
        }
        let mut main = layout::child(
            ui,
            top,
            ui.id().with("timeline"),
            Layout::top_down(Align::Min),
        );
        let command = self.canvas.piano(
            &mut main,
            doc,
            &self.state,
            zh,
            &mut t,
            self.desktop.grid,
            hints,
        );
        self.desktop.theme.base.canvas = t.canvas;
        if self.desktop.piano_scale != self.canvas.piano_scale {
            self.desktop
                .piano_scale
                .clone_from(&self.canvas.piano_scale);
        }
        let cmd = self
            .canvas
            .key_map
            .show(ui, doc, zh, &mut self.desktop.piano_key_presets)
            .or(command);
        if !enabled {
            return cmd;
        }
        let right = self
            .canvas
            .curve_ruler
            .map_or(rect.left() + 64., |r| r.left);
        let button = Rect::from_min_max(
            pos2((right - 63.).max(rect.left()), rect.top() + 1.),
            pos2(right - 2., rect.top() + 21.),
        );
        ui.painter().rect_filled(button, 0, t.panel);
        if ui
            .put(button, Button::selectable(*show, tr(zh, "Curves")))
            .on_hover_text(tr(zh, "Toggle curve lanes"))
            .clicked()
        {
            *show = !*show;
        }
        if *show != was_shown {
            self.curves.cancel();
            self.curves.embedded = None;
        }
        if !open {
            return cmd;
        }
        let lower = Rect::from_min_max(top.left_bottom(), rect.max);
        if ui.input(|i| i.pointer.primary_pressed()) && ui.rect_contains_pointer(lower) {
            self.curves.embedded = Some((host, ui.ctx().viewport_id(), lower));
        }
        let mut child = layout::child(
            ui,
            lower,
            ui.id().with("curves"),
            Layout::top_down(Align::Min),
        );
        self.curve_panel(&mut child, doc, Some(host)).or(cmd)
    }

    pub(crate) fn curve_panel(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        host: Option<Panel>,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        if doc.error.is_some() || self.offline.is_some() {
            ui.disable();
        }
        let zh = self.settings.zh;
        let t = &self.desktop.theme.for_panel(Panel::Curves);
        let ed = &mut self.curves;
        if ed.transfer.showing(ui.ctx(), doc) {
            return ed
                .transfer
                .show(ui, doc, &self.state, &self.extensions.hints, zh);
        }
        if host.is_none() {
            ed.viewport.set_length(project.beats());
            ed.automation_tabs(ui, project, &self.state, zh);
            if let Some(points) = &mut ed.automation {
                return points.show(
                    ui,
                    doc,
                    &self.state,
                    &self.desktop,
                    &self.extensions,
                    self.views.last(),
                    &mut ed.viewport,
                    zh,
                );
            }
        }
        let settings = &mut self.desktop.curves;
        let request = ed.toolbar(
            ui,
            doc,
            &self.state,
            settings,
            &self.extensions.hints,
            zh,
            host.is_none(),
        );
        if !ed.message.is_empty() {
            ui.colored_label(t.warning, tr(zh, &ed.message));
        }
        if ed.lanes.is_empty() {
            ui.centered_and_justified(|ui| ui.label(tr(zh, "Add a target to start a curve.")));
            return request;
        }
        let bypass = self.desktop.gestures.bypass_snap(ui.input(|i| i.modifiers));
        // A missing host ruler (e.g. no selected MIDI clip) has no editable time range.
        let ruler = match (host, self.canvas.curve_ruler) {
            (Some(_), None) => return request,
            (Some(_), ruler) => ruler,
            (None, _) => None,
        };
        ed.canvas(
            ui,
            doc,
            project,
            settings,
            t,
            ruler,
            self.state.beat,
            self.desktop.grid,
            zh,
            self.desktop.snap_mode.effective(bypass),
        )
        .or(request)
    }
}

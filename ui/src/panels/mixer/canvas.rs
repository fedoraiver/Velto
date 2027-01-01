//! Input belongs to the pressed viewport and snapshot. Only a valid release
//! changes the saved positions. The camera and marquee are local to this view.
use super::{
    MASTER,
    board::{Board, Metrics, Rects, ids},
    viewport::{Camera, GUTTER},
};
use crate::{
    patchbay::nodes::Wiring,
    theme::{Theme, Transition},
    widgets::pointer_cancelled,
};
use egui::*;
use std::collections::HashSet;
use velto_protocol::Project;

#[derive(Clone, Copy)]
pub(super) enum Tool {
    Arrange,
    Row,
}

#[derive(Clone)]
enum Gesture {
    Move(HashSet<String>),
    Box,
    Pan,
}

#[derive(Clone)]
struct Drag {
    snapshot: Id,
    frame: u64,
    owner: Id,
    origin: Pos2,
    gesture: Gesture,
    started: bool,
}

// Let egui cancel an active drag through its normal drag-and-drop handling.
// Layout data never leaves the owning canvas.
struct Capture(Id);

#[derive(Clone)]
struct Motion {
    from: Rects,
    start: f64,
}

#[derive(Default, Clone)]
pub(super) struct Canvas {
    pub modulation: crate::patchbay::modulation::Editor,
    pub camera: Camera,
    pub effect_lists: Vec<Rect>,
    pub pan: bool,
    pub selected: HashSet<String>,
    pub marquee: Option<Rect>,
    track: Option<String>,
    drag: Option<Drag>,
    motion: Option<Motion>,
}

pub(super) struct Scene<'a> {
    pub modulation: bool,
    pub project: &'a Project,
    pub internal: &'a HashSet<String>,
    pub view: Rect,
    pub metrics: Metrics,
    pub snapshot: Id,
    pub animate: bool,
}

impl Scene<'_> {
    fn rects(&self, board: &Board) -> Rects {
        let mut rects: Rects = ids(self.project)
            .map(|id| (id.to_owned(), self.metrics.bounds(board.0[id])))
            .collect();
        if self.modulation {
            for node in &self.project.modulation.nodes {
                let key = format!("modulator:{}", node.id);
                let at = self.metrics.bounds(board.0[&key]).min;
                rects.insert(
                    key,
                    Rect::from_min_size(at, vec2(self.metrics.size.x, 116.)),
                );
            }
        }
        rects
    }

    fn arranged_camera(&self, board: &Board, selected: &HashSet<String>) -> Camera {
        let bounds = |id: &str| self.metrics.bounds(board.0[id]).expand(GUTTER);
        let all = ids(self.project)
            .map(bounds)
            .fold(Rect::NOTHING, |all, r| all.union(r));
        // Mixer::channel hides routing and inserts below 88%. Keep some
        // headroom for uniform zoom round trips. Fit can still go smaller.
        let zoom = (self.view.size() / all.size()).min_elem().clamp(0.9, 1.);
        let visible = self.view.size() / zoom;
        let overflow = all.size() - visible;
        let focus = ids(self.project)
            .find(|&id| selected.contains(id))
            .or_else(|| ids(self.project).next())
            .map(bounds)
            .unwrap_or(all);
        // Center the axes that fit. On the others show the first inputs,
        // panning just enough to keep a selected card accessible.
        let shift = (focus.max - visible).min(focus.min) - all.min;
        let origin = all.min
            + shift.max(Vec2::ZERO).min(overflow.max(Vec2::ZERO))
            + overflow.min(Vec2::ZERO) * 0.5;
        Camera { origin, zoom }
    }
}

impl Canvas {
    pub fn sync(&mut self, project: &Project, current: &Option<String>) {
        if self.track != *current {
            self.selected = current.iter().cloned().collect();
            self.track = current.clone();
        }
        let existing = ids(project).collect::<HashSet<_>>();
        self.selected.retain(|id| {
            existing.contains(id.as_str())
                || (self.modulation.open
                    && id
                        .strip_prefix("modulator:")
                        .is_some_and(|key| project.modulation.nodes.iter().any(|n| n.id == key)))
        });
    }

    fn start(&mut self, ui: &Ui, response: &Response, snapshot: Id, gesture: Gesture) {
        if response.enabled()
            && response.is_pointer_button_down_on()
            && ui.input(|i| i.pointer.primary_pressed() && !pointer_cancelled(i))
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            self.drag = Some(Drag {
                snapshot,
                frame: ui.ctx().cumulative_frame_nr(),
                owner: response.id,
                origin,
                gesture,
                started: false,
            });
        }
    }

    pub fn title(&mut self, ui: &Ui, response: &Response, scene: &Scene<'_>, id: &str) -> bool {
        if response.clicked() && !ui.input(pointer_cancelled) {
            self.selected = HashSet::from([id.to_owned()]);
            return id != MASTER;
        }
        if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            let group = if self.selected.contains(id) {
                self.selected.clone()
            } else {
                HashSet::from([id.to_owned()])
            };
            self.start(ui, response, scene.snapshot, Gesture::Move(group));
        }
        false
    }

    pub fn background(&mut self, ui: &Ui, response: &Response, scene: &Scene<'_>) {
        if !self.pan && response.clicked() && !ui.input(pointer_cancelled) {
            self.selected.clear();
        }
        self.start(
            ui,
            response,
            scene.snapshot,
            if self.pan { Gesture::Pan } else { Gesture::Box },
        );
    }

    fn begin_motion(&mut self, ui: &Ui, from: Rects) {
        self.motion = Some(Motion {
            from,
            start: ui.input(|i| i.time),
        });
    }

    fn layout(
        &mut self,
        ui: &Ui,
        scene: &Scene<'_>,
        board: &mut Board,
        tool: Tool,
        wiring: &mut Wiring<'_>,
    ) {
        self.drag = None;
        let old = self.camera;
        let from = scene.animate.then(|| scene.rects(board));
        match tool {
            Tool::Row => {
                board.row(scene.project);
                self.camera = Camera::default();
            }
            Tool::Arrange => {
                if !board.arrange(scene.project, scene.internal, scene.metrics, |rects| {
                    wiring.verify(rects)
                }) {
                    return;
                }
                self.camera = scene.arranged_camera(board, &self.selected);
            }
        }
        if let Some(mut from) = from {
            // Project the old titles into the committed camera. Painting
            // interpolates positions while hit tests use the final layout.
            if old != self.camera {
                let before = old.transform(scene.view);
                let after = self.camera.transform(scene.view).inverse();
                for rect in from.values_mut() {
                    *rect = Rect::from_min_size(after * (before * rect.min), rect.size());
                }
            }
            self.begin_motion(ui, from);
        }
    }

    pub fn navigate(
        &mut self,
        ui: &mut Ui,
        scene: &Scene<'_>,
        board: &mut Board,
        tool: Option<Tool>,
        id: Id,
        theme: &Theme,
        wiring: &mut Wiring<'_>,
    ) -> bool {
        if !scene.animate || ui.input(|i| i.pointer.any_pressed()) {
            self.motion = None;
        }
        if let Some(tool) = tool {
            self.layout(ui, scene, board, tool, wiring);
        }
        let mut all = Rect::NOTHING;
        let mut selected = Rect::NOTHING;
        for key in ids(scene.project) {
            let r = scene.metrics.bounds(board.0[key]);
            all = all.union(r);
            if self.selected.contains(key)
                || (self.selected.is_empty() && self.track.as_deref().unwrap_or(MASTER) == key)
            {
                selected = selected.union(r);
            }
        }
        if scene.modulation {
            for node in &scene.project.modulation.nodes {
                let key = format!("modulator:{}", node.id);
                let at = scene.metrics.bounds(board.0[&key]).min;
                let r = Rect::from_min_size(at, vec2(scene.metrics.size.x, 116.));
                all = all.union(r);
                if self.selected.contains(&key) {
                    selected = selected.union(r);
                }
            }
        }
        // The insert list has a native ScrollArea. Its last painted clip
        // takes the wheel before canvas navigation, just like a popup.
        let scrolling_list = self
            .effect_lists
            .drain(..)
            .any(|r| ui.rect_contains_pointer(r))
            && ui.input(|i| {
                i.smooth_scroll_delta() != Vec2::ZERO
                    || i.events
                        .iter()
                        .any(|e| matches!(e, Event::MouseWheel { .. }))
            });
        let area = ui.max_rect();
        let mut nav = crate::layout::child(ui, area, id.with("zoom"), Layout::top_down(Align::Min));
        if scrolling_list {
            nav.visuals_mut().disabled_alpha = 1.;
            nav.disable();
        }
        self.camera.navigate(
            &mut nav,
            id,
            "mixer",
            scene.view,
            all,
            selected.is_positive().then_some(selected),
            theme,
        )
    }

    pub fn preview(&mut self, ui: &Ui, scene: &Scene<'_>, board: &mut Board) -> Rects {
        self.marquee = None;
        let mut rects = scene.rects(board);
        let Some(mut drag) = self.drag.take() else {
            return rects;
        };
        if drag.started {
            if !DragAndDrop::payload::<Capture>(ui.ctx()).is_some_and(|c| c.0 == drag.owner) {
                self.motion = None;
                return rects;
            }
            DragAndDrop::clear_payload(ui.ctx());
        }
        let frame = ui.ctx().cumulative_frame_nr();
        let (point, released, down, cancel) = ui.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_released(),
                i.pointer.primary_down(),
                pointer_cancelled(i) || i.pointer.button_pressed(PointerButton::Secondary),
            )
        });
        let Some(point) = point.filter(|p| {
            ui.is_enabled()
                && !cancel
                && drag.snapshot == scene.snapshot
                && frame <= drag.frame + 1
                && scene.view.contains(*p)
                && (released || down)
        }) else {
            self.motion = None;
            return rects;
        };
        let captured = if released {
            ui.ctx().drag_stopped_id()
        } else {
            ui.ctx().dragged_id()
        };
        if captured != Some(drag.owner) {
            if !released && !drag.started && captured.is_none() {
                drag.frame = frame;
                self.drag = Some(drag);
            } else {
                self.motion = None;
            }
            return rects;
        }
        let delta = (point - drag.origin) / self.camera.zoom;
        match &drag.gesture {
            Gesture::Move(group) => {
                if group.iter().any(|id| !rects.contains_key(id)) {
                    self.motion = None;
                    return rects;
                }
                if !drag.started && scene.animate {
                    self.begin_motion(ui, rects.clone());
                }
                for id in group {
                    let rect = rects.get_mut(id).unwrap();
                    *rect = rect.translate(delta);
                    if released {
                        board.0.get_mut(id).unwrap().at += delta / scene.metrics.pitch;
                    }
                }
                if released {
                    self.selected.clone_from(group);
                }
                ui.set_cursor_icon(CursorIcon::Grabbing);
            }
            Gesture::Box => {
                let area = self.camera.transform(scene.view).inverse()
                    * Rect::from_two_pos(drag.origin, point);
                if released {
                    self.selected = rects
                        .iter()
                        .filter(|(_, r)| r.intersects(area))
                        .map(|(id, _)| id.clone())
                        .collect();
                } else {
                    self.marquee = Some(area);
                }
                ui.set_cursor_icon(CursorIcon::Crosshair);
            }
            Gesture::Pan => {
                let bounds = rects.values().fold(Rect::NOTHING, |all, &r| all.union(r));
                let delta = self.camera.pan_delta(scene.view, bounds, delta);
                if released {
                    self.camera.origin -= delta;
                } else {
                    for rect in rects.values_mut() {
                        *rect = rect.translate(delta);
                    }
                }
                ui.set_cursor_icon(CursorIcon::Grabbing);
            }
        }
        if !released {
            DragAndDrop::set_payload(ui.ctx(), Capture(drag.owner));
            drag.frame = frame;
            drag.started = true;
            self.drag = Some(drag);
        }
        rects
    }

    pub fn display(&mut self, ui: &Ui, target: &Rects) -> Option<Rects> {
        let motion = self.motion.as_ref()?;
        let t = Transition::Reorder.progress(ui.input(|i| i.time) - motion.start);
        if t >= 1. {
            self.motion = None;
            return None;
        }
        ui.ctx().request_repaint();
        Some(
            target
                .iter()
                .map(|(id, &to)| {
                    let from = motion.from.get(id).copied().unwrap_or(to);
                    (
                        id.clone(),
                        Rect::from_min_max(from.min.lerp(to.min, t), from.max.lerp(to.max, t)),
                    )
                })
                .collect(),
        )
    }
}

//! Input belongs to the pressed viewport and snapshot. Only a valid release
//! changes the saved positions. The camera and marquee are local to this view.
use super::{
    MASTER,
    board::{Board, Camera, Metrics, Rects, ids},
};
use crate::{theme::Transition, widgets::pointer_cancelled};
use egui::*;
use std::collections::HashSet;
use velto_protocol::Project;

#[derive(Clone, Copy)]
pub(super) enum Tool {
    Arrange,
    Row,
    Fit,
    Focus,
    Zoom(f32),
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
    button: PointerButton,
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
    pub camera: Camera,
    pub pan: bool,
    pub selected: HashSet<String>,
    pub marquee: Option<Rect>,
    track: Option<String>,
    drag: Option<Drag>,
    motion: Option<Motion>,
}

pub(super) struct Scene<'a> {
    pub project: &'a Project,
    pub view: Rect,
    pub metrics: Metrics,
    pub snapshot: Id,
    pub animate: bool,
}

impl Scene<'_> {
    fn rects(&self, board: &Board, camera: Camera) -> Rects {
        ids(self.project)
            .map(|id| {
                let world = self.metrics.bounds(board.0[id]);
                (id.to_owned(), camera.project(self.view, world))
            })
            .collect()
    }
}

impl Canvas {
    pub fn sync(&mut self, project: &Project, current: &Option<String>) {
        if self.track != *current {
            self.selected = current.iter().cloned().collect();
            self.track = current.clone();
        }
        let existing = ids(project).collect::<HashSet<_>>();
        self.selected.retain(|id| existing.contains(id.as_str()));
    }

    fn start(
        &mut self,
        ui: &Ui,
        response: &Response,
        snapshot: Id,
        button: PointerButton,
        gesture: Gesture,
    ) {
        if response.enabled()
            && (response.is_pointer_button_down_on()
                || button == PointerButton::Middle && ui.rect_contains_pointer(response.rect))
            && ui.input(|i| i.pointer.button_pressed(button) && !pointer_cancelled(i))
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            self.drag = Some(Drag {
                snapshot,
                frame: ui.ctx().cumulative_frame_nr(),
                owner: response.id,
                button,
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
            self.start(
                ui,
                response,
                scene.snapshot,
                PointerButton::Primary,
                Gesture::Move(group),
            );
        }
        false
    }

    pub fn background(&mut self, ui: &Ui, response: &Response, scene: &Scene<'_>) {
        if response.clicked() && !ui.input(pointer_cancelled) {
            self.selected.clear();
        }
        self.start(
            ui,
            response,
            scene.snapshot,
            PointerButton::Primary,
            if self.pan { Gesture::Pan } else { Gesture::Box },
        );
        self.start(
            ui,
            response,
            scene.snapshot,
            PointerButton::Middle,
            Gesture::Pan,
        );
    }

    fn begin_motion(&mut self, ui: &Ui, scene: &Scene<'_>, from: &Rects) {
        if scene.animate {
            self.motion = Some(Motion {
                from: from.clone(),
                start: ui.input(|i| i.time),
            });
        }
    }

    fn tool(&mut self, scene: &Scene<'_>, board: &mut Board, tool: Tool) {
        let view = scene.view;
        match tool {
            Tool::Row => {
                board.row(scene.project);
                self.camera = Camera::default();
                return;
            }
            Tool::Arrange if !board.arrange(scene.project) => return,
            Tool::Zoom(factor) => {
                self.camera
                    .zoom_at(view.size() * 0.5, self.camera.zoom * factor);
                return;
            }
            _ => {}
        }
        let focus = matches!(tool, Tool::Focus);
        let mut world = Rect::NOTHING;
        for id in ids(scene.project) {
            if !focus
                || self.selected.contains(id)
                || (self.selected.is_empty() && self.track.as_deref().unwrap_or(MASTER) == id)
            {
                world = world.union(scene.metrics.bounds(board.0[id]));
            }
        }
        self.camera
            .fit(view, world, focus && self.selected.len() <= 1);
    }

    pub fn preview(
        &mut self,
        ui: &Ui,
        scene: &Scene<'_>,
        board: &mut Board,
        tool: Option<Tool>,
    ) -> Rects {
        self.marquee = None;
        let mut rects = scene.rects(board, self.camera);
        if !scene.animate || ui.input(|i| i.pointer.any_pressed()) {
            self.motion = None;
        }
        if let Some(tool) = tool {
            self.drag = None;
            if !matches!(tool, Tool::Zoom(_)) {
                self.begin_motion(ui, scene, &rects);
            }
            self.tool(scene, board, tool);
            return scene.rects(board, self.camera);
        }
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
                i.pointer.button_released(drag.button),
                i.pointer.button_down(drag.button),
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
        if drag.button != PointerButton::Middle && captured != Some(drag.owner) {
            if !released && !drag.started && captured.is_none() {
                drag.frame = frame;
                self.drag = Some(drag);
            } else {
                self.motion = None;
            }
            return rects;
        }
        let delta = point - drag.origin;
        match &drag.gesture {
            Gesture::Move(group) => {
                if group.iter().any(|id| !rects.contains_key(id)) {
                    self.motion = None;
                    return rects;
                }
                if !drag.started {
                    self.begin_motion(ui, scene, &rects);
                }
                for id in group {
                    let rect = rects.get_mut(id).unwrap();
                    *rect = rect.translate(delta);
                    if released {
                        board.0.get_mut(id).unwrap().at +=
                            delta / self.camera.zoom / scene.metrics.pitch;
                    }
                }
                if released {
                    self.selected.clone_from(group);
                }
                ui.set_cursor_icon(CursorIcon::Grabbing);
            }
            Gesture::Box => {
                let area = Rect::from_two_pos(drag.origin, point);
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
                for rect in rects.values_mut() {
                    *rect = rect.translate(delta);
                }
                if released {
                    self.camera.offset += delta;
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

    pub fn scroll(&mut self, ui: &Ui, view: Rect) {
        if !ui.is_enabled() || self.drag.is_some() || !ui.rect_contains_pointer(view) {
            return;
        }
        if let Some(pos) = ui.input(|i| i.pointer.hover_pos().filter(|_| !i.pointer.any_down())) {
            let (scroll, factor) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
            if factor != 1. {
                self.camera
                    .zoom_at(pos - view.min, self.camera.zoom * factor);
            } else if scroll != Vec2::ZERO {
                self.camera.offset += scroll;
            } else {
                return;
            }
            self.motion = None;
            ui.ctx().request_repaint();
        }
    }
}

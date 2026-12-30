//! Saved node positions are fractional column and row distances. Theme changes
//! can resize strips and their gutters without changing a project's layout.
use super::MASTER;
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use velto_protocol::Project;

pub(crate) type Layouts = BTreeMap<String, Board>;
pub(super) type Rects = HashMap<String, Rect>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Node {
    pub at: Pos2,
    pub folded: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Board(pub(super) BTreeMap<String, Node>);

pub(super) fn ids(project: &Project) -> impl Iterator<Item = &str> {
    project.tracks.iter().map(|t| t.id.as_str()).chain([MASTER])
}

impl Board {
    pub fn sync(&mut self, project: &Project) {
        // Keep deleted positions for undo, but never include them in fit or hit tests.
        let mut x = 0_f32;
        for node in ids(project).filter_map(|id| self.0.get(id)) {
            if node.at.is_finite() {
                x = x.max(node.at.x + 1.);
            }
        }
        for id in ids(project) {
            if !self.0.contains_key(id) {
                self.0.insert(
                    id.into(),
                    Node {
                        at: pos2(x, 0.),
                        folded: false,
                    },
                );
                x += 1.;
            }
        }
    }

    pub fn row(&mut self, project: &Project) {
        for (i, id) in ids(project).enumerate() {
            self.0.get_mut(id).unwrap().at = pos2(i as f32, 0.);
        }
    }

    pub fn arrange(&mut self, project: &Project) -> bool {
        // Include sends and sidechains, even on currently muted channels.
        let Ok(plan) = project.routing() else {
            return false;
        };
        let master = project.tracks.len();
        let mut depth = vec![0usize; master + 1];
        for &i in &plan.order {
            for edge in &plan.edges[i] {
                let j = edge.target.unwrap_or(master);
                depth[j] = depth[j].max(depth[i] + 1);
            }
        }
        let mut heights = vec![0usize; master + 1];
        for &column in &depth {
            heights[column] += 1;
        }
        let tallest = heights.iter().copied().max().unwrap_or(1);
        let mut rows = heights
            .iter()
            .map(|&h| (tallest - h) as f32 * 0.5)
            .collect::<Vec<_>>();
        for (id, col) in ids(project).zip(depth) {
            self.0.get_mut(id).unwrap().at = pos2(col as f32, rows[col]);
            rows[col] += 1.;
        }
        true
    }
}

#[derive(Clone, Copy)]
pub(super) struct Metrics {
    pub size: Vec2,
    pub folded: f32,
    pub pitch: Vec2,
}

impl Metrics {
    pub fn bounds(self, node: Node) -> Rect {
        let height = if node.folded {
            self.folded
        } else {
            self.size.y
        };
        Rect::from_min_size(
            (node.at.to_vec2() * self.pitch).to_pos2(),
            vec2(self.size.x, height),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Camera {
    pub offset: Vec2,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            offset: vec2(22., 12.),
            zoom: 1.,
        }
    }
}

impl Camera {
    pub fn project(self, view: Rect, world: Rect) -> Rect {
        Rect::from_min_size(
            view.min + self.offset + world.min.to_vec2() * self.zoom,
            world.size() * self.zoom,
        )
    }

    pub fn zoom_at(&mut self, pivot: Vec2, zoom: f32) {
        let zoom = zoom.clamp(0.00001, 2.);
        self.offset = pivot + (self.offset - pivot) * (zoom / self.zoom);
        self.zoom = zoom;
    }

    pub fn fit(&mut self, view: Rect, world: Rect, focus: bool) {
        if !view.is_positive() || !world.is_positive() {
            return;
        }
        let room = (view.size() - Vec2::splat(40.)).max(Vec2::splat(1.));
        let scale = room / world.size();
        self.zoom = if focus {
            // Keep the controls readable even in a short dock.
            scale.x.clamp(1., 1.25)
        } else {
            scale.x.min(scale.y).clamp(0.00001, 1.)
        };
        self.offset = view.size() * 0.5 - world.center().to_vec2() * self.zoom;
        if focus && world.height() * self.zoom > room.y {
            self.offset.y = 12. - world.top() * self.zoom;
        }
    }
}

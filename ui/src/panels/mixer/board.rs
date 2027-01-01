//! Saved node positions are fractional column and row distances. Theme changes
//! can resize strips and their gutters without changing a project's layout.
mod arrange;
#[cfg(test)]
mod tests;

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
    pub(super) fn sync_modulation(&mut self, project: &Project, metrics: Metrics) -> Option<Pos2> {
        let x = ids(project).map(|id| self.0[id].at.x).fold(0., f32::min) - 1.;
        let mut added = None;
        let mut occupied: Vec<_> = project
            .modulation
            .nodes
            .iter()
            .filter_map(|node| self.0.get(&format!("modulator:{}", node.id)).map(|n| n.at))
            .collect();
        for node in &project.modulation.nodes {
            let key = format!("modulator:{}", node.id);
            self.0.entry(key).or_insert_with(|| {
                let mut at = pos2(x, 0.);
                let step = 148. / metrics.pitch.y;
                while occupied
                    .iter()
                    .any(|p| (p.x - x).abs() < 0.9 && (p.y - at.y).abs() < step * 0.95)
                {
                    at.y += step;
                }
                occupied.push(at);
                added.get_or_insert((at.to_vec2() * metrics.pitch).to_pos2());
                Node { at, folded: false }
            });
        }
        added
    }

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
}

#[derive(Clone, Copy)]
pub(super) struct Metrics {
    pub size: Vec2,
    pub folded: f32,
    pub pitch: Vec2,
}

impl Metrics {
    fn node_size(self, folded: bool) -> Vec2 {
        vec2(self.size.x, if folded { self.folded } else { self.size.y })
    }

    pub fn bounds(self, node: Node) -> Rect {
        Rect::from_min_size(
            (node.at.to_vec2() * self.pitch).to_pos2(),
            self.node_size(node.folded),
        )
    }
}

//! Layout runs only on request. All candidates use world points and project
//! indices, including one final index for Master. Only the winner is saved.
use super::{Board, Metrics, Node, Rects, ids};
use crate::patchbay::nodes::outlet;
use egui::{Rect, Vec2, vec2};
use std::collections::HashSet;
use velto_protocol::{Project, routing::Routing};

mod pack;

#[derive(Default)]
struct Group {
    strips: Vec<usize>,
    branches: Vec<usize>,
    cables: usize,
}

struct Wire {
    from: usize,
    to: usize,
    flow: bool,
    send: bool,
}

struct Graph {
    groups: Vec<Group>,
    order: Vec<usize>,
    parent: Vec<usize>,
    wires: Vec<Wire>,
    priority: Vec<usize>,
    anchor: Vec<usize>,
}

impl Graph {
    fn new(project: &Project, internal: &HashSet<String>, plan: Routing) -> Self {
        let master = project.tracks.len();
        let mut groups: Vec<_> = (0..=master).map(|_| Group::default()).collect();
        let mut parent = vec![master; master];
        let mut depth = vec![0; master + 1];
        let mut branch = vec![false; master + 1];
        let mut returns = vec![Vec::new(); master + 1];
        let mut wires = Vec::new();

        // An internal split stores its other arms as post-fader sends.
        // For a true fan-out, nest under the longest arm, preferring the
        // main output on ties. All arms remain constraints on placement.
        for &i in plan.order.iter().rev() {
            let managed = internal.contains(&project.tracks[i].id);
            let main = plan.outputs[i].unwrap_or(master);
            parent[i] = main;
            for edge in &plan.edges[i] {
                let j = edge.target.unwrap_or(master);
                let flow = edge.send.is_none()
                    || (edge.sidechain.is_none() && (edge.output_bus.is_some() || managed));
                if flow {
                    branch[j] = true;
                    branch[i] |= j != main;
                    if depth[j] > depth[parent[i]] {
                        parent[i] = j;
                    }
                } else if edge.sidechain.is_none() && returns[j].last() != Some(&i) {
                    returns[j].push(i);
                }
                groups[j].cables += 1;
                groups[i].cables += usize::from(edge.send.is_some());
                wires.push(Wire {
                    from: i,
                    to: j,
                    flow,
                    send: edge.send.is_some(),
                });
            }
            depth[i] = depth[parent[i]] + 1;
        }

        let mut priority: Vec<_> = (0..=master).collect();
        let mut anchor = priority.clone();
        for &i in &plan.order {
            priority[parent[i]] = priority[parent[i]].min(priority[i]);
        }
        for i in 0..master {
            let sources = &mut returns[i];
            if sources.len() >= 2 {
                // Take the median after grouping the senders, since tracks
                // on different buses can be interleaved in Arrangement.
                // Each distinct sender contributes one vote for its group.
                for s in sources.iter_mut() {
                    while parent[*s] != parent[i] && parent[*s] != master {
                        *s = parent[*s];
                    }
                }
                sources.sort_by_key(|&s| priority[s]);
                let source = sources[sources.len() / 2];
                priority[i] = priority[source];
                if branch[source] {
                    branch[i] = true;
                    if parent[source] == parent[i] {
                        anchor[i] = source;
                    }
                }
            }
            let group = &mut groups[parent[i]];
            if branch[i] {
                group.branches.push(i);
            } else {
                group.strips.push(i);
            }
        }
        for group in &mut groups {
            group.strips.sort_by_key(|&i| priority[i]);
        }
        let mut order = plan.order;
        order.push(master);
        Self {
            groups,
            order,
            parent,
            wires,
            priority,
            anchor,
        }
    }

    // A shared return travels with its median sibling bus in both orders.
    // A tied score or many sends from one track must not split the pair.
    fn blocks(&self, priority: &[usize]) -> Vec<Vec<usize>> {
        self.groups
            .iter()
            .enumerate()
            .map(|(i, group)| {
                let mut blocks = group.branches.clone();
                // The destination's index denotes its own strip grid.
                if !group.strips.is_empty() {
                    blocks.push(i);
                }
                blocks.sort_by_key(|&b| {
                    if b == i {
                        (priority[group.strips[0]], usize::MAX)
                    } else {
                        let anchor = self.anchor[b];
                        (priority[anchor], anchor)
                    }
                });
                blocks
            })
            .collect()
    }

    // Try a second order for whole branches using the positions of their
    // connected peers. Keep the arrangement order inside each strip grid.
    fn neighbor_order(&self) -> Vec<usize> {
        let mut links = vec![(0, 0); self.groups.len()];
        for w in self.wires.iter().filter(|w| !w.flow) {
            links[w.from].0 += self.priority[w.to];
            links[w.from].1 += 1;
            links[w.to].0 += self.priority[w.from];
            links[w.to].1 += 1;
        }
        let mut priority = self.priority.clone();
        for &i in &self.order[..self.parent.len()] {
            let (sum, count) = links[i];
            let j = self.parent[i];
            links[j].0 += sum;
            links[j].1 += count;
            priority[i] = (sum + priority[i]) / (count + 1);
        }
        priority
    }
}

impl Board {
    pub(in crate::panels::mixer) fn arrange(
        &mut self,
        project: &Project,
        internal: &HashSet<String>,
        metrics: Metrics,
        mut verify: impl FnMut(&Rects) -> f32,
    ) -> bool {
        let Ok(plan) = project.routing() else {
            return false;
        };
        let graph = Graph::new(project, internal, plan);
        let sizes: Vec<_> = ids(project)
            .map(|id| metrics.node_size(self.0[id].folded))
            .collect();
        let area = sizes.iter().map(|s| s.x * s.y).sum::<f32>();
        let mut candidates: Vec<(f32, Vec<Vec2>)> = Vec::new();
        let primary = graph.blocks(&graph.priority);
        let can_wrap = primary.iter().any(|blocks| blocks.len() > 1);
        let neighbors = graph
            .wires
            .iter()
            .any(|w| !w.flow)
            .then(|| graph.blocks(&graph.neighbor_order()))
            .filter(|blocks| blocks != &primary);
        for blocks in std::iter::once(&primary).chain(neighbors.as_ref()) {
            // Stacked groups give every structural level a shared column.
            // The other candidates can wrap whole subtrees independently.
            for (aspect, wrap) in [(1., false), (1., true), (0.68, true), (1.45, true)] {
                if !wrap && !can_wrap {
                    continue;
                }
                let (size, at) = graph.place(&sizes, metrics, aspect, blocks, wrap);
                if candidates.iter().any(|(_, previous)| *previous == at) {
                    continue;
                }
                let Some((layers, wiring)) = graph.estimate(&at, &sizes, metrics) else {
                    continue;
                };
                let score = 0.35 * footprint(size, area, 1.) + 0.30 * layers + 0.35 * wiring;
                candidates.push((score, at));
            }
        }

        // Reconstruct the exact rectangles that will be read back from the
        // desktop layout. Even the final round trip matters to narrow lanes.
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best = None;
        let mut lowest = f32::INFINITY;
        for (score, at) in candidates.into_iter().take(2) {
            // Exact cable costs are nonnegative. Even perfectly clear
            // wiring cannot improve a candidate already behind on layout.
            if score >= lowest {
                break;
            }
            let nodes: Vec<_> = ids(project)
                .zip(at)
                .map(|(id, point)| Node {
                    at: (point / metrics.pitch).to_pos2(),
                    folded: self.0[id].folded,
                })
                .collect();
            let rects = ids(project)
                .zip(&nodes)
                .map(|(id, &node)| (id.to_owned(), metrics.bounds(node)))
                .collect();
            let cost = score + 0.35 * verify(&rects);
            if cost < lowest {
                best = Some(nodes);
                lowest = cost;
            }
        }
        let Some(nodes) = best else {
            return false;
        };
        for (id, node) in ids(project).zip(nodes) {
            self.0.get_mut(id).unwrap().at = node.at;
        }
        true
    }
}

// Every side touches a real card. Score both distortion and unoccupied
// area, so adding empty columns or padding cannot improve compactness.
fn footprint(size: Vec2, area: f32, aspect: f32) -> f32 {
    let distortion = (size.x / (size.y * aspect)).ln().abs();
    distortion + 0.65 * (size.x * size.y / area).ln()
}

impl Graph {
    fn estimate(&self, at: &[Vec2], sizes: &[Vec2], metrics: Metrics) -> Option<(f32, f32)> {
        let mut layers = 0.;
        let mut travel = 0.;
        let mut weight = 0_f32;
        let mut lines = Vec::new();
        let stride = self.wires.len().div_ceil(64).max(1);
        let rect = |i: usize| Rect::from_min_size(at[i].to_pos2(), sizes[i]);
        for (index, wire) in self.wires.iter().enumerate() {
            let (i, j) = (wire.from, wire.to);
            let delta = (at[j] - at[i]) / metrics.pitch;
            if wire.flow {
                if delta.x < 1. - 0.5 / metrics.pitch.x {
                    return None;
                }
                // Prefer columns of buses at the same depth. The leaves
                // within a grid still have room to wrap in project order.
                let group = &self.groups[i];
                if !group.branches.is_empty() || !group.strips.is_empty() {
                    layers += (delta.x - 1.).clamp(0., 3.);
                }
            }
            let a = outlet(rect(i), !wire.send).to_vec2();
            let y = if j == self.parent.len() {
                rect(j).center().y
            } else {
                outlet(rect(j), true).y
            };
            let b = vec2(at[j].x, y);
            let span = (b - a).abs() / metrics.pitch;
            let w = if wire.flow { 1. } else { 4. };
            travel += w * ((1. + span.x + span.y).ln() + if b.x < a.x { 0.5 } else { 0. });
            weight += w;
            // Vary the offset to avoid sampling only the main outputs
            // of tracks with identical send banks.
            if index % stride == (index / stride) % stride {
                lines.push((a, b));
            }
        }
        // Bound both dimensions of the crossing estimate on dense boards.
        let mut crossings = 0.;
        for (i, &(a, b)) in lines.iter().enumerate() {
            for &(c, d) in &lines[i + 1..] {
                if a != c && b != d && crosses(a, b, c, d) {
                    crossings += 1.;
                }
            }
        }
        let crossing_rate = crossings / (crossings + lines.len().max(1) as f32);
        let wiring = 0.32 * travel / weight.max(1.) + 0.6 * crossing_rate;
        Some((layers / self.parent.len().max(1) as f32, wiring))
    }
}

fn crosses(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let side = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
    side(b - a, c - a) * side(b - a, d - a) < 0. && side(d - c, a - c) * side(d - c, b - c) < 0.
}

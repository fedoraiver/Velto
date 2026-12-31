//! Layout runs only on request. All candidates use world points and project
//! indices, including one final index for Master. Only the winner is saved.
use super::{Board, Metrics, ids};
use egui::{Vec2, vec2};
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
}

struct Graph {
    groups: Vec<Group>,
    order: Vec<usize>,
    parent: Vec<usize>,
    wires: Vec<Wire>,
    priority: Vec<usize>,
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
                });
            }
            depth[i] = depth[parent[i]] + 1;
        }

        let mut priority: Vec<_> = (0..=master).collect();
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
        }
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
        view: Vec2,
    ) -> bool {
        let Ok(plan) = project.routing() else {
            return false;
        };
        let graph = Graph::new(project, internal, plan);
        let sizes: Vec<_> = ids(project)
            .map(|id| metrics.node_size(self.0[id].folded))
            .collect();
        let view = (view - Vec2::splat(36.)).max(Vec2::splat(1.));
        let mut best = None;
        let mut lowest = f32::INFINITY;
        let neighbors = graph.neighbor_order();
        for order in [&graph.priority, &neighbors] {
            // Stacking branches aligns every structural level. Wrapping
            // whole groups can use a wide screen better. Each strip grid
            // independently measures its own rows for each candidate.
            for (width, wrap) in [(1., false), (1., true), (0.6, true), (1.7, true)] {
                let space = vec2(view.x * width, view.y);
                let (size, at) = graph.place(&sizes, metrics, space, order, wrap);
                let score = footprint(size, view) + graph.wire_cost(&at, &sizes, metrics);
                if score < lowest {
                    best = Some(at);
                    lowest = score;
                }
            }
            if neighbors == graph.priority {
                break;
            }
        }
        let Some(at) = best else {
            return false;
        };
        for (id, point) in ids(project).zip(at) {
            self.0.get_mut(id).unwrap().at = (point / metrics.pitch).to_pos2();
        }
        true
    }
}

// Compare the occupied spans in screenfuls. Penalize the first overflow
// and wasted area, while still distinguishing layouts that all fit.
fn footprint(size: Vec2, view: Vec2) -> f32 {
    let span = size / view;
    let longest = span.max_elem();
    longest + (longest - 1.).max(0.) + 0.4 * (span.x * span.y).sqrt()
}

impl Graph {
    fn wire_cost(&self, at: &[Vec2], sizes: &[Vec2], metrics: Metrics) -> f32 {
        let mut cost = 0.;
        let mut lines = Vec::with_capacity(self.wires.len());
        for wire in &self.wires {
            let (i, j) = (wire.from, wire.to);
            if wire.flow && at[j].x - at[i].x < metrics.pitch.x - 0.5 {
                return f32::INFINITY;
            }
            // Estimate crossings from the order of the endpoints. The
            // patchbay owns detailed obstacle avoidance and port choice.
            let a = at[i] + vec2(sizes[i].x, sizes[i].y * 0.5);
            let b = at[j] + vec2(0., sizes[j].y * 0.5);
            let span = (b - a).abs() / metrics.pitch;
            let weight = if wire.flow { 0.08 } else { 0.35 };
            cost += weight * (span.x + span.y);
            if b.x < a.x {
                cost += 0.4;
            }
            lines.push((a, b));
        }
        // Sample across the graph on dense boards so distant groups also
        // contribute. Common endpoints never cross.
        let stride = lines.len().div_ceil(128).max(1);
        for (i, &(a, b)) in lines.iter().enumerate() {
            for &(c, d) in lines[i + 1..].iter().step_by(stride) {
                if a != c && b != d && crosses(a, b, c, d) {
                    cost += 0.7;
                }
            }
        }
        cost / self.wires.len().max(1) as f32
    }
}

fn crosses(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let side = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
    side(b - a, c - a) * side(b - a, d - a) < 0. && side(d - c, a - c) * side(d - c, b - c) < 0.
}

//! A track has two distinct events. Its pre-fader signal may control its
//! own fader, but feeding the post-fader result back into it is a cycle.
use super::*;
use crate::{identifier, routing};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Node(usize, Input),
    Track(usize, Parameter),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Node(usize),
    Fader(usize),
}

#[derive(Debug, Default)]
pub struct Level {
    /// Process these strips in parallel up to their pre-fader taps.
    pub tracks: Vec<usize>,
    /// Run these dependent operations once on the owner, in topological order.
    pub steps: Vec<Step>,
}

#[derive(Debug)]
pub struct Plan {
    pub levels: Vec<Level>,
    /// (source index, destination) in declaration order.
    pub links: Vec<(usize, Target)>,
}

pub const FEEDBACK: &str =
    "Modulation feedback loop. Disconnect a cable or change the detector tap.";

impl Modulation {
    pub fn plan(&self, project: &Project) -> Result<Plan, String> {
        if self.nodes.len() > MAX_NODES || self.connections.len() > MAX_CONNECTIONS {
            return Err("Use at most 16 modulators and 48 modulation connections.".into());
        }
        let tracks: HashMap<_, _> = project
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id.as_str(), i))
            .collect();
        let first_node = 2 * project.tracks.len();
        let count = first_node + self.nodes.len();
        let mut outgoing = vec![Vec::new(); count];
        let mut pending = vec![0usize; count];
        let mut edge = |from: usize, to: usize| {
            outgoing[from].push(to);
            pending[to] += 1;
        };
        for (i, t) in project.tracks.iter().enumerate() {
            edge(2 * i, 2 * i + 1);
            if let Some(id) = &t.output {
                edge(
                    2 * i + 1,
                    2 * tracks.get(id.as_str()).ok_or("Unknown output track.")?,
                );
            }
            for send in &t.sends {
                let target = send.target.split(':').next().unwrap();
                let post = usize::from(send.tap == routing::Tap::Post);
                edge(
                    2 * i + post,
                    2 * tracks.get(target).ok_or("Unknown send target.")?,
                );
            }
        }
        let mut nodes = HashMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if !identifier(&node.id) || nodes.insert(node.id.as_str(), index).is_some() {
                return Err("Modulators require unique, valid IDs.".into());
            }
            for &input in node.source.inputs() {
                let base = input.base(&node.source).unwrap();
                if !base.is_finite() || base != input.bound(base) {
                    return Err(format!("Invalid value for {}.", input.address(&node.id)));
                }
            }
            match &node.source {
                Source::Lfo { phase, .. } if !(0.0..=1.0).contains(phase) => {
                    return Err("LFO phase must be between 0 and 1 cycle.".into());
                }
                Source::Envelope {
                    track,
                    tap,
                    attack_ms,
                    release_ms,
                    ..
                } => {
                    let track = tracks
                        .get(track.as_str())
                        .ok_or("Unknown envelope detector track.")?;
                    if !(0.0..=5000.0).contains(attack_ms) || !(0.0..=5000.0).contains(release_ms) {
                        return Err(
                            "Envelope attack and release must be between 0 and 5000 ms.".into()
                        );
                    }
                    edge(
                        2 * track + usize::from(*tap == Tap::Post),
                        first_node + index,
                    );
                }
                _ => {}
            }
        }
        let mut ids = HashSet::new();
        let mut pairs = HashSet::new();
        let mut faders = HashSet::new();
        let mut links = Vec::with_capacity(self.connections.len());
        for link in &self.connections {
            if !identifier(&link.id) || !ids.insert(&link.id) {
                return Err("Modulation connections require unique, valid IDs.".into());
            }
            if !pairs.insert((&link.source, &link.target)) {
                return Err("This modulation connection already exists.".into());
            }
            let &from = nodes
                .get(link.source.as_str())
                .ok_or("Unknown modulation source.")?;
            let target = self
                .resolve(project, &link.target)
                .ok_or("Unknown or unsupported modulation target.")?;
            if !(0.0..=link.depth_limit()).contains(&link.depth) {
                return Err("Modulation depth is outside the target range.".into());
            }
            let to = match target {
                Target::Node(i, _) => first_node + i,
                Target::Track(i, _) => {
                    faders.insert(i);
                    2 * i + 1
                }
            };
            // Bypass changes the amount only. Re-enabling any subset stays safe.
            edge(first_node + from, to);
            links.push((from, target));
        }
        let mut ready: VecDeque<_> = (0..count).filter(|&i| pending[i] == 0).collect();
        let mut depth = vec![0usize; count];
        let mut levels: Vec<Level> = Vec::new();
        let mut visited = 0;
        while let Some(i) = ready.pop_front() {
            visited += 1;
            let n = depth[i];
            if n >= levels.len() {
                levels.resize_with(n + 1, Level::default);
            }
            if i >= first_node {
                levels[n].steps.push(Step::Node(i - first_node));
            } else if i % 2 == 0 {
                levels[n].tracks.push(i / 2);
            } else if faders.contains(&(i / 2)) {
                levels[n].steps.push(Step::Fader(i / 2));
            }
            for &j in &outgoing[i] {
                let next_strip = j < first_node && j % 2 == 0;
                depth[j] = depth[j].max(n + usize::from(next_strip));
                pending[j] -= 1;
                if pending[j] == 0 {
                    ready.push_back(j);
                }
            }
        }
        if visited != count {
            return Err(FEEDBACK.into());
        }
        Ok(Plan { levels, links })
    }
}

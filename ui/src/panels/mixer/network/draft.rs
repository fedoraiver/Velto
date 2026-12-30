//! Partial graphs live here only. Preview and submission both check the complete network.
use super::*;
use std::collections::HashSet;
use velto_protocol::network::{self, Edge, Group};

pub(super) const CHANGED: &str = "The network changed. Your draft is still here.";
const OCCUPIED: &str = "A project object already uses one of these IDs.";
const EMPTY: &str = "Add a module or choose Remove chain.";
const PARALLEL: &str = "Select a connected effect for the parallel branch.";

#[derive(Clone)]
pub(super) struct Snapshot {
    pub revision: u64,
    pub chains: Vec<Network>,
    pub internal: HashSet<String>,
    taken: HashSet<String>,
}

fn ids(graph: &Network) -> impl Iterator<Item = &str> {
    std::iter::once(graph.id.as_str())
        .chain(graph.nodes.iter().map(|n| n.id.as_str()))
        .chain(graph.edges.iter().map(|e| e.id.as_str()))
        .chain(graph.groups.iter().map(|g| g.id.as_str()))
        .chain(
            graph
                .nodes
                .iter()
                .filter_map(|n| n.device.as_ref().map(|d| d.instance_id.as_str())),
        )
}

impl Snapshot {
    pub fn read(doc: &Document, project: &Project) -> Result<Self, String> {
        if let Some(error) = &doc.error {
            return Err(error.clone());
        }
        let chains = network::read(&doc.source)?;
        let internal = chains
            .iter()
            .flat_map(|g| &g.nodes)
            .map(|n| n.id.clone())
            .collect();
        let mut taken: HashSet<_> = chains.iter().flat_map(ids).map(str::to_owned).collect();
        for track in &project.tracks {
            taken.insert(track.id.clone());
            taken.extend(
                track
                    .all_clips()
                    .filter_map(|c| c.uid.split_once(':').map(|(owner, _)| owner.to_owned())),
            );
            taken.extend(track.inserts.iter().map(|s| s.id.clone()));
            taken.extend(track.sends.iter().map(|s| s.id.clone()));
        }
        taken.extend(
            project
                .plugin_devices()
                .map(|(_, _, _, d)| d.instance_id.clone()),
        );
        // Unplaced checkpoints don't appear in Project::plugin_devices.
        for line in doc.source.trim_start_matches('\u{feff}').lines() {
            let mut words = line.split_whitespace();
            if let (Some("plugin_state"), Some(id)) = (words.next(), words.next()) {
                taken.insert(id.into());
            }
        }
        Ok(Self {
            revision: doc.revision,
            chains,
            internal,
            taken,
        })
    }

    pub fn saved(&self, source: &str) -> Option<&Network> {
        self.chains.iter().find(|g| g.source == source)
    }

    pub fn tracks<'a>(&'a self, project: &'a Project) -> impl Iterator<Item = &'a Track> {
        project
            .tracks
            .iter()
            .filter(move |t| !self.internal.contains(&t.id))
    }

    pub fn open(&self, source: &Track) -> Draft {
        let base = self.saved(&source.id).cloned().unwrap_or_else(|| Network {
            id: (1..)
                .map(|i| format!("chain_{i}"))
                .find(|id| !self.taken.contains(id))
                .unwrap(),
            source: source.id.clone(),
            target: source.output.clone(),
            nodes: vec![],
            edges: vec![],
            groups: vec![],
        });
        Draft {
            revision: self.revision,
            graph: base.clone(),
            base,
            sequence: 0,
            review: None,
            sent: None,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum Insert {
    Serial(Option<String>),
    Parallel(String),
    Loose,
}

#[derive(Clone)]
pub(super) struct Draft {
    pub revision: u64,
    pub base: Network,
    pub graph: Network,
    pub review: Option<Network>,
    sent: Option<Network>,
    sequence: u64,
}

impl Draft {
    pub fn saved(&self) -> bool {
        !self.base.nodes.is_empty()
    }

    pub fn dirty(&self) -> bool {
        self.base != self.graph
    }

    pub fn removable(&self) -> bool {
        self.saved() && (!self.dirty() || self.graph.nodes.is_empty())
    }

    // A send is not an acknowledgement. A rejected request leaves even the review intact.
    pub fn observe(&mut self, snapshot: &Snapshot, track: &Track) {
        if self.revision == snapshot.revision {
            return;
        }
        let accepted = self.sent.as_ref().is_some_and(|sent| {
            if sent.nodes.is_empty() {
                snapshot.saved(&track.id).is_none() && track.output == sent.target
            } else {
                snapshot.saved(&track.id) == Some(sent)
            }
        });
        if accepted {
            let mut next = snapshot.open(track);
            // Edits made after clicking Apply are still local, even if the user
            // already opened the next preview when this acknowledgement arrived.
            if self.sent.as_ref() != self.review.as_ref()
                && self.sent.as_ref() != Some(&self.graph)
                && self.dirty()
            {
                next.graph = self.graph.clone();
                next.sequence = self.sequence;
            }
            *self = next;
        } else if !self.dirty() && self.review.is_none() {
            *self = snapshot.open(track);
        }
    }

    fn check_ids(&self, snapshot: &Snapshot, graph: &Network) -> Result<(), String> {
        let own: HashSet<_> = ids(&self.base).filter(|_| self.saved()).collect();
        if ids(graph).any(|id| !own.contains(id) && snapshot.taken.contains(id)) {
            return Err(OCCUPIED.into());
        }
        Ok(())
    }

    pub fn check_base(&self, snapshot: &Snapshot, track: &Track) -> Result<(), String> {
        if track.id != self.base.source
            || snapshot.internal.contains(&track.id)
            || snapshot.saved(&track.id) != self.saved().then_some(&self.base)
            || (!self.saved() && track.output != self.base.target)
        {
            return Err(CHANGED.into());
        }
        self.check_ids(snapshot, &self.graph)
    }

    pub fn template(&mut self, snapshot: &Snapshot, template: &Network) -> Result<(), String> {
        if self.saved()
            || !self.graph.nodes.is_empty()
            || self.revision != snapshot.revision
            || snapshot.saved(&template.source) != Some(template)
        {
            return Err(CHANGED.into());
        }
        let copy = template.instantiate(
            &self.graph.id,
            &self.graph.source,
            self.graph.target.as_deref(),
        )?;
        self.check_ids(snapshot, &copy)?;
        self.graph = copy;
        Ok(())
    }

    pub fn preview(&mut self, remove: bool) -> Result<(), String> {
        let mut next = self.graph.clone();
        if remove {
            if !self.removable() {
                return Err(CHANGED.into());
            }
            next.target.clone_from(&self.base.target);
            next.nodes.clear();
            next.groups.clear();
            next.edges.clear();
        } else if next.nodes.is_empty() {
            return Err(EMPTY.into());
        }
        next.validate()?;
        self.review = Some(next);
        Ok(())
    }

    pub fn submit(&mut self, snapshot: &Snapshot, track: &Track) -> Result<Value, String> {
        let review = self.review.as_ref().ok_or(CHANGED)?;
        if self.revision != snapshot.revision
            || (review.nodes.is_empty() && (!self.removable() || review.target != self.base.target))
            || (!review.nodes.is_empty() && review != &self.graph)
        {
            return Err(CHANGED.into());
        }
        self.check_base(snapshot, track)?;
        review.validate()?;
        self.sent = Some(review.clone());
        Ok(json!({"op":"edit_network", "revision":self.revision, "network":review}))
    }

    pub fn fresh(&mut self, snapshot: &Snapshot, kind: &str) -> String {
        loop {
            self.sequence += 1;
            let id = format!("{}_{:04}", kind, self.sequence);
            if !snapshot.taken.contains(&id) && !ids(&self.graph).any(|used| used == id) {
                return id;
            }
        }
    }

    fn wire(&mut self, snapshot: &Snapshot, from: &str, to: &str) {
        let id = self.fresh(snapshot, "wire");
        self.graph.edges.push(Edge {
            id,
            from: from.into(),
            to: to.into(),
        });
    }

    pub fn connect(&mut self, snapshot: &Snapshot, from: &str, to: &str) -> bool {
        if !can_connect(&self.graph, from, to) {
            return false;
        }
        self.wire(snapshot, from, to);
        true
    }

    pub fn add(&mut self, snapshot: &Snapshot, node: Node, how: Insert) -> Result<(), String> {
        let id = node.id.clone();
        let graph = &mut self.graph;
        let count = if matches!(how, Insert::Parallel(_)) {
            3
        } else {
            1
        };
        if graph.nodes.len() + count > network::MAX_NODES {
            return Err("A network can contain up to 64 modules.".into());
        }
        match how {
            Insert::Loose => (),
            Insert::Serial(_) if graph.nodes.is_empty() => {
                self.wire(snapshot, INPUT, &id);
                self.wire(snapshot, &id, OUTPUT);
            }
            Insert::Serial(selected) => {
                let edge = graph
                    .edges
                    .iter_mut()
                    .find(|e| {
                        if node.kind == Kind::Instrument {
                            e.from == INPUT
                        } else if let Some(edge) = &selected {
                            e.id == *edge
                        } else {
                            e.to == OUTPUT
                        }
                    })
                    .ok_or("Select a cable or add an unconnected module.")?;
                let to = std::mem::replace(&mut edge.to, id.clone());
                self.wire(snapshot, &id, &to);
            }
            Insert::Parallel(anchor) => {
                if node.kind != Kind::Effect
                    || !graph
                        .nodes
                        .iter()
                        .any(|n| n.id == anchor && n.kind == Kind::Effect)
                {
                    return Err(PARALLEL.into());
                }
                let before = graph
                    .edges
                    .iter()
                    .position(|e| e.to == anchor)
                    .ok_or(PARALLEL)?;
                let after = graph
                    .edges
                    .iter()
                    .position(|e| e.from == anchor)
                    .ok_or(PARALLEL)?;
                let split = self.junction(snapshot, Kind::Split);
                let merge = self.junction(snapshot, Kind::Merge);
                self.graph.edges[before].to = split.clone();
                self.graph.edges[after].from = merge.clone();
                for branch in [anchor, id.clone()] {
                    self.wire(snapshot, &split, &branch);
                    self.wire(snapshot, &branch, &merge);
                }
            }
        }
        self.graph.nodes.push(node);
        Ok(())
    }

    pub fn junction(&mut self, snapshot: &Snapshot, kind: Kind) -> String {
        let name = if kind == Kind::Split {
            "Split"
        } else {
            "Merge"
        };
        let id = self.fresh(snapshot, "module");
        self.graph.nodes.push(Node {
            id: id.clone(),
            name: name.into(),
            kind,
            device: None,
        });
        id
    }

    pub fn delete(&mut self, id: &str) {
        let g = &mut self.graph;
        let mut incoming = g.edges.iter().filter(|e| e.to == id);
        let mut outgoing = g.edges.iter().filter(|e| e.from == id);
        let bridge = match (incoming.next(), outgoing.next()) {
            (Some(a), Some(b)) if incoming.next().is_none() && outgoing.next().is_none() => {
                Some(Edge {
                    id: a.id.clone(),
                    from: a.from.clone(),
                    to: b.to.clone(),
                })
            }
            _ => None,
        };
        g.nodes.retain(|n| n.id != id);
        g.edges.retain(|e| e.id != id && e.from != id && e.to != id);
        // Keep the upstream route identity when removing one serial stage.
        if let Some(edge) = bridge
            && can_connect(g, &edge.from, &edge.to)
        {
            g.edges.push(edge);
        }
        for group in &mut g.groups {
            group.nodes.retain(|n| n != id);
        }
        g.groups
            .retain(|group| !group.nodes.is_empty() && group.id != id);
    }

    pub fn group(
        &mut self,
        snapshot: &Snapshot,
        selected: &HashSet<String>,
    ) -> Result<String, String> {
        let nodes: Vec<_> = self
            .graph
            .nodes
            .iter()
            .filter(|n| selected.contains(&n.id))
            .map(|n| n.id.clone())
            .collect();
        if nodes.is_empty()
            || nodes.len() != selected.len()
            || self
                .graph
                .groups
                .iter()
                .flat_map(|g| &g.nodes)
                .any(|id| selected.contains(id))
        {
            return Err("Select modules that do not already belong to a group.".into());
        }
        let id = self.fresh(snapshot, "group");
        self.graph.groups.push(Group {
            id: id.clone(),
            name: format!("Group {}", self.graph.groups.len() + 1),
            nodes,
        });
        Ok(id)
    }
}

pub(super) fn can_connect(g: &Network, from: &str, to: &str) -> bool {
    let kind = |id: &str| g.nodes.iter().find(|n| n.id == id).map(|n| n.kind);
    let (a, b) = (kind(from), kind(to));
    if from == to
        || (a.is_none() && from != INPUT)
        || (b.is_none() && to != OUTPUT)
        || (from == INPUT && to == OUTPUT)
        || (b == Some(Kind::Instrument) && from != INPUT)
        || (a == Some(Kind::Split) && b == Some(Kind::Merge))
        || g.edges.len() >= network::MAX_EDGES
        || g.edges.iter().any(|e| e.from == from && e.to == to)
        || (b != Some(Kind::Merge) && g.edges.iter().any(|e| e.to == to))
        || g.edges.iter().filter(|e| e.from == from).count()
            >= if a == Some(Kind::Split) {
                velto_protocol::routing::MAX_SENDS + 1
            } else {
                1
            }
    {
        return false;
    }
    let mut stack = vec![to];
    let mut seen = HashSet::new();
    while let Some(id) = stack.pop() {
        if id == from {
            return false;
        }
        if seen.insert(id) {
            stack.extend(
                g.edges
                    .iter()
                    .filter(|e| e.from == id)
                    .map(|e| e.to.as_str()),
            );
        }
    }
    true
}

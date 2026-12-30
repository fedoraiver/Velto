use super::{
    BTreeMap, BTreeSet, Edge, INPUT, Insert, Kind, MAX_EDGES, MAX_GROUPS, MAX_LINE, MAX_NODES,
    Network, Node, OUTPUT, PREFIX, PlannedTrack, PluginDevice, SendRoute,
};
use crate::identifier;
use crate::routing::{MAX_SENDS, Tap};

fn valid_label(text: &str) -> bool {
    text.len() <= 256
        && !text.trim().is_empty()
        && !text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

impl Node {
    fn validate(&self) -> Result<(), String> {
        if matches!(self.id.as_str(), INPUT | OUTPUT) || !valid_label(&self.name) {
            return Err(
                "Use a non-reserved node ID and a single-line name up to 256 bytes.".into(),
            );
        }
        match (self.kind, &self.device) {
            (Kind::Merge | Kind::Split, None) => Ok(()),
            (Kind::Merge | Kind::Split, Some(_)) => {
                Err("Split and merge nodes cannot own a plugin.".into())
            }
            (Kind::Instrument | Kind::Effect, None) => {
                Err("An instrument or effect needs a pinned plugin.".into())
            }
            (_, Some(device)) => {
                if !valid_label(&device.class_id) {
                    return Err("Invalid plugin class ID.".into());
                }
                let pin = device
                    .fingerprint
                    .as_deref()
                    .ok_or("Missing plugin fingerprint.")?;
                let canonical = PluginDevice::new(
                    device.format,
                    device.instance_id.clone(),
                    &device.class_id,
                    Some(pin),
                    device.bypassed,
                )?;
                if &canonical != device {
                    return Err("Use a canonical plugin class ID and lowercase fingerprint.".into());
                }
                Ok(())
            }
        }
    }
}

#[derive(Default)]
struct Stage<'a> {
    node: Option<&'a Node>,
    incoming: usize,
    outgoing: Vec<&'a Edge>,
}

impl Network {
    /// Validate a replacement or removal without inspecting any project resources.
    pub fn validate(&self) -> Result<(), String> {
        self.stages().map(|_| ())
    }

    fn stages(&self) -> Result<Vec<Stage<'_>>, String> {
        if !identifier(&self.source)
            || self
                .target
                .as_deref()
                .is_some_and(|id| !identifier(id) || id == self.source)
        {
            return Err("Use distinct, valid source and target track IDs.".into());
        }
        if self.nodes.len() > MAX_NODES
            || self.edges.len() > MAX_EDGES
            || self.groups.len() > MAX_GROUPS
        {
            return Err("Use up to 64 nodes, 128 edges and 64 groups per network.".into());
        }
        let mut ids = BTreeSet::new();
        for id in self.owned_ids() {
            if !identifier(id) || !ids.insert(id) {
                return Err(
                    "Use valid, unique network, node, edge, group and instance IDs.".into(),
                );
            }
        }
        if self.nodes.is_empty() {
            if !self.edges.is_empty() || !self.groups.is_empty() {
                return Err("A removal must have no nodes, edges or groups.".into());
            }
            return Ok(Vec::new());
        }

        let mut stages = BTreeMap::from([(INPUT, Stage::default()), (OUTPUT, Stage::default())]);
        for node in &self.nodes {
            node.validate()?;
            if node.id == self.source || self.target.as_ref() == Some(&node.id) {
                return Err("A node ID conflicts with the source or target track.".into());
            }
            stages.insert(
                node.id.as_str(),
                Stage {
                    node: Some(node),
                    ..Stage::default()
                },
            );
        }
        let mut grouped = BTreeSet::new();
        for group in &self.groups {
            if !valid_label(&group.name)
                || group.nodes.is_empty()
                || group.nodes.len() > self.nodes.len()
            {
                return Err(
                    "Supply a single-line group name up to 256 bytes and its member nodes.".into(),
                );
            }
            for id in &group.nodes {
                if !identifier(id)
                    || !stages
                        .get(id.as_str())
                        .is_some_and(|stage| stage.node.is_some())
                    || !grouped.insert(id)
                {
                    return Err(
                        "Each group member must be a distinct, ungrouped node in this network."
                            .into(),
                    );
                }
            }
        }

        let mut connections = BTreeSet::new();
        for edge in &self.edges {
            let (from, to) = (edge.from.as_str(), edge.to.as_str());
            if !identifier(from)
                || !identifier(to)
                || from == OUTPUT
                || to == INPUT
                || from == to
                || !connections.insert((from, to))
            {
                return Err(format!(
                    "Invalid or repeated connection on edge '{}'.",
                    edge.id
                ));
            }
            let start = stages
                .get_mut(from)
                .ok_or_else(|| format!("Unknown edge source '{from}'."))?;
            start.outgoing.push(edge);
            let kind = start.node.map(|node| node.kind);
            let end = stages
                .get_mut(to)
                .ok_or_else(|| format!("Unknown edge destination '{to}'."))?;
            match (kind, end.node.map(|node| node.kind)) {
                (None, None) | (Some(Kind::Split), Some(Kind::Merge)) => {
                    return Err("An empty network branch is not allowed.".into());
                }
                (_, Some(Kind::Instrument)) if from != INPUT => {
                    return Err("An instrument must be the first node on the source track.".into());
                }
                _ => {}
            }
            end.incoming += 1;
        }
        for (&id, stage) in &mut stages {
            let (inputs, outputs) = (stage.incoming, stage.outgoing.len());
            let valid = match stage.node.map(|node| node.kind) {
                None if id == INPUT => outputs == 1,
                None => inputs == 1,
                Some(Kind::Effect | Kind::Instrument) => inputs == 1 && outputs == 1,
                Some(Kind::Merge) => inputs >= 2 && outputs == 1,
                Some(Kind::Split) => inputs == 1 && (2..=MAX_SENDS + 1).contains(&outputs),
            };
            if !valid {
                return Err(format!(
                    "Invalid port counts at '{id}': {inputs} in, {outputs} out."
                ));
            }
            // The first edge is the main output, independent of array order.
            stage.outgoing.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        }

        // Every internal node has predecessors and successors. With a single
        // entry and exit, a complete topological walk also proves reachability.
        let mut ready = BTreeSet::from([INPUT]);
        let mut ordered = Vec::with_capacity(self.nodes.len() + 1);
        while let Some(id) = ready.pop_first() {
            let stage = stages.remove(id).ok_or("Invalid network traversal.")?;
            for &edge in &stage.outgoing {
                let to = edge.to.as_str();
                let end = stages
                    .get_mut(to)
                    .ok_or("Network routing creates a cycle.")?;
                end.incoming -= 1;
                if end.incoming == 0 {
                    ready.insert(to);
                }
            }
            if id != OUTPUT {
                ordered.push(stage);
            }
        }
        if !stages.is_empty() {
            return Err("Network routing contains a cycle or a disconnected branch.".into());
        }
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if PREFIX.len() + bytes.len() > MAX_LINE {
            return Err("Network declaration exceeds 16 KiB.".into());
        }
        Ok(ordered)
    }

    /// Resolve the network to project routing rows in stable topological order.
    /// The caller preserves unrelated source inserts, sends and mix settings.
    pub fn plan(&self) -> Result<Vec<PlannedTrack>, String> {
        let stages = self.stages()?;
        if stages.is_empty() {
            return Ok(vec![PlannedTrack {
                id: self.source.clone(),
                output: self.target.clone(),
                inserts: vec![],
                sends: vec![],
            }]);
        }
        // An instrument consumes source notes in slot zero, so its incoming
        // edge is local to that track and never becomes a physical self-route.
        let instrument = self.nodes.iter().any(|node| node.kind == Kind::Instrument);
        let mut tracks = Vec::with_capacity(stages.len());
        for stage in stages.into_iter().skip(usize::from(instrument)) {
            let id = match stage.node {
                Some(node) if node.kind != Kind::Instrument => &node.id,
                _ => &self.source,
            };
            let (main, branches) = stage.outgoing.split_first().ok_or("Missing main output.")?;
            let output = if main.to == OUTPUT {
                self.target.clone()
            } else {
                Some(main.to.clone())
            };
            let inserts = stage
                .node
                .filter(|node| node.device.is_some())
                .map(|node| Insert {
                    id: node.id.clone(),
                    latency_frames: 0,
                    device: node.device.clone(),
                })
                .into_iter()
                .collect();
            let sends = branches
                .iter()
                .map(|edge| SendRoute {
                    id: edge.id.clone(),
                    tap: Tap::Post,
                    target: edge.to.clone(),
                    gain_db: 0.0,
                })
                .collect();
            tracks.push(PlannedTrack {
                id: id.clone(),
                output,
                inserts,
                sends,
            });
        }
        Ok(tracks)
    }
}

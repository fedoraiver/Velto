//! Extract only the ownership needed by mixer controls, once per snapshot.
use egui::{Context, Id};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use velto_protocol::{
    Document,
    network::{self, Kind},
};

#[derive(Default)]
pub(crate) struct Managed {
    pub invalid: bool,
    pub internal: HashSet<String>,
    sources: HashSet<String>,
    first: HashMap<String, String>,
}

impl Managed {
    fn include(&mut self, graph: network::Network) {
        if graph.nodes.is_empty() {
            return;
        }
        for node in graph.nodes {
            if node.kind == Kind::Instrument {
                self.first.insert(graph.source.clone(), node.id);
            } else {
                self.internal.insert(node.id);
            }
        }
        self.sources.insert(graph.source);
    }

    pub fn output(&self, track: &str) -> bool {
        self.invalid || self.sources.contains(track) || self.internal.contains(track)
    }

    pub fn instrument(&self, track: &str, slot: &str) -> bool {
        self.invalid || self.first.get(track).is_some_and(|id| id == slot)
    }
}

pub(crate) fn managed(ctx: &Context, doc: &Document) -> Arc<Managed> {
    let key = Id::new((
        "mixer-networks",
        &doc.file,
        doc.project.as_ref().map(|p| &p.id),
    ));
    if let Some((revision, value)) = ctx.data(|d| d.get_temp::<(u64, Arc<Managed>)>(key))
        && revision == doc.revision
    {
        return value;
    }
    let mut owned = Managed::default();
    if let Ok(networks) = network::read(&doc.source) {
        for graph in networks {
            owned.include(graph);
        }
    } else {
        owned.invalid = true;
    }
    let value = Arc::new(owned);
    ctx.data_mut(|d| d.insert_temp(key, (doc.revision, value.clone())));
    value
}

#[test]
fn ownership_distinguishes_the_instrument_slot_from_physical_channels() {
    // Only the ownership index is under test. No device metadata is needed.
    let graph = serde_json::from_value(serde_json::json!({
        "id": "chain", "source": "keys", "target": "bus", "groups": [], "edges": [],
        "nodes": [
            {"id": "synth", "name": "Synth", "kind": "instrument", "device": null},
            {"id": "fx", "name": "FX", "kind": "effect", "device": null}
        ]
    }))
    .unwrap();
    let mut owned = Managed::default();
    owned.include(graph);
    assert!(owned.output("keys") && owned.output("fx"));
    assert!(!owned.output("synth") && !owned.output("bus"));
    assert!(!owned.internal.contains("keys"));
    assert!(owned.instrument("keys", "synth"));
    assert!(!owned.instrument("keys", "existing") && !owned.instrument("bus", "synth"));
}

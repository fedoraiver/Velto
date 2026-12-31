//! Modulation is a layer of the mixer board. Its gestures never change audio
//! routes. The same validated patch is submitted by add, cable and field edits.
mod canvas;
mod inspector;
#[cfg(test)]
mod tests;

use crate::{tr, widgets};
pub(crate) use canvas::track_inputs;
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{
    Document, Project, Status, Track,
    modulation::{Connection, Input, MAX_NODES, Modulation, Node, Source, Tap, Waveform},
    parameters::Parameter,
};

#[derive(Clone, PartialEq)]
enum Selection {
    Node(String),
    Cable(String),
}

#[derive(Clone, Default)]
pub(crate) struct Editor {
    pub open: bool,
    pub focus: Option<String>,
    selected: Option<Selection>,
    error: Option<String>,
    armed: Option<(Id, String)>,
    sequence: u64,
}

impl Editor {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.armed = None;
        self.error = None;
    }

    fn fresh(&mut self, patch: &Modulation, prefix: &str) -> String {
        loop {
            self.sequence += 1;
            let id = format!("{prefix}_{:04}", self.sequence);
            if !patch.nodes.iter().any(|node| node.id == id)
                && !patch.connections.iter().any(|link| link.id == id)
            {
                return id;
            }
        }
    }

    fn submit(&mut self, doc: &Document, patch: &Modulation) -> Option<Value> {
        let project = doc.project.as_ref()?;
        if doc.error.is_some() || patch == &project.modulation {
            return None;
        }
        if let Err(message) = patch.plan(project) {
            self.error = Some(message);
            return None;
        }
        self.error = None;
        Some(json!({"op":"edit_modulation","revision":doc.revision,"modulation":patch}))
    }

    fn connect(&mut self, doc: &Document, source: &str, target: &str) -> Option<Value> {
        self.armed = None;
        let mut patch = doc.project.as_ref()?.modulation.clone();
        if let Some(link) = patch
            .connections
            .iter()
            .find(|c| c.source == source && c.target == target)
        {
            self.selected = Some(Selection::Cable(link.id.clone()));
            self.error = None;
            return None;
        }
        let depth = match target.rsplit(':').next() {
            Some("gain") => 6.,
            Some("rate_hz") => 3.,
            Some("sensitivity") => 1.,
            _ => 0.5,
        };
        let id = self.fresh(&patch, "wire");
        patch.connections.push(Connection {
            id: id.clone(),
            source: source.into(),
            target: target.into(),
            depth,
            inverted: false,
            bypass: false,
        });
        let command = self.submit(doc, &patch)?;
        self.selected = Some(Selection::Cable(id));
        Some(command)
    }
}

fn reading(p: &Project, status: &Status, address: &str) -> Option<f32> {
    let graph = &p.modulation;
    if status.modulation.len() != graph.nodes.len() + graph.connections.len() {
        return None;
    }
    let index = graph.connections.iter().position(|c| c.target == address)?;
    status.modulation.get(graph.nodes.len() + index).copied()
}

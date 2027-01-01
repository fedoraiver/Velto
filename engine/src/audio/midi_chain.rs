//! Live mappings belong to the control thread. Held messages keep their
//! original addresses, values and trigger IDs, including momentary releases.
use crate::model::{
    Project,
    midi_chain::{self, Processor},
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Live {
    project: Option<String>,
    tracks: HashMap<String, Vec<Processor>>,
}

impl Live {
    pub(super) fn track(&self, id: &str) -> &[Processor] {
        self.tracks.get(id).map_or(&[], Vec::as_slice)
    }

    /// Only changes in the active chain invalidate live attacks. An edit to
    /// a bypassed processor or an unrelated track must not cut a held note.
    pub(super) fn update<'a>(&mut self, project: &'a Project) -> (bool, HashSet<&'a str>) {
        // A new queue can inherit held controls before its first plan.
        // Installing the initial mapping is not an edit to those controls.
        let initialized = self.project.is_some();
        let switched = self.project.as_ref().is_some_and(|id| id != &project.id);
        self.project = Some(project.id.clone());
        let mut changed = HashSet::new();
        let mut tracks = HashMap::new();
        for t in &project.tracks {
            let enabled = t.midi_chain.iter().filter(|p| !p.bypassed);
            if initialized && self.track(&t.id).iter().ne(enabled.clone()) {
                changed.insert(t.id.as_str());
            }
            if enabled.clone().next().is_some() {
                tracks.insert(t.id.clone(), enabled.cloned().collect());
            }
        }
        self.tracks = tracks;
        (switched, changed)
    }
}

/// Transform from the raw value every time a stacked control takes over.
/// CC64 stays in AU06's pedal state machine, outside this mapping.
pub(super) fn controller(chain: &[Processor], number: u8, value: Option<i16>) -> Option<u8> {
    value.map(|v| midi_chain::cc(chain, number, v as u8))
}

#[cfg(test)]
mod tests;

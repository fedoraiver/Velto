use crate::panels;
use serde_json::{Value, json};
use std::collections::HashSet;
use velto_protocol::{Document, Project, Track};

pub(super) const MASTER: &str = "@master";

pub(super) fn output(track: &Track) -> &str {
    track.output.as_deref().unwrap_or(MASTER)
}

/// A candidate cannot already reach the source, even through muted sends or sidechains.
pub(crate) fn destinations<'a>(project: &'a Project, source: &Track) -> Vec<&'a Track> {
    let Ok(plan) = project.routing() else {
        return Vec::new();
    };
    let mut blocked = vec![false; project.tracks.len()];
    for &i in plan.order.iter().rev() {
        blocked[i] = project.tracks[i].id == source.id
            || plan.edges[i]
                .iter()
                .any(|edge| edge.target.is_some_and(|j| blocked[j]));
    }
    project
        .tracks
        .iter()
        .zip(blocked)
        .filter_map(|(track, blocked)| (!blocked).then_some(track))
        .collect()
}

/// The compact selector always edits Output. The cable tool can offer other
/// kinds of connection without changing either panel's layout or input handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Mode {
    Output,
}

impl Mode {
    pub(super) const ALL: &'static [Self] = &[Self::Output];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Output => "Main output",
        }
    }

    pub(super) fn each_target(self, source: &Track, mut visit: impl FnMut(&str)) {
        match self {
            Self::Output => visit(output(source)),
        }
    }

    /// Build once per drag. No notes, clips or plug-in state enter the payload.
    pub(super) fn choices(self, project: &Project, source: &Track) -> HashSet<String> {
        let mut choices: HashSet<_> = destinations(project, source)
            .into_iter()
            .map(|track| track.id.clone())
            .collect();
        match self {
            Self::Output => {
                choices.insert(MASTER.to_owned());
                choices.remove(output(source));
            }
        }
        choices
    }

    pub(super) fn command(self, doc: &Document, source: &Track, target: &str) -> Option<Value> {
        match self {
            Self::Output => (target != output(source))
                .then(|| panels::update(doc, source, "output", json!(target))),
        }
    }
}

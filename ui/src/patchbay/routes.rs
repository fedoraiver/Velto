use super::sidechains::Inputs;
use crate::panels;
use serde_json::{Value, json};
use std::collections::HashSet;
use velto_protocol::{
    Document, Project, Track,
    routing::{MAX_SENDS, SendRoute, Tap},
};

pub(crate) const MASTER: &str = "@master";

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
    Send,
    Sidechain,
}

impl Mode {
    #[cfg(test)]
    pub(super) const ALL: &'static [Self] = &[Self::Output, Self::Send, Self::Sidechain];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Output => "Main output",
            Self::Send => "Parallel send",
            Self::Sidechain => "Sidechain",
        }
    }

    #[cfg(test)]
    pub(super) fn short_label(self) -> &'static str {
        match self {
            Self::Output => "Main output",
            Self::Send => "Send",
            Self::Sidechain => "SC",
        }
    }

    pub(super) fn includes(self, send: &SendRoute) -> bool {
        match self {
            Self::Output => false,
            Self::Send => !send.target.contains(':'),
            Self::Sidechain => send.target.contains(':'),
        }
    }

    pub(super) fn each_target(self, source: &Track, mut visit: impl FnMut(&str)) {
        match self {
            Self::Output => visit(output(source)),
            Self::Send | Self::Sidechain => {
                for send in source.sends.iter().filter(|s| self.includes(s)) {
                    visit(
                        send.target
                            .split_once(':')
                            .map_or(send.target.as_str(), |(id, _)| id),
                    );
                }
            }
        }
    }

    /// Build once per drag. No notes, clips or plug-in state enter the payload.
    pub(super) fn choices(self, project: &Project, source: &Track) -> HashSet<String> {
        if self != Self::Output && source.sends.len() >= MAX_SENDS {
            return HashSet::new();
        }
        let mut choices: HashSet<_> = destinations(project, source)
            .into_iter()
            .map(|track| track.id.clone())
            .collect();
        if self == Self::Output {
            choices.insert(MASTER.to_owned());
            choices.remove(output(source));
        }
        choices
    }

    pub(super) fn command(self, doc: &Document, source: &Track, target: &str) -> Option<Value> {
        self.connect(doc, source, target, &Inputs::default())
    }

    pub(super) fn connect(
        self,
        doc: &Document,
        source: &Track,
        target: &str,
        inputs: &Inputs,
    ) -> Option<Value> {
        if doc.error.is_some() {
            return None;
        }
        let project = doc.project.as_ref()?;
        let source = project.tracks.iter().find(|track| track.id == source.id)?;
        let track = match self {
            Self::Sidechain => inputs.resolve(target)?,
            Self::Output | Self::Send => target,
        };
        if !self.choices(project, source).contains(track) {
            return None;
        }
        match self {
            Self::Output => Some(panels::update(doc, source, "output", json!(target))),
            Self::Send | Self::Sidechain => Some(json!({
                "op":"edit_routing", "revision":doc.revision, "track":source.id,
                "action":"add", "kind":"send", "target":target, "tap":Tap::Post,
                "gain_db":0
            })),
        }
    }
}

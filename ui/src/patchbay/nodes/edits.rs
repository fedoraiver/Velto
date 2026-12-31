use super::*;
use crate::panels::{self, mixer::Managed};
use serde_json::json;
use velto_protocol::{
    Project,
    routing::{MAX_SENDS, SendRoute, Tap},
};

/// A send is identified by its owner and its own ID, even when several
/// sends share the same two sockets. New sends get their ID from the engine.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) enum Outlet {
    Main,
    Add,
    Send(String),
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(super) struct Line {
    pub source: String,
    pub outlet: Outlet,
}

impl Line {
    pub fn new(source: &str, outlet: Outlet) -> Self {
        Self {
            source: source.into(),
            outlet,
        }
    }

    fn send<'a>(&self, track: &'a Track) -> Option<&'a SendRoute> {
        let Outlet::Send(id) = &self.outlet else {
            return None;
        };
        track.sends.iter().find(|s| s.id == *id)
    }

    pub fn mode(&self, target: &str) -> Mode {
        if self.outlet == Outlet::Main {
            Mode::Output
        } else if target.contains(':') {
            Mode::Sidechain
        } else {
            Mode::Send
        }
    }
}

pub(super) fn owner(target: &str) -> &str {
    target.split_once(':').map_or(target, |(id, _)| id)
}

// The protocol also accepts an explicit bus 1. The Inlet for that bus uses
// the short form, including when the insert ID itself happens to be "1".
pub(super) fn address(target: &str) -> &str {
    target
        .strip_suffix(":1")
        .filter(|s| s.contains(':'))
        .unwrap_or(target)
}

#[derive(Clone, Debug)]
pub(super) enum Change {
    Connect(String),
    ToggleTap,
    Level(f64),
    Delete,
}

#[derive(Clone, Debug)]
pub(super) struct Edit {
    pub line: Line,
    pub change: Change,
}

pub(super) struct Locks(pub std::sync::Arc<Managed>);

impl Locks {
    fn blocked(&self, target: &str) -> bool {
        self.0.internal.contains(owner(target))
            || target
                .split_once(':')
                .is_some_and(|(track, slot)| self.0.instrument(track, owner(slot)))
    }

    pub fn allows(&self, track: &Track, line: &Line) -> bool {
        if self.0.invalid || self.0.internal.contains(&track.id) || track.id != line.source {
            return false;
        }
        match &line.outlet {
            Outlet::Main => !self.0.output(&track.id) && !self.blocked(output(track)),
            Outlet::Add => track.sends.len() < MAX_SENDS,
            Outlet::Send(_) => line
                .send(track)
                .is_some_and(|s| !matches!(s.tap, Tap::Output { .. }) && !self.blocked(&s.target)),
        }
    }

    /// Called once on pickup, and again for the actual drop. Repatching an
    /// existing send consumes no new slot, even at the track limit.
    pub fn choices(&self, view: &View<'_>, line: &Line) -> HashSet<String> {
        let mut result = HashSet::new();
        let Some(project) = &view.doc.project else {
            return result;
        };
        let Some(&track) = view.tracks.get(line.source.as_str()) else {
            return result;
        };
        if !view.writable || !self.allows(track, line) {
            return result;
        }
        if line.outlet == Outlet::Add
            && project
                .tracks
                .iter()
                .map(|t| t.sends.len() + t.inserts.len())
                .sum::<usize>()
                >= 2048
        {
            return result;
        }
        if line.outlet == Outlet::Main {
            result = Mode::Output.choices(project, track);
            result.retain(|id| !self.blocked(id));
        } else {
            for dest in routes::destinations(project, track) {
                if !self.blocked(&dest.id) {
                    result.insert(dest.id.clone());
                    result.extend(
                        view.inputs
                            .on(&dest.id)
                            .iter()
                            .filter(|p| !self.blocked(&p.address))
                            .map(|p| p.address.clone()),
                    );
                }
            }
            if let Some(send) = line.send(track)
                && !view
                    .inputs
                    .pin(address(&send.target))
                    .is_some_and(|p| p.grouped())
            {
                result.remove(address(&send.target));
            }
        }
        result
    }

    pub fn command(&self, view: &View<'_>, edit: &Edit) -> Option<Value> {
        let doc = view.doc;
        let line = &edit.line;
        let track = *view.tracks.get(line.source.as_str())?;
        if !view.writable || doc.error.is_some() || !self.allows(track, line) {
            return None;
        }
        if let Change::Connect(target) = &edit.change {
            let choice = if target.contains(':') {
                view.inputs.choice(target)?
            } else {
                target.as_str()
            };
            if !self.choices(view, line).contains(choice)
                || line
                    .send(track)
                    .is_some_and(|s| address(&s.target) == target)
            {
                return None;
            }
            if !matches!(line.outlet, Outlet::Send(_)) {
                return line.mode(target).connect(doc, track, target, &view.inputs);
            }
        }
        let send = line.send(track)?;
        let mut request = json!({"op":"edit_routing","track":track.id,"revision":doc.revision,
            "kind":"send","id":send.id,"action":"update"});
        match &edit.change {
            Change::Connect(target) => request["target"] = json!(target),
            Change::ToggleTap => request["tap"] = json!(toggle(&send.tap)),
            Change::Level(db) => {
                if !(-90.0..=12.).contains(db) || *db as f32 == send.gain_db {
                    return None;
                }
                return Some(panels::write_parameter(
                    doc,
                    &send.address(track),
                    json!(db),
                ));
            }
            Change::Delete => request["action"] = json!("delete"),
        }
        Some(request)
    }
}

fn toggle(tap: &Tap) -> Tap {
    if *tap == Tap::Pre {
        Tap::Post
    } else {
        Tap::Pre
    }
}

#[derive(Debug)]
pub(super) struct Cable {
    pub line: Line,
    pub target: String,
    pub level: Option<(Tap, f32)>,
}

impl Cable {
    pub fn mode(&self) -> Mode {
        self.line.mode(&self.target)
    }

    pub fn label(&self, zh: bool) -> String {
        let mut label = format!("{} · {}", tr(zh, self.mode().label()), self.line.source);
        if let Outlet::Send(id) = &self.line.outlet {
            label.push_str(&format!(" · {id}"));
        }
        let target = if self.target == MASTER {
            tr(zh, "Master")
        } else {
            self.target.clone()
        };
        label.push_str(&format!(" → {target}"));
        if let Some((tap, gain)) = &self.level {
            let name = match tap {
                Tap::Pre => tr(zh, "Pre-fader"),
                Tap::Post => tr(zh, "Post-fader"),
                Tap::Output { .. } => format!("{} · {}", tr(zh, "Auxiliary output"), tap.key()),
            };
            label.push_str(&format!(" · {name} · {gain} dB"));
        }
        label
    }
}

/// Apply the receipt only to the visible connections. Never mutate or clone
/// the document (which also contains clips and device state).
pub(super) fn cables(project: &Project, pending: Option<&Edit>) -> Vec<Cable> {
    let mut cables = Vec::new();
    for t in &project.tracks {
        cables.push(Cable {
            line: Line::new(&t.id, Outlet::Main),
            target: output(t).into(),
            level: None,
        });
        cables.extend(t.sends.iter().map(|s| Cable {
            line: Line::new(&t.id, Outlet::Send(s.id.clone())),
            target: address(&s.target).into(),
            level: Some((s.tap.clone(), s.gain_db)),
        }));
    }
    if let Some(Edit { line, change }) = pending {
        if let Change::Connect(target) = change
            && line.outlet == Outlet::Add
        {
            cables.push(Cable {
                line: line.clone(),
                target: target.clone(),
                level: Some((Tap::Post, 0.)),
            });
        } else if let Some(index) = cables.iter().position(|c| &c.line == line) {
            let cable = &mut cables[index];
            match change {
                Change::Connect(target) => cable.target.clone_from(target),
                Change::ToggleTap => {
                    if let Some((tap, _)) = &mut cable.level {
                        *tap = toggle(tap);
                    }
                }
                Change::Level(db) => {
                    if let Some((_, level)) = &mut cable.level {
                        *level = *db as f32;
                    }
                }
                Change::Delete => {
                    cables.remove(index);
                }
            }
        }
    }
    cables
}

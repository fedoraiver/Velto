//! Cursor readers supply fresh pages, the latest window context and their
//! own catalog checks. This state machine never sends a command or opens a port.
use super::{Edge, IDLE_MS, Kind, Mapping, Source, Target};
use crate::{Document, live::MidiAction, midi_ports::MidiPage, parameters::Parameter};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// Bound fan-out before copying arguments or building window snapshots.
pub const MAX_ACTIONS: usize = 16;

#[derive(Debug)]
pub enum Effect {
    Action {
        command: String,
        args: Value,
        time_us: u64,
    },
    /// A revision-checked set_parameter or transaction request.
    Edit(Value),
    /// Discard the entire page if it exceeds the action budget.
    Overflow,
}

fn eligible(
    mapping: &Mapping,
    allow: &impl Fn(&str, &Value) -> bool,
    view: &Value,
    doc: &Document,
) -> bool {
    mapping.matches_context(view)
        && match &mapping.target {
            Target::Action { command, args, .. } => allow(command, args),
            Target::Parameter {
                project, address, ..
            } => {
                doc.error.is_none()
                    && doc.project.as_ref().is_some_and(|p| {
                        p.id == *project
                            && Parameter::resolve(p, address)
                                .is_some_and(|(_, param)| param.range().is_some())
                    })
            }
        }
}

struct Hold {
    stream: u64,
    armed: bool,
}

struct Edit {
    stream: u64,
    revision: u64,
    last: Instant,
    value: f64,
}

#[derive(Default)]
pub struct Gestures {
    held: BTreeMap<String, Hold>,
    edits: BTreeMap<String, Edit>,
}

impl Gestures {
    fn cancel(&mut self, m: &Mapping) {
        self.held.remove(&m.id);
        self.edits.remove(&m.id);
    }

    /// Use one instance per focused window and validated mapping list.
    /// Reset on focus loss, a new reader, configuration replacement or a lost
    /// connection. Pass None between pages to cancel ineligible releases and edits.
    /// The caller must check the live action catalog and dispatch with its own authority.
    pub fn advance(
        &mut self,
        mappings: &[Mapping],
        view: &Value,
        doc: &Document,
        page: Option<MidiPage>,
        now: Instant,
        allow_action: impl Fn(&str, &Value) -> bool,
    ) -> Vec<Effect> {
        if view["windowFocus"] != true
            || view["textInputFocus"] != false
            || view["terminalFocus"] != false
            || page.as_ref().is_some_and(|p| p.truncated || p.more)
        {
            *self = Self::default();
            return vec![];
        }
        let mut out = Vec::new();
        // Evaluate conditions even on frames with no packets. A lost context
        // invalidates release ownership until the control goes low again.
        let active: Vec<_> = mappings
            .iter()
            .map(|m| {
                let available = eligible(m, &allow_action, view, doc);
                if let Some(hold) = self.held.get_mut(&m.id) {
                    hold.armed &= available;
                }
                if !available
                    || self
                        .edits
                        .get(&m.id)
                        .is_some_and(|e| e.revision != doc.revision)
                {
                    self.edits.remove(&m.id);
                }
                available
            })
            .collect();
        let Some(page) = page else { return out };
        for m in mappings {
            let stream = page.streams.get(&m.source.port);
            if self
                .held
                .get(&m.id)
                .is_some_and(|h| Some(&h.stream) != stream)
                || self
                    .edits
                    .get(&m.id)
                    .is_some_and(|e| Some(&e.stream) != stream)
            {
                self.cancel(m);
            }
        }
        for event in page.events {
            if page.streams.get(&event.port) != Some(&event.stream) {
                continue;
            }
            if event.action == MidiAction::Panic {
                for m in mappings
                    .iter()
                    .filter(|m| m.source.port == event.port && m.source.channel == event.channel)
                {
                    self.cancel(m);
                }
                continue;
            }
            let Some((source, value)) = Source::read(&event) else {
                continue;
            };
            for (m, &available) in mappings
                .iter()
                .zip(&active)
                .filter(|(m, _)| m.source == source)
            {
                match &m.target {
                    Target::Action {
                        command,
                        args,
                        edge,
                        threshold,
                    } => {
                        let high = value
                            >= if source.kind == Kind::Note {
                                1
                            } else {
                                *threshold
                            };
                        let fire = if high {
                            if self.held.contains_key(&m.id) {
                                continue;
                            }
                            self.held.insert(
                                m.id.clone(),
                                Hold {
                                    stream: event.stream,
                                    armed: available,
                                },
                            );
                            *edge == Edge::Press
                        } else {
                            self.held.remove(&m.id).is_some_and(|hold| hold.armed)
                                && *edge == Edge::Release
                        };
                        if fire && available {
                            if out.len() == MAX_ACTIONS {
                                *self = Self::default();
                                return vec![Effect::Overflow];
                            }
                            out.push(Effect::Action {
                                command: command.clone(),
                                args: args.clone(),
                                time_us: event.timestamp_us,
                            });
                        }
                    }
                    Target::Parameter { low, high, .. } if available => {
                        let value = match value {
                            0 => *low,
                            127 => *high,
                            v => low + (high - low) * f64::from(v) / 127.,
                        };
                        self.edits.insert(
                            m.id.clone(),
                            Edit {
                                stream: event.stream,
                                revision: doc.revision,
                                last: now,
                                value,
                            },
                        );
                    }
                    _ => {}
                }
            }
        }
        // Wait for a fresh page after the quiet period, so a disconnect can
        // cancel the gesture even if no more MIDI packets ever arrive.
        if !self.edits.is_empty()
            && self
                .edits
                .values()
                .all(|e| now.duration_since(e.last) >= Duration::from_millis(IDLE_MS))
        {
            let mut edits = Vec::new();
            for m in mappings {
                if let Target::Parameter { address, .. } = &m.target
                    && let Some(edit) = self.edits.remove(&m.id)
                {
                    edits.push(json!({"op":"set_parameter","address":address,"value":edit.value}));
                }
            }
            let mut request = if edits.len() == 1 {
                edits.remove(0)
            } else {
                json!({"op":"transaction","edits":edits})
            };
            request["revision"] = json!(doc.revision);
            out.push(Effect::Edit(request));
        }
        out
    }
}

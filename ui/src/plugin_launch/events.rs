//! A hint may advance the next status read, never an open, placement or
//! input pass. The socket and the launch queue each validate their own copy.
use super::{Document, Duration, Instant, Job, Launches, Step, Studio, Value};

#[cfg(test)]
mod tests;

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum Phase {
    Host,
    Window,
    Measured,
}

pub(crate) struct Watch {
    id: Option<u64>,
    revision: u64,
    instance: String,
    generation: Option<u64>,
    embed_ticket: Option<u64>,
    external_ticket: Option<u64>,
    since: Instant,
    last: Option<Phase>,
    queued: bool,
}

impl Watch {
    pub(crate) fn request(cmd: &Value, now: Instant) -> Option<Self> {
        let (generation, embed_ticket) = match (cmd["op"].as_str()?, cmd["action"].as_str()?) {
            ("control_plugin_host", "start") if cmd["isolated"] == true => (None, None),
            ("control_plugin_editor", "open") => (
                Some(cmd["generation"].as_u64()?),
                match cmd.get("embed_ticket") {
                    Some(ticket) => Some(ticket.as_u64().filter(|&n| n != 0)?),
                    None => None,
                },
            ),
            _ => return None,
        };
        let external_ticket = match cmd.get("external_ticket") {
            Some(ticket) if embed_ticket.is_none() && generation.is_some() => {
                Some(ticket.as_u64().filter(|&n| n != 0)?)
            }
            Some(_) => return None,
            None => None,
        };
        Some(Self {
            external_ticket,
            id: None,
            revision: cmd["revision"].as_u64()?,
            instance: cmd["instance"].as_str()?.to_owned(),
            generation,
            embed_ticket,
            since: now,
            last: None,
            queued: false,
        })
    }

    pub(crate) fn acknowledge(mut self, reply: &Value) -> Option<Self> {
        let result = &reply["result"];
        if reply["ok"] != true || result["revision"] != self.revision {
            return None;
        }
        if let Some(generation) = self.generation {
            if result["instance"] != self.instance
                || result["generation"] != generation
                || !result["pending"].is_boolean()
            {
                return None;
            }
        } else if result["busy"] != true {
            return None;
        }
        self.id = Some(result["editor_watch"].as_u64().filter(|&id| id != 0)?);
        Some(self)
    }

    pub(crate) fn current(&self, revision: Option<u64>, now: Instant) -> bool {
        revision == Some(self.revision)
            && now.saturating_duration_since(self.since) < super::TIMEOUT
            && !matches!(self.last, Some(Phase::Host | Phase::Measured))
            && !(self.last == Some(Phase::Window) && self.embed_ticket.is_none())
    }

    pub(crate) fn cancelled_by(&self, request: &Value) -> bool {
        request["op"] == "control_plugin_editor"
            && request["action"] == "close"
            && request["instance"] == self.instance
            && self.generation.is_some_and(|g| request["generation"] == g)
            && (self.embed_ticket.is_some_and(|t| {
                request["embed_ticket"] == t && request["external_ticket"].is_null()
            }) || self.external_ticket.is_some_and(|t| {
                request["external_ticket"] == t && request["embed_ticket"].is_null()
            }))
    }

    pub(crate) fn accept(&mut self, event: &Value, revision: Option<u64>, now: Instant) -> bool {
        let Some(id) = self.id else { return false };
        if !self.current(revision, now)
            || event["watch"] != id
            || event["revision"] != self.revision
            || !event["project_id"].is_string()
            || event["instance"] != self.instance
            || !event["generation"].is_u64()
            || self.generation.is_some_and(|g| event["generation"] != g)
            || self.external_ticket.map_or_else(
                || !event["external_ticket"].is_null(),
                |ticket| event["external_ticket"] != ticket,
            )
            || self.embed_ticket.map_or_else(
                || !event["embed_ticket"].is_null(),
                |ticket| event["embed_ticket"] != ticket,
            )
        {
            return false;
        }
        let Some(phases) = event["phases"].as_array() else {
            return false;
        };
        let phase = match (self.generation, phases.as_slice()) {
            (None, [a]) if a == "host_ready" => Phase::Host,
            (Some(_), [a]) if a == "window_created" => Phase::Window,
            (Some(_), [a]) if a == "client_measured" => Phase::Measured,
            (Some(_), [a, b]) if a == "window_created" && b == "client_measured" => Phase::Measured,
            _ => return false,
        };
        if self.last.is_some_and(|last| last >= phase) {
            return false;
        }
        self.last = Some(phase);
        true
    }

    // Every ordinary request also triggers sync. Shorten only the idle gap
    // during launch, then return to the normal cadence even if a hint is lost.
    pub(crate) fn delay_ms(&self, now: Instant, normal: u64) -> u64 {
        match now.saturating_duration_since(self.since) {
            age if age < Duration::from_millis(320) => normal.min(16),
            age if age < Duration::from_secs(3) => normal.min(50),
            _ => normal,
        }
    }
}

impl Job {
    pub(super) fn update_watch(&mut self, step: Step, reply: &Value, now: Instant) {
        if !matches!(
            step,
            Step::Waiting { started: true } | Step::Opening { .. } | Step::Preparing { .. }
        ) {
            self.watch = None;
        } else if matches!(self.step, Step::Start | Step::Show { .. }) {
            self.watch = self.watch.take().and_then(|w| w.acknowledge(reply));
        } else if let Some(watch) = &mut self.watch
            && std::mem::take(&mut watch.queued)
        {
            // The outstanding read may have run just before the change.
            self.due = now;
        }
    }
}

impl Launches {
    fn notify(&mut self, event: &Value, doc: &Document, now: Instant) {
        let Some(job) = self.jobs.front_mut() else {
            return;
        };
        if job.window.is_none()
            || job.deadline.is_some_and(|end| now >= end)
            || !matches!(
                job.step,
                Step::Waiting { started: true } | Step::Opening { .. } | Step::Preparing { .. }
            )
            || event["project_id"] != job.project
            || job.generation.is_some_and(|g| event["generation"] != g)
            || !job.matches(doc)
        {
            return;
        }
        if let Some(watch) = &mut job.watch
            && watch.accept(event, Some(doc.revision), now)
        {
            if job.ticket.is_some() {
                watch.queued = true;
            } else {
                job.due = job.due.min(now);
            }
        }
    }
}

impl Studio {
    pub(crate) fn plugin_editor_events(&mut self, events: &Value) {
        if self.offline.is_none()
            && let Some(doc) = self.doc.as_deref()
        {
            self.plugin_launches.notify(events, doc, Instant::now());
        }
    }
}

//! A media UID and a plug-in instance occupy disjoint namespaces. They share
//! frame layout, placement, capture and input, never host or parameter state.
use super::*;
use crate::ara::{Editors, Status, clip, command};
use serde::Deserialize;
use velto_protocol::media::{AraBinding, Region};

mod controls;
#[cfg(test)]
mod tests;

const CHANGED: &str = "The ARA editor changed. Check the clip and try again.";
const REFUSED: &str = "The ARA editor request failed.";

struct Opening {
    revision: u64,
    choice: Option<(String, String)>,
    accepted: bool,
    cancel: bool,
    generation: Option<u64>,
}

pub(super) struct Panel {
    source: String,
    binding: Option<Id>,
    search: String,
    opening: Option<Opening>,
    remove: Option<u64>,
    saved: Option<Instant>,
}

fn identity(binding: &AraBinding) -> Id {
    Id::new((
        &binding.source_id,
        &binding.modification_id,
        &binding.module_id,
        &binding.class_id,
        &binding.fingerprint,
    ))
}

impl Panel {
    fn new(region: &Region) -> Self {
        Self {
            source: region.source.clone(),
            binding: region.edits.ara.as_ref().map(identity),
            search: String::new(),
            opening: None,
            remove: None,
            saved: None,
        }
    }

    pub(super) fn reconcile(&mut self, doc: &Document, uid: &str) -> bool {
        let Some(region) = clip(doc, uid).and_then(|c| c.media.as_ref()) else {
            return false;
        };
        if self.source != region.source {
            return false;
        }
        let current = region.edits.ara.as_ref();
        if self.binding == current.map(identity) {
            return true;
        }
        // Only the first binding requested in this panel may change its
        // identity. A save or bypass leaves the modification unchanged.
        if self.binding.is_none()
            && let Some(binding) = current
            && let Some((module, class)) = self.opening.as_ref().and_then(|o| o.choice.as_ref())
            && binding.module_id == *module
            && binding.class_id == *class
        {
            self.binding = Some(identity(binding));
            return true;
        }
        false
    }
}

impl Wrapper {
    pub(super) fn raise_ara(&mut self, editors: &mut Editors, doc: &Document, uid: &str) {
        let Some(clip) = clip(doc, uid) else { return };
        if !uid.contains(':') || doc.error.is_some() {
            return;
        }
        if !self.views.contains_key(uid) {
            if self.views.len() >= 128 {
                return;
            }
            let region = clip.media.as_ref().unwrap();
            let view = View {
                title: format!("ARA · {} · {}", clip.id, region.source),
                ara: Some(Box::new(Panel::new(region))),
                mode: Mode::Native,
                ..Default::default()
            };
            self.views.insert(uid.to_owned(), view);
        }
        let view = self.views.get_mut(uid).unwrap();
        if view.ara.is_none() || view.dismissing() {
            return;
        }
        self.frames.open(uid, &view.title);
        self.frames.reveal(uid);
        if view.open {
            view.begin(Operation::Focus, doc.revision);
        }
        editors.last_poll = None;
    }

    pub(super) fn cancel_opening(&mut self, uid: &str) -> bool {
        let Some(view) = self.views.get_mut(uid) else {
            return false;
        };
        let Some(opening) = view.ara.as_mut().and_then(|p| p.opening.as_mut()) else {
            return false;
        };
        // A first binding can advance the revision. Wait for the corresponding
        // snapshot before cancelling, and keep the tab reachable on refusal.
        opening.cancel = true;
        self.frames.open(uid, &view.title);
        true
    }

    pub(super) fn flush_ara(&mut self, editors: &mut Editors, doc: &Document, remote: &Remote) {
        let now = Instant::now();
        if editors.sent.is_some() {
            return;
        }
        if !self.views.values().any(|v| v.ara.is_some()) {
            *editors = Editors::default();
            return;
        }
        if let Some(cmd) = editors.queued.take() {
            let uid = cmd["clip_uid"].as_str().unwrap();
            let Some(v) = self.views.get_mut(uid).filter(|v| v.ara.is_some()) else {
                return;
            };
            if cmd["revision"] != doc.revision || doc.error.is_some() {
                v.ara_failed(&cmd, CHANGED);
                return;
            }
            editors.poll = None;
            self.serial += 1;
            match remote.wrapper(self.serial, cmd.clone()) {
                Ok(()) => editors.sent = Some((self.serial, cmd)),
                Err(e) => v.ara_failed(&cmd, &e),
            }
            return;
        }
        if editors.poll.is_some() {
            return;
        }
        let urgent = self.views.values().any(|v| {
            v.ara.as_ref().is_some_and(|p| {
                p.opening.is_some()
                    || v.waiting_for_stream()
                    || v.queued.is_some()
                    || v.request.is_some()
            })
        });
        let delay = if editors.error.is_some() {
            1000
        } else if urgent || editors.current(doc).is_none() {
            32
        } else {
            500
        };
        if editors
            .last_poll
            .is_some_and(|last| now.duration_since(last) < Duration::from_millis(delay))
        {
            return;
        }
        self.serial += 1;
        match remote.wrapper(self.serial, json!({"op":"list_ara_editors"})) {
            Ok(()) => editors.poll = Some((self.serial, doc.revision)),
            Err(e) => editors.error = Some(e),
        }
        editors.last_poll = Some(now);
    }

    pub(super) fn receive_ara(
        &mut self,
        editors: &mut Editors,
        ticket: u64,
        reply: &Value,
        doc: Option<&Document>,
    ) -> bool {
        let cmd = if editors.sent.as_ref().is_some_and(|(t, _)| *t == ticket) {
            editors.sent.take().map(|(_, cmd)| cmd)
        } else if let Some((_, revision)) = editors.poll.filter(|(t, _)| *t == ticket) {
            editors.poll = None;
            if !doc.is_some_and(|d| d.revision == revision) {
                return true;
            }
            None
        } else {
            return false;
        };
        let Some(doc) = doc else { return true };
        let status = Status::deserialize(&reply["result"]).ok().filter(|s| {
            reply["ok"] == true && doc.project.as_ref().is_some_and(|p| s.project_id == p.id)
        });
        if let Some(cmd) = &cmd {
            let uid = cmd["clip_uid"].as_str().unwrap();
            let Some(view) = self.views.get_mut(uid).filter(|v| v.ara.is_some()) else {
                return true;
            };
            let Some(status) = &status else {
                view.ara_failed(cmd, reply["error"].as_str().unwrap_or(REFUSED));
                return true;
            };
            let revision = cmd["revision"].as_u64().unwrap();
            if status.revision < revision
                || status.revision > revision.saturating_add(1)
                || doc.revision > status.revision
            {
                view.ara_failed(cmd, CHANGED);
                return true;
            }
            if cmd["action"] == "close" {
                let row = status.row(uid);
                if !status.current(doc)
                    || status.pending_clip_uid.as_deref() == Some(uid)
                    || (!row.is_null() && (row["editor_open"] != false || row["pending"] != false))
                {
                    view.ara_failed(cmd, status.error.as_deref().unwrap_or(REFUSED));
                    return true;
                }
                self.frames.close(uid);
                self.views.remove(uid);
            } else if let Some(panel) = &mut view.ara {
                if let Some(opening) = &mut panel.opening {
                    opening.accepted = true;
                    opening.generation = status.row(uid)["generation"].as_u64();
                }
                if cmd["action"] == "save" {
                    panel.saved = Some(Instant::now());
                }
            }
        }
        let Some(mut status) = status else {
            editors.error = Some(reply["error"].as_str().unwrap_or(REFUSED).to_owned());
            return true;
        };
        if !status.current(doc) {
            // Project-changing replies can precede the corresponding sync.
            // Never use the new placement or generation against the old text.
            editors.status = None;
            editors.last_poll = None;
            return true;
        }
        editors.error = None;
        self.views.retain(|uid, view| {
            if view.ara.is_none() {
                return true;
            }
            if view.last_placement > ticket {
                // An earlier sample cannot replace the dimensions of a newer
                // stream. Preserve the last accepted row for this clip alone.
                status.editors.remove(uid);
                if let Some(previous) = editors.status.as_mut().filter(|s| s.current(doc))
                    && let Some(row) = previous.editors.remove(uid)
                {
                    status.editors.insert(uid.clone(), row);
                }
                return true;
            }
            if view.observe_ara(doc, uid, &status, editors) {
                self.frames.close(uid);
                return false;
            }
            true
        });
        editors.status = Some(status);
        true
    }
}

impl View {
    fn ara_failed(&mut self, cmd: &Value, reason: &str) {
        let Some(panel) = &mut self.ara else { return };
        if cmd["action"] == "close" {
            if let Some(opening) = &mut panel.opening {
                opening.cancel = false;
            }
        } else {
            panel.opening = None;
        }
        self.request_error = Some(reason.to_owned());
    }

    fn observe_ara(
        &mut self,
        doc: &Document,
        uid: &str,
        status: &Status,
        editors: &mut Editors,
    ) -> bool {
        let panel = self.ara.as_mut().unwrap();
        if !panel.reconcile(doc, uid) {
            return true;
        }
        let row = status.row(uid);
        let generation = row["generation"].as_u64();
        if let Some(opening) = &mut panel.opening {
            if !opening.accepted {
                return false;
            }
            let pending = status.pending_clip_uid.as_deref() == Some(uid) || row["pending"] == true;
            let last_revision = if opening.choice.is_some() {
                opening.revision.saturating_add(1)
            } else {
                opening.revision
            };
            if !(opening.revision..=last_revision).contains(&doc.revision)
                || (opening.generation.is_some() && opening.generation != generation)
            {
                self.request_error = Some(CHANGED.into());
                panel.opening = None;
                return false;
            }
            opening.generation = generation;
            if opening.cancel && (pending || row["editor_open"] == true) {
                if !editors.editing() && doc.error.is_none() {
                    editors.queued = Some(command(doc.revision, uid, "close", None));
                }
                return false;
            }
            if pending {
                return false;
            }
            panel.opening = None;
            if let Some(generation) = generation
                && panel.binding.is_some()
                && row["editor_open"] == true
                && row["pending"] == false
            {
                self.generation = generation;
                self.set_open(true);
                self.failure = None;
                self.forget_placement();
            } else {
                self.request_error = Some(
                    row["error"]
                        .as_str()
                        .or(status.error.as_deref())
                        .unwrap_or(REFUSED)
                        .to_owned(),
                );
            }
            return false;
        }
        if !self.open {
            return false;
        }
        if generation != Some(self.generation) {
            // The worker was lost or replaced. Keep Save and the refusal
            // visible, but never mount a new generation on a status poll.
            self.set_open(false);
            self.request = None;
            self.forget_placement();
            self.request_error = Some(status.error.as_deref().unwrap_or(CHANGED).to_owned());
            return false;
        }
        if self.request.is_some_and(|r| r.revision != doc.revision) {
            self.reject(Some(CHANGED));
        }
        self.observe(row)
    }

    pub(super) fn complete_ara(
        &mut self,
        id: &str,
        request: Request,
        ticket: u64,
        reply: &Value,
        doc: Option<&Document>,
    ) -> bool {
        let result = &reply["result"];
        let row = &result["editors"][id];
        if reply["ok"] != true
            || result["revision"] != request.revision
            || !doc.is_some_and(|d| {
                d.revision == request.revision
                    && d.project
                        .as_ref()
                        .is_some_and(|p| result["project_id"] == p.id)
            })
            || row["generation"] != self.generation
            || !row["pending"].is_boolean()
        {
            self.reject(Some(reply["error"].as_str().unwrap_or(CHANGED)));
            return false;
        }
        self.last_placement = self.last_placement.max(ticket);
        if request.operation == Operation::Close {
            self.request = Some(Request {
                phase: Phase::Confirming,
                ..request
            });
            return self.observe(row);
        }
        self.request = None;
        false
    }
}

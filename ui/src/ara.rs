//! Clip menus only raise a local Wrapper. Only a choice in that Wrapper may
//! request an engine-owned ARA document or attach its native editor.
use crate::{Document, tr};
use egui::{Context, Id, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Instant};
use velto_protocol::{Clip, media::AraBinding};

#[cfg(test)]
mod tests;

#[derive(Clone, Default)]
struct MenuTarget {
    project: String,
    revision: u64,
    uid: String,
}

fn menu_id() -> Id {
    Id::new("velto-ara-clip")
}

pub(crate) fn clip_menu(ui: &mut Ui, doc: &Document, clip: &Clip, zh: bool) {
    let (Some(project), Some(region)) = (doc.project.as_ref(), clip.media.as_ref()) else {
        return;
    };
    let edits = &region.edits;
    let compatible = !edits.reverse
        && edits.stretch_ratio == 1.
        && edits.pitch_semitones == 0.
        && edits.warp.is_empty();
    if ui
        .add_enabled(
            compatible && doc.error.is_none(),
            egui::Button::new(tr(zh, "ARA editor…")),
        )
        .on_disabled_hover_text(tr(
            zh,
            "Use a valid project and a forward clip without stretch, pitch edits or warp.",
        ))
        .clicked()
    {
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                menu_id(),
                MenuTarget {
                    project: project.id.clone(),
                    revision: doc.revision,
                    uid: clip.uid.clone(),
                },
            )
        });
        ui.close();
    }
}

pub(crate) fn take_target(ctx: &Context, doc: &Document) -> Option<String> {
    let target = ctx.data_mut(|data| data.remove_temp::<MenuTarget>(menu_id()))?;
    (doc.error.is_none()
        && target.revision == doc.revision
        && target.project == doc.project.as_ref()?.id)
        .then_some(target.uid)
}

pub(crate) fn clip<'a>(doc: &'a Document, uid: &str) -> Option<&'a Clip> {
    doc.project
        .as_ref()?
        .tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|c| c.uid == uid && c.media.is_some())
}

#[derive(Deserialize)]
pub(crate) struct Candidate {
    pub name: String,
    pub module_id: String,
    pub class_id: String,
    #[serde(default)]
    pub verified: bool,
}

impl Candidate {
    pub fn matches(&self, binding: &AraBinding) -> bool {
        self.module_id == binding.module_id && self.class_id == binding.class_id
    }
}

#[derive(Deserialize)]
pub(crate) struct Status {
    pub revision: u64,
    pub project_id: String,
    pub candidates: Vec<Candidate>,
    pub editors: BTreeMap<String, Value>,
    pub pending_clip_uid: Option<String>,
    pub busy: bool,
    pub error: Option<String>,
}

impl Status {
    pub fn current(&self, doc: &Document) -> bool {
        self.revision == doc.revision
            && doc
                .project
                .as_ref()
                .is_some_and(|p| p.id == self.project_id)
    }

    pub fn row(&self, uid: &str) -> &Value {
        self.editors.get(uid).unwrap_or(&Value::Null)
    }
}

pub(crate) fn command(revision: u64, uid: &str, action: &str, choice: Option<&Candidate>) -> Value {
    let mut cmd = json!({"op":"edit_ara_clip","revision":revision,
        "clip_uid":uid,"action":action});
    if let Some(candidate) = choice {
        cmd["module_id"] = json!(candidate.module_id);
        cmd["class_id"] = json!(candidate.class_id);
    }
    cmd
}

/// Serialize explicit changes, but let one replaceable status poll yield to
/// any click. Tickets come from the same monotonic sequence as placements.
#[derive(Default)]
pub(crate) struct Editors {
    pub status: Option<Status>,
    pub error: Option<String>,
    pub last_poll: Option<Instant>,
    pub poll: Option<(u64, u64)>,
    pub queued: Option<Value>,
    pub sent: Option<(u64, Value)>,
}

impl Editors {
    pub fn current(&self, doc: &Document) -> Option<&Status> {
        self.status.as_ref().filter(|s| s.current(doc))
    }

    pub fn editing(&self) -> bool {
        self.queued.is_some() || self.sent.is_some()
    }

    pub fn changing(&self, uid: &str) -> bool {
        self.queued
            .as_ref()
            .or_else(|| self.sent.as_ref().map(|(_, cmd)| cmd))
            .is_some_and(|cmd| cmd["clip_uid"] == uid)
    }
}

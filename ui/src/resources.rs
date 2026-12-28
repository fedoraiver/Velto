//! Resource Manager state belongs to this window, never to a saved layout.
//! Only the engine resolves references, owns bytes and authorizes a purge.
mod purge;
mod view;

use crate::tr;
use egui::*;
use purge::{Preview, Receipt};
use serde::Deserialize;
use serde_json::{Value, json};
use velto_protocol::{Document, Status};

const PAGE_SIZE: usize = 100;
const PREVIEW: &str = "preview_purge_unused_data";
const PURGE: &str = "purge_unused_data";

#[derive(Deserialize)]
struct Resource {
    id: String,
    name: String,
    kind: String,
    users: usize,
    protected: bool,
    in_source: bool,
    size_bytes: u64,
    #[serde(default)]
    recording: bool,
    recording_version: Option<String>,
    #[serde(default)]
    media_versions: Vec<MediaVersion>,
    state_version: Option<u32>,
    component_bytes: Option<u64>,
    controller_bytes: Option<u64>,
}

#[derive(Deserialize)]
struct MediaVersion {
    version: String,
    frames: Option<u64>,
    sample_rate: Option<u32>,
    duration_seconds: Option<f64>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(flatten)]
    resource: Resource,
    version: String,
    versions: Vec<String>,
    references: Vec<Value>,
}

#[derive(Deserialize)]
struct Page {
    total: usize,
    offset: usize,
    resources: Vec<Item>,
}

#[derive(Default)]
struct Selection {
    id: String,
    version: String,
    instance: String,
    track: String,
    start: f64,
    find_users: bool,
}

#[derive(Default)]
pub(super) struct Manager {
    file: String,
    project_id: String,
    revision: u64,
    unused: bool,
    page: Option<Page>,
    selected: Selection,
    preview: Option<Preview>,
    receipt: Option<Receipt>,
    error: Option<String>,
    visible: bool,
    ticket: u64,
    outgoing: Option<Value>,
    pending: Option<Value>,
}

impl Manager {
    // A copied panel can also display the manager. Dispatch at most one
    // request after all panels have drawn, separately from ordinary commands.
    pub fn take_request(&mut self) -> Option<(u64, Value)> {
        if !std::mem::take(&mut self.visible) {
            self.cancel_review();
            return None;
        }
        let request = self.outgoing.take()?;
        self.ticket += 1;
        self.pending = Some(request.clone());
        Some((self.ticket, request))
    }

    pub fn cancel_review(&mut self) {
        self.preview = None;
        if self.pending.as_ref().is_some_and(|r| r["op"] == PREVIEW) {
            self.pending = None;
        }
        self.outgoing = None;
    }

    pub fn fail(&mut self, message: String) {
        self.cancel_review();
        self.pending = None;
        self.error = Some(message);
    }

    pub fn receive(&mut self, ticket: u64, mut reply: Value) {
        if ticket != self.ticket {
            return;
        }
        let Some(request) = self.pending.take() else {
            return;
        };
        if reply["ok"] != true {
            self.fail(reply["error"].as_str().unwrap_or("Operation failed").into());
            return;
        }
        if self.apply(&request, reply["result"].take()).is_none() {
            self.fail("Stale or invalid resource response. Refresh the resource list.".into());
        }
    }

    fn apply(&mut self, request: &Value, result: Value) -> Option<()> {
        let op = request["op"].as_str()?;
        if matches!(op, "list_resources" | PREVIEW | PURGE)
            && (result["project_id"] != self.project_id
                || (op != PURGE && result["revision"] != self.revision))
        {
            return None;
        }
        match op {
            "list_resources" => {
                let page: Page = serde_json::from_value(result).ok()?;
                if request["offset"] != page.offset || page.resources.len() > PAGE_SIZE {
                    return None;
                }
                self.page = Some(page);
                self.selected = Selection::default();
            }
            PREVIEW => {
                let preview: Preview = serde_json::from_value(result).ok()?;
                if !preview.matches(request) {
                    return None;
                }
                self.preview = Some(preview);
            }
            PURGE => {
                let receipt: Receipt = serde_json::from_value(result).ok()?;
                if receipt.preview_id != request["preview_id"] || receipt.revision < self.revision {
                    return None;
                }
                self.receipt = Some(receipt);
                self.page = None;
            }
            "reuse_resource" | "protect_resource" => self.page = None,
            "select" => {}
            _ => return None,
        }
        Some(())
    }

    fn list(&self, offset: usize) -> Value {
        let mut request = json!({"op":"list_resources","offset":offset,"limit":PAGE_SIZE});
        if self.unused {
            request["filter"] = json!({"unused":true});
        }
        request
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
        tools: &[Value],
    ) {
        let Some(project) = doc.project.as_ref().filter(|_| doc.error.is_none()) else {
            self.cancel_review();
            ui.weak(tr(zh, "Resources require a valid project"));
            return;
        };
        let changed = self.file != doc.file || self.project_id != project.id;
        if changed || self.revision != doc.revision {
            let receipt = self
                .receipt
                .take()
                .filter(|r| !changed && r.revision == doc.revision);
            *self = Self {
                file: doc.file.clone(),
                project_id: project.id.clone(),
                revision: doc.revision,
                unused: !changed && self.unused,
                ticket: self.ticket,
                receipt,
                ..Default::default()
            };
        }
        self.visible = true;
        let busy = self.pending.is_some() || self.outgoing.is_some();
        let supported = |op: &str| tools.iter().any(|t| t["name"] == op);
        if !supported("list_resources") {
            self.cancel_review();
            ui.weak(tr(zh, "Resource Manager unavailable on this engine"));
            return;
        }
        let mut request = None;
        ScrollArea::both()
            .id_salt((&self.selected.id, self.preview.is_some()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if busy {
                    ui.weak(tr(zh, "Waiting for engine"));
                    ui.disable();
                }
                if let Some(preview) = self.preview.as_mut() {
                    let mut close = false;
                    request = preview.draw(ui, zh, self.revision, &mut close);
                    if close {
                        self.preview = None;
                    }
                } else if self.page.is_none() && self.error.is_none() {
                    request = Some(self.list(0));
                } else {
                    request = self.browser(
                        ui,
                        project,
                        status,
                        zh,
                        supported(PREVIEW) && supported(PURGE),
                    );
                }
            });
        if !busy && let Some(request) = request {
            self.preview = None;
            self.error = None;
            if request["op"] == "list_resources" {
                self.page = None;
            } else {
                self.receipt = None;
            }
            self.outgoing = Some(request);
        }
    }
}

#[cfg(test)]
mod tests;

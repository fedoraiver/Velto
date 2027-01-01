//! The browser sends a directory once. The engine owns all candidate paths
//! and checks the selected IDs against the original search at confirmation.
use crate::{
    tr,
    widgets::{UiPath, display_path, path_field},
};
use egui::{Button, ComboBox, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use velto_protocol::Document;

#[derive(Deserialize)]
struct Candidate {
    path: String,
    bytes: u64,
    fingerprint: String,
}

#[derive(Deserialize)]
struct Item {
    id: String,
    path: String,
    state: String,
    uses: usize,
    linked: bool,
    candidates: Vec<u32>,
}

#[derive(Deserialize)]
struct Review {
    items: Vec<Item>,
    candidates: BTreeMap<u32, Candidate>,
    limited: bool,
    skipped: usize,
}

#[derive(Default)]
pub(super) struct Relink {
    open: bool,
    directory: String,
    revision: Option<u64>,
    pending: Option<&'static str>,
    request_id: Option<u64>,
    ticket: Option<String>,
    poll: Option<Instant>,
    verified: u64,
    review: Option<Review>,
    choices: BTreeMap<String, u32>,
    completed: Option<(u64, Vec<(String, String)>)>,
    message: Option<&'static str>,
}

impl Relink {
    fn reset(&mut self, message: Option<&'static str>) {
        *self = Self {
            open: message.is_some(),
            directory: std::mem::take(&mut self.directory),
            message,
            ..Default::default()
        };
    }

    pub(super) fn issue(&mut self, op: &str) -> Option<u64> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        if self.pending != Some(op) && op != "cancel_media_relink" {
            return None;
        }
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        if self.pending == Some(op) {
            self.request_id = Some(serial);
        }
        Some(serial)
    }

    pub(super) fn response(&mut self, serial: u64, op: &str, reply: &Value) {
        if self.request_id == Some(serial) && self.pending == Some(op) {
            self.request_id = None;
            self.receive(op, reply);
        }
    }

    pub(super) fn sync(&mut self, active: Option<&str>) {
        if self.ticket.is_some() && self.ticket.as_deref() != active {
            *self = Self::default();
        }
    }

    pub(super) fn receive(&mut self, op: &str, reply: &Value) {
        if self.pending != Some(op) {
            return;
        }
        self.pending = None;
        if reply["ok"] != true {
            self.reset(Some(
                "Search failed or expired. Check the folder and try again.",
            ));
            return;
        }
        if op == "apply_media_relink" {
            let Some(revision) = reply["result"]["revision"].as_u64() else {
                self.reset(Some("Preview changed. Search again."));
                return;
            };
            let states = self
                .review
                .iter()
                .flat_map(|r| &r.items)
                .map(|row| {
                    let state = if self.choices.contains_key(&row.id) {
                        "available"
                    } else {
                        "missing"
                    };
                    (row.id.clone(), state.to_owned())
                })
                .collect();
            self.reset(Some("Media relinked. Undo restores the entire batch."));
            self.completed = Some((revision, states));
            return;
        }
        let result = &reply["result"];
        let Some(id) = result["preview_id"].as_str() else {
            self.reset(Some("Preview changed. Search again."));
            return;
        };
        if result["revision"].as_u64() != self.revision
            || self.ticket.as_deref().is_some_and(|old| old != id)
        {
            self.reset(Some("Preview changed. Search again."));
            return;
        }
        self.ticket = Some(id.to_owned());
        self.verified = result["verified"].as_u64().unwrap_or_default();
        match result["state"].as_str() {
            Some("searching") => {
                self.poll = Some(Instant::now() + Duration::from_millis(250));
            }
            Some("ready") => {
                let Ok(review) = serde_json::from_value::<Review>(result.clone()) else {
                    self.reset(Some("Preview changed. Search again."));
                    return;
                };
                self.poll = None;
                if !review.limited {
                    for item in &review.items {
                        if item.state == "verified"
                            && let [number] = &item.candidates[..]
                            && review.candidates.contains_key(number)
                        {
                            self.choices.insert(item.id.clone(), *number);
                        }
                    }
                }
                self.review = Some(review);
            }
            _ => self.reset(Some("Preview changed. Search again.")),
        }
    }

    pub(super) fn completed(&mut self, revision: u64) -> Vec<(String, String)> {
        if let Some((expected, states)) = &mut self.completed {
            if *expected == revision {
                return std::mem::take(states);
            }
            if *expected < revision {
                self.completed = None;
                self.message = None;
            }
        }
        Vec::new()
    }

    fn selection(&mut self, ui: &mut Ui, zh: bool) {
        let Some(review) = &self.review else {
            return;
        };
        let text = |s| tr(zh, s);
        if review.items.is_empty() {
            ui.label(text("No missing references."));
            return;
        }
        if review.limited {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                text("Search limit reached. Choose a smaller folder for complete results."),
            );
        }
        if review.skipped > 0 {
            ui.label(format!("{} · {}", text("Skipped entries"), review.skipped));
        }
        if review.items.iter().any(|row| row.linked) {
            ui.label(text(
                "Shared links change together, including retained versions.",
            ));
        }
        egui::ScrollArea::vertical()
            .id_salt("relink_candidates")
            .max_height(310.)
            .show(ui, |ui| {
                for row in &review.items {
                    ui.separator();
                    ui.strong(format!("{} · {} {}", row.id, row.uses, text("clips")));
                    ui.label(display_path(&row.path));
                    let state = match row.state.as_str() {
                        "verified" => "Content verified",
                        "ambiguous" => "Multiple matches. Choose a file or skip.",
                        "name_only" => "Name only. Verify before choosing.",
                        "content_conflict" => "Same name, different content. Skipped.",
                        "ara_bound" => "Protected by an ARA binding",
                        "embedded" => "Protected package member",
                        "inaccessible" => "Inaccessible",
                        _ => "No matching file",
                    };
                    ui.label(text(state));
                    if row.candidates.is_empty() {
                        continue;
                    }
                    let mut selected = self.choices.get(&row.id).copied();
                    let previous = selected;
                    let label = selected
                        .and_then(|n| review.candidates.get(&n))
                        .map_or_else(|| text("Skip"), |f| display_path(&f.path).into_owned());
                    ComboBox::from_id_salt(("relink", &row.id))
                        .width(ui.available_width())
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut selected, None, text("Skip"));
                            for number in &row.candidates {
                                let Some(file) = review.candidates.get(number) else {
                                    continue;
                                };
                                ui.selectable_value(
                                    &mut selected,
                                    Some(*number),
                                    display_path(&file.path),
                                )
                                .on_hover_text(format!(
                                    "{}\n{} B · SHA-256 {}",
                                    UiPath::new(&file.path),
                                    file.bytes,
                                    file.fingerprint
                                ));
                            }
                        });
                    if selected != previous {
                        for member in review.items.iter().filter(|m| {
                            m.id == row.id || (row.linked && m.linked && row.path == m.path)
                        }) {
                            match selected {
                                Some(n) if member.candidates.contains(&n) => {
                                    self.choices.insert(member.id.clone(), n);
                                }
                                _ => {
                                    self.choices.remove(&member.id);
                                }
                            }
                        }
                    }
                }
            });
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let text = |s| tr(zh, s);
        if self.revision.is_some_and(|r| r != doc.revision)
            && self.pending != Some("apply_media_relink")
        {
            self.reset(Some("Preview changed. Search again."));
        }
        if !self.open {
            if ui.small_button(text("Locate missing media…")).clicked() {
                self.open = true;
            }
            return None;
        }
        let mut request = None;
        ui.group(|ui| {
            ui.strong(text("Locate missing media"));
            if let Some(message) = self.message {
                ui.label(text(message));
            }
            let waiting = self.pending.is_some();
            if self.ticket.is_none() && !waiting {
                ui.label(text(
                    "Search only this authorized folder and its subfolders.",
                ));
                path_field(
                    ui,
                    &mut self.directory,
                    text("Authorized folder"),
                    f32::INFINITY,
                );
                ui.horizontal_wrapped(|ui| {
                    #[cfg(any(windows, target_os = "macos"))]
                    if ui.small_button(text("Browse…")).clicked()
                        && let Some(folder) = rfd::FileDialog::new().pick_folder()
                    {
                        self.directory = folder.to_string_lossy().into_owned();
                    }
                    if ui
                        .add_enabled(
                            !self.directory.trim().is_empty() && doc.error.is_none(),
                            Button::new(text("Verify and preview")),
                        )
                        .clicked()
                    {
                        self.revision = Some(doc.revision);
                        self.message = None;
                        self.completed = None;
                        self.pending = Some("preview_media_relink");
                        request = Some(json!({
                            "op":"preview_media_relink","revision":doc.revision,
                            "directory":self.directory
                        }));
                    }
                });
            } else if self.review.is_some() {
                ui.label(display_path(&self.directory));
                ui.add_enabled_ui(!waiting, |ui| self.selection(ui, zh));
                let count = self.choices.len();
                if ui
                    .add_enabled(
                        !waiting && count != 0 && doc.error.is_none(),
                        Button::new(format!("{} · {count}", text("Confirm relink"))),
                    )
                    .clicked()
                {
                    self.pending = Some("apply_media_relink");
                    request = Some(json!({
                        "op":"apply_media_relink","revision":doc.revision,
                        "preview_id":self.ticket,"choices":self.choices
                    }));
                }
            } else {
                ui.label(format!("{} · {}", text("Checking files"), self.verified));
            }
            if ui
                .add_enabled(
                    !matches!(
                        self.pending,
                        Some("apply_media_relink" | "preview_media_relink")
                    ),
                    Button::new(text("Cancel")),
                )
                .clicked()
            {
                request = self
                    .ticket
                    .as_ref()
                    .map(|ticket| json!({"op":"cancel_media_relink","preview_id":ticket}));
                self.reset(None);
            }
        });
        request
    }

    // A real button press takes precedence over the next progress request.
    pub(super) fn poll_request(&mut self, ui: &Ui, revision: u64) -> Option<Value> {
        if self.revision == Some(revision)
            && self.pending.is_none()
            && let Some(next) = self.poll
        {
            let remaining = next.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.pending = Some("poll_media_relink");
                return Some(json!({"op":"poll_media_relink","preview_id":self.ticket}));
            } else {
                ui.ctx().request_repaint_after(remaining);
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "relink/tests.rs"]
mod tests;

//! A save selection authorizes one copy of this project for this track.
//! Reading external files requires separate, explicit consent.
use crate::{
    Remote, Studio, tr,
    workbench::{Collection, collection::package_access},
};
use egui::{Button, Ui};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
};
use velto_protocol::{Document, Track};

#[cfg(test)]
mod tests;

const SAVE: &str = "Save a new package and freeze the track";
const INVALID: &str = "Could not verify the package. Freeze stopped.";
const CHANGED: &str = "The project or selected track changed. Freeze stopped.";

#[derive(Default)]
pub(crate) struct Freeze {
    serial: u64,
    pending: Option<Pending>,
    opening: Option<JoinHandle<Result<(), String>>>,
    error: Option<String>,
}

struct Pending {
    file: String,
    project: String,
    revision: u64,
    track: String,
    path: String,
    review: Review,
    phase: Phase,
}

enum Review {
    Initial,
    Consent(Value),
    Authorized(String),
    Publish(Value),
}

enum Phase {
    Ready,
    Waiting(u64),
    Replied(Value),
    Open(String),
}

fn eligible(track: &Track) -> bool {
    track.frozen_clips.is_empty()
        && !track.clips.is_empty()
        && track.clips.iter().all(|clip| clip.media.is_none())
}

impl Pending {
    fn authorize(&mut self) {
        if let Review::Consent(plan) = &self.review
            && let Some(challenge) = plan["preview_id"].as_str()
        {
            self.review = Review::Authorized(challenge.to_owned());
        }
    }

    fn matches(&self, doc: &Document, selected: Option<&str>) -> bool {
        doc.error.is_none()
            && doc.file == self.file
            && doc.revision == self.revision
            && selected == Some(self.track.as_str())
            && doc.project.as_ref().is_some_and(|p| {
                p.id == self.project && p.tracks.iter().any(|t| t.id == self.track && eligible(t))
            })
    }

    fn advance(&mut self, zh: bool) -> Result<(), String> {
        let Phase::Replied(reply) = &mut self.phase else {
            return Ok(());
        };
        if reply["ok"] != true {
            let error = match reply["error"].as_str() {
                Some("The destination already exists. Choose a new folder.") => {
                    "This package already exists. Choose a new file."
                }
                Some(message) => message,
                None => INVALID,
            };
            return Err(tr(zh, error));
        }
        let result = &mut reply["result"];
        // The engine echoes the selection in path and returns the resolved
        // destination in project. Never open a path supplied only by a reply.
        if result["revision"] != self.revision
            || result["path"] != self.path
            || result["media_mode"] != "copy"
            || !result["project"].as_str().is_some_and(|path| {
                Path::new(path) == Path::new(&self.path)
                    || (cfg!(windows) && path.eq_ignore_ascii_case(&self.path))
            })
            || !result["preview_id"].as_str().is_some_and(|id| {
                id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            })
            || !result["files"].is_array()
            || !result["media_bytes"].is_u64()
        {
            return Err(tr(zh, INVALID));
        }
        if result.get("package_access").is_some() {
            // A challenge is never a publishable preview, even if malformed.
            if !matches!(self.review, Review::Initial)
                || result["created"] != false
                || result["media_bytes"] != 0
                || !result["files"].as_array().is_some_and(Vec::is_empty)
                || !package_access::requested(result)
                || !result["package_access"].as_array().is_some_and(|paths| {
                    !paths.is_empty()
                        && paths
                            .iter()
                            .all(|p| p.as_str().is_some_and(|s| Path::new(s).is_absolute()))
                })
            {
                return Err(tr(zh, INVALID));
            }
            self.review = Review::Consent(result.take());
            self.phase = Phase::Ready;
        } else if let Review::Publish(preview) = &self.review {
            let Some(id) = result["project_id"].as_str() else {
                return Err(tr(zh, INVALID));
            };
            if result["created"] != true
                || result["preview_id"] != preview["preview_id"]
                || result["files"] != preview["files"]
                || result["media_bytes"] != preview["media_bytes"]
                || id.is_empty()
                || id.chars().any(|c| c.is_whitespace() || c.is_control())
                || id == self.project
            {
                return Err(tr(zh, INVALID));
            }
            self.phase = Phase::Open(id.to_owned());
        } else {
            if result["created"] != false
                || matches!(&self.review, Review::Authorized(challenge) if result["preview_id"] == *challenge)
            {
                return Err(tr(zh, INVALID));
            }
            self.review = Review::Publish(result.take());
            self.phase = Phase::Ready;
        }
        Ok(())
    }
}

impl Freeze {
    pub(crate) fn cancel(&mut self) {
        self.pending = None;
        self.error = None;
    }

    fn select(&mut self, doc: &Document, track: &Track, path: Option<PathBuf>, zh: bool) {
        if self.pending.is_some() || self.opening.is_some() {
            return;
        }
        let (Some(project), Some(path)) = (&doc.project, path) else {
            return;
        };
        let Some(path) = path.to_str().filter(|_| {
            path.is_absolute()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("veltopack"))
        }) else {
            self.error = Some(tr(zh, "Choose a new .veltopack file."));
            return;
        };
        self.pending = Some(Pending {
            file: doc.file.clone(),
            project: project.id.clone(),
            revision: doc.revision,
            track: track.id.clone(),
            path: path.to_owned(),
            review: Review::Initial,
            phase: Phase::Ready,
        });
    }

    fn request(&mut self) -> Option<(u64, Value)> {
        let pending = self.pending.as_mut()?;
        if !matches!(pending.phase, Phase::Ready) {
            return None;
        }
        let preview = match &pending.review {
            Review::Initial => None,
            Review::Consent(_) => return None,
            Review::Authorized(challenge) => Some(json!(challenge)),
            Review::Publish(preview) => Some(preview["preview_id"].clone()),
        };
        let mut cmd = json!({"op":"pack_project","revision":pending.revision,
            "path":pending.path,"media_mode":"copy"});
        if let Some(id) = preview {
            cmd["preview_id"] = id;
        }
        self.serial = self.serial.wrapping_add(1);
        pending.phase = Phase::Waiting(self.serial);
        Some((self.serial, cmd))
    }

    pub(crate) fn receive(&mut self, ticket: u64, reply: Value) {
        if let Some(pending) = &mut self.pending
            && matches!(pending.phase, Phase::Waiting(expected) if ticket == expected)
        {
            // A command reply precedes its sync. Wait for that snapshot before
            // publishing or opening, even when the revision has not changed.
            pending.phase = Phase::Replied(reply);
        }
    }

    fn handoff(&mut self) -> Option<(String, String, String)> {
        let Phase::Open(id) = &mut self.pending.as_mut()?.phase else {
            return None;
        };
        let id = std::mem::take(id);
        let pending = self.pending.take()?;
        Some((pending.path, id, pending.track))
    }
}

impl Studio {
    pub(crate) fn freeze_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = &mut self.collection.freeze.pending else {
            return;
        };
        let Review::Consent(plan) = &pending.review else {
            return;
        };
        let zh = self.settings.zh;
        let mut open = true;
        let mut authorized = false;
        let mut cancelled = false;
        egui::Window::new(tr(zh, SAVE))
            .id(egui::Id::new("freeze-package-consent"))
            .open(&mut open)
            .collapsible(false)
            .default_width(512.)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.strong(&pending.path);
                authorized = package_access::confirm(ui, zh, plan);
                cancelled = ui.button(tr(zh, "Cancel")).clicked();
            });
        if !open || cancelled {
            self.collection.freeze.cancel();
        } else if authorized {
            pending.authorize();
        }
    }

    fn check_freeze(&mut self) -> bool {
        let Some(pending) = &self.collection.freeze.pending else {
            return false;
        };
        if self.offline.is_some()
            || self.collection.has_package()
            || self.draft.dirty
            || !self
                .doc
                .as_deref()
                .is_some_and(|doc| pending.matches(doc, self.state.track.as_deref()))
        {
            self.collection.freeze.cancel();
            self.fail(tr(self.settings.zh, CHANGED));
            return false;
        }
        true
    }

    pub(crate) fn freeze_snapshot(&mut self) {
        if self.check_freeze()
            && let Some(pending) = &mut self.collection.freeze.pending
            && let Err(error) = pending.advance(self.settings.zh)
        {
            self.collection.freeze.cancel();
            self.fail(error);
        }
    }

    pub(crate) fn poll_freeze(&mut self, remote: &Remote) {
        let freeze = &mut self.collection.freeze;
        if let Some(error) = freeze.error.take() {
            self.fail(error);
            return;
        }
        if freeze.opening.as_ref().is_some_and(JoinHandle::is_finished) {
            let worker = freeze.opening.take().unwrap();
            if let Err(error) = worker
                .join()
                .unwrap_or_else(|_| Err("Could not open the new package.".into()))
            {
                self.fail(tr(self.settings.zh, &error));
            }
            return;
        }
        if !self.check_freeze() {
            return;
        }
        let freeze = &mut self.collection.freeze;
        if let Some((ticket, cmd)) = freeze.request() {
            if let Err(error) = remote.freeze_pack(ticket, cmd) {
                freeze.cancel();
                self.fail(error);
            }
        } else if let Some((path, project, track)) = freeze.handoff() {
            match thread::Builder::new()
                .name("open-freeze-package".into())
                .spawn(move || crate::freeze_handoff::open(&path, &project, &track))
            {
                Ok(worker) => freeze.opening = Some(worker),
                Err(error) => self.fail(error.to_string()),
            }
        }
    }
}

#[cfg(windows)]
fn choose(doc: &Document, zh: bool) -> Option<PathBuf> {
    let project = Path::new(doc.file.strip_prefix(r"\\?\").unwrap_or(&doc.file));
    let mut dialog = rfd::FileDialog::new()
        .set_title(tr(zh, SAVE))
        .add_filter("veltopack", &["veltopack"]);
    if let Some(parent) = project.parent() {
        dialog = dialog.set_directory(parent);
    }
    if let Some(name) = project
        .with_extension("veltopack")
        .file_name()
        .and_then(|s| s.to_str())
    {
        dialog = dialog.set_file_name(name);
    }
    dialog.save_file()
}

pub(crate) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    zh: bool,
    collection: &mut Collection,
    blocked: bool,
) -> Option<Value> {
    let t = |key: &str| tr(zh, key);
    let enabled = doc.error.is_none() && !blocked;
    if !track.frozen_clips.is_empty() {
        ui.separator();
        ui.strong(t("Frozen track"));
        return ui
            .add_enabled(enabled, Button::new(t("Thaw track")))
            .on_hover_text(t("Restore the original instrument clips."))
            .clicked()
            .then(|| json!({"op":"thaw_track","revision":doc.revision,"track":track.id}));
    }
    if !eligible(track) {
        return None;
    }
    let package = collection.has_package();
    let freeze = &mut collection.freeze;
    if freeze
        .pending
        .as_ref()
        .is_some_and(|p| matches!(p.review, Review::Consent(_)))
    {
        ui.weak(t("Review access to external files."));
        return None;
    }
    if freeze.pending.is_some() || freeze.opening.is_some() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(t(if freeze.opening.is_some() {
                "Opening package…"
            } else {
                "Saving package…"
            }));
        });
        return None;
    }
    let label = if package {
        "Freeze track"
    } else {
        "Freeze track…"
    };
    let clicked = ui
        .add_enabled(enabled, Button::new(t(label)).small())
        .on_hover_text(t(if package { "Freeze track" } else { SAVE }))
        .on_disabled_hover_text(doc.error.clone().unwrap_or_else(|| {
            t("Connect to the engine and save or discard any source draft first.")
        }))
        .clicked();
    if package {
        return clicked
            .then(|| json!({"op":"freeze_track","revision":doc.revision,"track":track.id}));
    }
    #[cfg(windows)]
    if clicked {
        freeze.select(doc, track, choose(doc, zh), zh);
    }
    #[cfg(not(windows))]
    {
        // The native file dialog dependency is Windows-only.
        let key = ui
            .id()
            .with(("freeze-package", &doc.file, doc.revision, &track.id));
        if clicked {
            ui.data_mut(|d| {
                d.insert_temp(
                    key,
                    Path::new(&doc.file)
                        .with_extension("veltopack")
                        .display()
                        .to_string(),
                )
            });
        }
        if let Some(mut path) = ui.data_mut(|d| d.remove_temp::<String>(key)) {
            ui.label(t("New package (.veltopack)"));
            ui.text_edit_singleline(&mut path);
            if ui.add_enabled(enabled, Button::new(t(SAVE))).clicked() {
                freeze.select(doc, track, Some(path.into()), zh);
            } else if !ui.small_button(t("Cancel")).clicked() {
                ui.data_mut(|d| d.insert_temp(key, path));
            }
        }
    }
    None
}

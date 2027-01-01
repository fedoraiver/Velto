//! Reference management and non-destructive placement edits. Only the engine checks files.
mod edit;
pub(crate) mod freeze;
mod inspector;
mod preparation;
mod relink;
pub(crate) mod separation;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) use edit::{Editor, Target};
pub(crate) use preparation::Preparation;

use crate::{arrangement::freeze_names::FreezeNames, tr};
use egui::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use velto_protocol::{Document, Project, Status, media::Source};

#[cfg(any(windows, target_os = "macos", test))]
fn picked_media_path(project: &str, file: &std::path::Path) -> Option<String> {
    use std::path::Path;

    #[cfg(windows)]
    fn disk_path(path: &Path) -> Option<&Path> {
        use std::path::{Component, Prefix};
        match path.components().next()? {
            Component::Prefix(prefix) if path.is_absolute() => match prefix.kind() {
                Prefix::VerbatimDisk(_) => Some(Path::new(&path.to_str()?[4..])),
                Prefix::Disk(_) => Some(path),
                _ => None,
            },
            _ => None,
        }
    }
    #[cfg(windows)]
    let (project, file) = (disk_path(Path::new(project))?, disk_path(file)?);
    let path = Path::new(project)
        .parent()
        .and_then(|base| file.strip_prefix(base).ok())
        // A relative Media/ path names a package member, never a picked external file.
        .filter(|relative| {
            !relative
                .iter()
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("Media"))
        })
        .unwrap_or(file)
        .to_str()?;
    if path.chars().any(char::is_control) {
        return None;
    }
    if cfg!(windows) {
        let rest = if Path::new(path).is_absolute() {
            &path[2..]
        } else {
            path
        };
        if rest.contains(':') {
            return None;
        }
        Some(path.replace('\\', "/"))
    } else {
        // The engine treats backslashes as separators on every platform.
        (!path.contains(['\\', ':']) && !path.starts_with("//")).then(|| path.to_owned())
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn browse(ui: &mut Ui, doc: &Document, path: &mut String, zh: bool) {
    let warning = ui.next_auto_id().with("invalid_media_path");
    if ui.small_button(tr(zh, "Browse…")).clicked()
        && let Some(file) = rfd::FileDialog::new().pick_file()
    {
        let picked = picked_media_path(&doc.file, &file);
        ui.data_mut(|d| d.insert_temp(warning, picked.is_none()));
        if let Some(picked) = picked {
            *path = picked;
        }
    }
    if ui.data(|d| d.get_temp::<bool>(warning).unwrap_or(false)) {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            tr(
                zh,
                "Choose a local media file with a supported path. The current path is unchanged.",
            ),
        );
    }
}

fn relink(ui: &mut Ui, doc: &Document, source: &Source, path: &str, zh: bool) -> Option<Value> {
    let changed = path != source.path && !path.trim().is_empty();
    ui.add_enabled(
        doc.error.is_none() && changed,
        Button::new(tr(zh, "Relink all uses")),
    )
    .clicked()
    .then(|| {
        json!({"op":"edit_media","action":"relink","id":source.id,
            "path":path,"revision":doc.revision})
    })
}

#[derive(Default)]
pub(super) struct Browser {
    revision: Option<u64>,
    source: Option<String>,
    path: String,
    states: HashMap<String, String>,
    bound: Bound,
    relink: relink::Relink,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Bound {
    #[default]
    Unknown,
    Seconds(f64),
    Frames(u64, u32),
}

impl Browser {
    pub fn relink_request(&mut self, op: &str) -> Option<u64> {
        self.relink.issue(op)
    }

    pub fn receive_relink(&mut self, serial: u64, op: &str, reply: &Value) {
        self.relink.response(serial, op, reply);
    }

    pub fn sync_relink(&mut self, active: Option<&str>) {
        self.relink.sync(active);
    }

    pub fn receive(&mut self, result: &Value) {
        if self.revision.is_none() || result["revision"].as_u64() != self.revision {
            return;
        }
        if let Some(items) = result["items"].as_array() {
            for item in items {
                if let (Some(id), Some(state)) = (item["id"].as_str(), item["state"].as_str()) {
                    self.states.insert(id.into(), state.into());
                }
            }
        }
    }

    fn request(&self, project: &Project, status: &Status) -> Option<Value> {
        let track = status.track.as_deref()?;
        let revision = self.revision?;
        let place = |id: &str, bound: Option<f64>| {
            let mut command = json!({"op":"edit_clip","action":"add","track":track,
            "media_id":id,"start":status.beat});
            let remaining = project.seconds_at(project.beats()) - project.seconds_at(status.beat);
            if bound.is_some_and(|n| n > remaining) {
                command["duration_seconds"] = json!(remaining);
            }
            command
        };
        if let Some(id) = &self.source {
            let source = project.media.iter().find(|source| &source.id == id)?;
            let mut edit = place(id, source.duration_seconds);
            edit["revision"] = json!(revision);
            return Some(edit);
        }
        if self.path.trim().is_empty() {
            return None;
        }
        let ids: HashSet<_> = project.media.iter().map(|m| &m.id).collect();
        // A removed or undone reference is still reserved in the engine pool.
        // Start at this document revision, even if no references remain live.
        let id = (revision..)
            .map(|i| format!("media{i}"))
            .find(|id| !ids.contains(id))?;
        let mut add = json!({"op":"edit_media","action":"add","id":id,"path":self.path});
        match self.bound {
            Bound::Unknown => {}
            Bound::Seconds(n) => add["duration_seconds"] = json!(n),
            Bound::Frames(count, rate) => {
                add["frames"] = json!(count);
                add["sample_rate"] = json!(rate);
            }
        }
        add["revision"] = json!(revision);
        add["placement"] = json!({"track":track,"start":status.beat});
        Some(add)
    }

    fn label(&self, zh: bool, id: &str, names: &FreezeNames<'_>) -> String {
        let name = names.source(id);
        let state = match self.states.get(id).map(String::as_str) {
            Some("available") => "Available",
            Some("missing") => "Missing",
            Some("not_file") => "Not a file",
            Some(_) => "Inaccessible",
            None => return name.into(),
        };
        format!("{name} · {}", tr(zh, state))
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
        preparation: &mut Preparation,
    ) -> Option<Value> {
        let p = doc.project.as_ref()?;
        let text = |key| tr(zh, key);
        if self.revision != Some(doc.revision) {
            self.revision = Some(doc.revision);
            self.states.clear();
            self.bound = Bound::Unknown;
            self.source = p
                .tracks
                .iter()
                .find(|t| Some(&t.id) == status.track.as_ref())
                .and_then(|t| t.clips.iter().find(|c| Some(&c.id) == status.clip.as_ref()))
                .and_then(|c| c.media.as_ref())
                .map(|m| m.source.clone());
            self.path = self
                .source
                .as_ref()
                .and_then(|id| p.media.iter().find(|m| &m.id == id))
                .map_or(String::new(), |m| m.path.clone());
        }
        self.states.extend(self.relink.completed(doc.revision));
        let mut request = None;
        CollapsingHeader::new(text("Media")).default_open(!p.media.is_empty()).show(ui, |ui| {
            let names = FreezeNames::new(p, zh);
            let previous = self.source.clone();
            let selected_label = self.source.as_deref().map_or_else(
                || text("New reference"),
                |id| self.label(zh, id, &names),
            );
            ComboBox::from_id_salt("media_source")
                .width(ui.available_width())
                .selected_text(selected_label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.source, None, text("New reference"));
                    for m in &p.media {
                        let label = self.label(zh, &m.id, &names);
                        ui.selectable_value(&mut self.source, Some(m.id.clone()), label)
                            .on_hover_text(crate::widgets::display_path(&m.path));
                    }
                });
            let selected = p.media.iter().find(|m| Some(&m.id) == self.source.as_ref());
            if previous != self.source {
                self.path = selected.map_or(String::new(), |m| m.path.clone());
                self.bound = Bound::Unknown;
            }
            crate::widgets::path_field(ui, &mut self.path, text("Media path"), f32::INFINITY);
            if selected.is_none() {
                ui.horizontal_wrapped(|ui| {
                    let label = match self.bound {
                        Bound::Unknown => "Unknown length",
                        Bound::Seconds(_) => "Source length (s)",
                        Bound::Frames(..) => "Source frames",
                    };
                    ComboBox::from_id_salt("source_bound").selected_text(text(label)).show_ui(ui,|ui| {
                        for (name,bound) in [("Unknown length",Bound::Unknown),("Source length (s)",Bound::Seconds(1.)),("Source frames",Bound::Frames(48000,48000))] {
                            if ui.selectable_label(name==label,text(name)).clicked() && name!=label {
                                self.bound=bound;
                            }
                        }
                    });
                    match &mut self.bound {
                        Bound::Unknown => {},
                        Bound::Seconds(n) => {ui.add(DragValue::new(n).range(f64::EPSILON..=f64::MAX).speed(0.01).max_decimals(8).suffix(" s"));},
                        Bound::Frames(count,rate) => {
                            ui.add(DragValue::new(count).range(1..=((1_u64<<52)-1))).on_hover_text(text("Source frames"));
                            ui.add(DragValue::new(rate).range(1..=768000).suffix(" Hz")).on_hover_text("1 … 768000 Hz");
                        }
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                #[cfg(any(windows, target_os = "macos"))]
                browse(ui, doc, &mut self.path, zh);
                if !p.media.is_empty() && ui.small_button(text("Check files")).clicked() {
                    request = Some(json!({"op":"check_media","revision":doc.revision}));
                }
            });
            let unavailable = self.states.values().filter(|v| *v != "available").count();
            if unavailable != 0 {
                ui.colored_label(ui.visuals().warn_fg_color, format!("{} · {unavailable}",text("Unavailable")));
            }
            if !p.media.is_empty()
                && let Some(cmd) = self.relink.draw(ui, doc, zh)
            {
                request = Some(cmd);
            }
            if let Some(source) = selected && self.path == source.path
                && let Some(cmd) = preparation.source(ui,doc,source,zh) {
                request = Some(cmd);
            }
            ui.horizontal_wrapped(|ui| {
                if let Some(source) = selected {
                    if self.path != source.path {
                        if let Some(cmd) = relink(ui,doc,source,&self.path,zh) {
                            request = Some(cmd);
                        }
                        if ui.small_button(text("Cancel")).clicked() {
                            self.path.clone_from(&source.path);
                        }
                        return;
                    }
                    if !p.tracks.iter().flat_map(|t|&t.clips).any(|c|c.media.as_ref().is_some_and(|m| m.source == source.id))
                        && ui.small_button(text("Remove reference")).clicked() {
                        request = Some(json!({"op":"edit_media","action":"delete","id":source.id,"revision":doc.revision}));
                    }
                }
                let label = if selected.is_some() { "Place at playhead" } else { "Add at playhead" };
                if ui.add_enabled(doc.error.is_none() && !self.path.trim().is_empty() && status.track.is_some() && status.beat < p.beats(),
                    Button::new(text(label))).on_hover_text(text("Place a media clip on the selected track")).clicked() {
                    request = self.request(p,status);
                }
                if selected.is_none() && !self.path.is_empty() && ui.small_button(text("Cancel")).clicked() {
                    self.path.clear();
                    self.bound = Bound::Unknown;
                }
            });
        });
        request.or_else(|| self.relink.poll_request(ui, doc.revision))
    }
}

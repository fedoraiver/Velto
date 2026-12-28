//! Project media in the Browser. File checks are explicit, revision-bound requests.
use crate::tr;
use egui::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use velto_protocol::{Document, Project, Status};

#[derive(Default)]
pub(super) struct Browser {
    revision: Option<u64>,
    source: Option<String>,
    path: String,
    states: HashMap<String, String>,
}

impl Browser {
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
        let place = |id: &str| {
            json!({"op":"edit_clip","action":"add","track":track,
            "media_id":id,"start":status.beat})
        };
        if let Some(id) = &self.source {
            let mut edit = place(id);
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
        Some(json!({"op":"transaction","revision":revision,"edits":[
            {"op":"edit_media","action":"add","id":id,"path":self.path},
            place(&id)
        ]}))
    }

    fn label(&self, zh: bool, id: &str) -> String {
        let state = match self.states.get(id).map(String::as_str) {
            Some("available") => "Available",
            Some("missing") => "Missing",
            Some("not_file") => "Not a file",
            Some(_) => "Inaccessible",
            None => return id.into(),
        };
        format!("{id} · {}", tr(zh, state))
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
    ) -> Option<Value> {
        let p = doc.project.as_ref()?;
        let text = |key| tr(zh, key);
        if self.revision != Some(doc.revision) {
            self.revision = Some(doc.revision);
            self.states.clear();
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
        let mut request = None;
        CollapsingHeader::new(text("Media")).default_open(!p.media.is_empty()).show(ui, |ui| {
            let previous = self.source.clone();
            ComboBox::from_id_salt("media_source")
                .width(ui.available_width())
                .selected_text(self.source.as_ref().map_or_else(||text("New reference"),|id|self.label(zh,id)))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.source, None, text("New reference"));
                    for m in &p.media {
                        let label = self.label(zh, &m.id);
                        ui.selectable_value(&mut self.source, Some(m.id.clone()), label).on_hover_text(&m.path);
                    }
                });
            let selected = p.media.iter().find(|m| Some(&m.id) == self.source.as_ref());
            if previous != self.source {
                self.path = selected.map_or(String::new(), |m| m.path.clone());
            }
            ui.add(TextEdit::singleline(&mut self.path).hint_text(text("Media path")).desired_width(f32::INFINITY));
            ui.horizontal_wrapped(|ui| {
                #[cfg(windows)]
                if ui.small_button(text("Browse…")).clicked()
                    && let Some(path) = rfd::FileDialog::new().pick_file()
                {
                    let file = std::path::Path::new(doc.file.strip_prefix(r"\\?\").unwrap_or(&doc.file));
                    let relative = file.parent().and_then(|base| path.strip_prefix(base).ok());
                    self.path = relative.unwrap_or(&path).to_string_lossy().replace('\\', "/");
                }
                if !p.media.is_empty() && ui.small_button(text("Check files")).clicked() {
                    request = Some(json!({"op":"check_media","revision":doc.revision}));
                }
            });
            let unavailable = self.states.values().filter(|v| *v != "available").count();
            if unavailable != 0 {
                ui.colored_label(ui.visuals().warn_fg_color, format!("{} · {unavailable}",text("Unavailable")));
            }
            ui.horizontal_wrapped(|ui| {
                if let Some(source) = selected {
                    if self.path != source.path {
                        if ui.add_enabled(!self.path.trim().is_empty(), Button::new(text("Relink all uses"))).clicked() {
                            request = Some(json!({"op":"edit_media","action":"relink","id":source.id,
                                "path":self.path,"revision":doc.revision}));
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
                if ui.add_enabled(!self.path.trim().is_empty() && status.track.is_some() && status.beat < p.beats(),
                    Button::new(text(label))).on_hover_text(text("Place a silent media clip on the selected track")).clicked() {
                    request = self.request(p,status);
                }
            });
        });
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_links_and_places_once_and_rejects_stale_checks() {
        let doc: Document = serde_json::from_value(json!({
            "revision":8,"file":"demo.velto","source":"",
            "project":{"id":"demo","id_persisted":true,"title":"Demo","tempo":120.,
            "meter":[4,4],"bars":8,"sections":[],"tracks":[],
            "media":[{"id":"media1","line":6,"path":"old.mock"}]}
        }))
        .unwrap();
        let p = doc.project.as_ref().unwrap();
        let status = Status {
            track: Some("keys".into()),
            beat: 3.,
            ..Default::default()
        };
        let mut browser = Browser::default();
        let ctx = Context::default();
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            assert!(browser.draw(ui, &doc, &status, false).is_none());
        });
        output.textures_delta.clear();
        assert!(browser.request(p, &status).is_none());
        browser.path = "new.mock".into();
        assert_eq!(
            browser.request(p, &status).unwrap(),
            json!({"op":"transaction","revision":8,"edits":[
                {"op":"edit_media","action":"add","id":"media8","path":"new.mock"},
                {"op":"edit_clip","action":"add","track":"keys","start":3.,"media_id":"media8"}
            ]})
        );
        browser.receive(&json!({"revision":8,"items":[{"id":"media1","state":"missing"}]}));
        browser.receive(&json!({"revision":7,"items":[{"id":"media1","state":"available"}]}));
        assert_eq!(browser.label(false, "media1"), "media1 · Missing");
        browser.source = Some("media1".into());
        assert_eq!(browser.request(p, &status).unwrap()["media_id"], "media1");
        browser.source = None;
        browser.revision = Some(10);
        assert_eq!(
            browser.request(p, &status).unwrap()["edits"][0]["id"],
            "media10"
        );
    }
}

use crate::tr;
use egui::{Button, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use velto_protocol::{Document, Track};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Role {
    Read,
    Propose,
    Write,
    #[serde(other)]
    Other,
}

impl Role {
    fn label(self) -> &'static str {
        match self {
            Self::Read => "Read only",
            Self::Propose => "Propose edits",
            Self::Write => "Write selected tracks",
            Self::Other => "Managed by the engine",
        }
    }
}

#[derive(Clone, Deserialize)]
struct Participant {
    actor_id: String,
    actor: String,
    role: Role,
    tracks: Vec<String>,
    following: bool,
}

impl Participant {
    fn request(&self, available: &[Track]) -> Option<Value> {
        let tracks: &[String] = match self.role {
            Role::Read | Role::Propose => &[],
            Role::Write
                if !self.tracks.is_empty()
                    && self
                        .tracks
                        .iter()
                        .all(|id| available.iter().any(|track| track.id == *id)) =>
            {
                &self.tracks
            }
            _ => return None,
        };
        Some(json!({
            "op": "set_participant",
            "actor_id": self.actor_id,
            "role": self.role,
            "tracks": tracks,
        }))
    }

    fn editor(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        ui.horizontal_wrapped(|ui| {
            for role in [Role::Read, Role::Propose, Role::Write] {
                if ui
                    .selectable_value(&mut self.role, role, t(role.label()))
                    .changed()
                {
                    self.tracks.clear();
                }
            }
        });
        let available = doc
            .project
            .as_ref()
            .filter(|_| doc.error.is_none())
            .map_or(&[][..], |project| project.tracks.as_slice());
        if self.role == Role::Write {
            if available.is_empty() {
                ui.weak(t("Write access requires a valid project with tracks."));
            } else {
                ui.weak(t(
                    "Select at least one track. Only checked tracks can be edited directly.",
                ));
                for track in available {
                    let mut selected = self.tracks.contains(&track.id);
                    if ui
                        .checkbox(&mut selected, format!("{} · {}", track.name, track.id))
                        .changed()
                    {
                        if selected {
                            self.tracks.push(track.id.clone());
                        } else {
                            self.tracks.retain(|id| *id != track.id);
                        }
                    }
                }
                if self
                    .tracks
                    .iter()
                    .any(|id| !available.iter().any(|track| track.id == *id))
                {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        t("A track is missing. Reselect the access level and tracks."),
                    );
                }
            }
        }
        self.request(available)
    }
}

#[derive(Default)]
pub(super) struct Participants {
    session_id: Option<String>,
    rows: Option<Vec<Participant>>,
    draft: Option<Participant>,
    pending: Option<&'static str>,
    error: Option<String>,
}

impl Participants {
    pub(super) fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub(super) fn sync(&mut self, session_id: Option<&str>) {
        let id = session_id.filter(|s| !s.is_empty());
        if id != self.session_id() {
            *self = Self {
                session_id: id.map(str::to_owned),
                ..Self::default()
            };
        }
    }

    pub(super) fn response(&mut self, op: &str, reply: &Value) {
        if self.pending != Some(op) {
            return;
        }
        self.pending = None;
        self.rows = None;
        self.draft = None;
        if reply["ok"] != true {
            self.error = Some(
                reply["error"]
                    .as_str()
                    .unwrap_or("Participant request failed.")
                    .to_owned(),
            );
            return;
        }
        // After a grant, fetch the authoritative list before offering another edit.
        if op == "list_participants" {
            let result = &reply["result"];
            if result["session_id"].as_str() != self.session_id() {
                self.error = Some("The participant list belongs to a different session.".into());
                return;
            }
            match serde_json::from_value(result["participants"].clone()) {
                Ok(rows) => self.rows = Some(rows),
                Err(error) => self.error = Some(format!("Invalid participant list: {error}")),
            }
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let Some(id) = self.session_id() else {
            ui.weak(t("Open a managed session to change participant access."));
            return None;
        };
        let refresh = ui
            .horizontal_wrapped(|ui| {
                ui.strong(t("Participants in this session"));
                ui.add_enabled(
                    self.pending.is_none(),
                    Button::new(t("Refresh participants")),
                )
                .clicked()
            })
            .inner;
        ui.monospace(id);
        if self.pending.is_some() {
            ui.spinner();
            return None;
        }
        if refresh || (self.rows.is_none() && self.error.is_none()) {
            self.pending = Some("list_participants");
            self.error = None;
            self.draft = None;
            return Some(json!({"op":"list_participants"}));
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, t(error));
        }
        let rows = self.rows.as_ref()?;
        if rows.is_empty() {
            ui.weak(t(
                "No participants connected. Refresh after an agent connects.",
            ));
            return None;
        }
        ui.weak(t(
            "Verify the actor ID with the agent. Names can repeat. Access ends on disconnect.",
        ));
        let mut request = None;
        for row in rows {
            ui.push_id(&row.actor_id, |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&row.actor);
                    ui.label(t(row.role.label()));
                    if row.following {
                        ui.weak(t("Following selection"));
                    }
                });
                ui.monospace(&row.actor_id);
                if row.role == Role::Write {
                    ui.label(format!("{} · {}", t("Tracks"), row.tracks.join(", ")));
                }
                if let Some(draft) = &mut self.draft
                    && draft.actor_id == row.actor_id
                {
                    let update = draft.editor(ui, doc, zh);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(update.is_some(), Button::new(t("Apply access")))
                            .clicked()
                        {
                            request = update;
                        }
                        if ui.button(t("Cancel")).clicked() {
                            self.draft = None;
                        }
                    });
                } else if row.role != Role::Other && ui.button(t("Edit access")).clicked() {
                    self.draft = Some(row.clone());
                }
            });
        }
        if request.is_some() {
            self.pending = Some("set_participant");
            self.draft = None;
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn participant(id: &str) -> Value {
        json!({"actor_id":id, "actor":"Editor", "role":"read", "tracks":[], "following":false})
    }

    #[test]
    fn write_requires_current_track_ids_and_downgrades_clear_the_scope() {
        let tracks: Vec<Track> = serde_json::from_value(json!([{
            "id":"t2", "name":"Keys", "color":[0,0,0], "sound":"sine", "gain_db":0,
            "pan":0, "mute":false, "solo":false, "clips":[], "line":1
        }]))
        .unwrap();
        let mut draft: Participant = serde_json::from_value(participant("second")).unwrap();
        draft.role = Role::Write;
        assert!(draft.request(&tracks).is_none());
        draft.tracks.push("t2".into());
        assert_eq!(
            draft.request(&tracks).unwrap(),
            json!({"op":"set_participant", "actor_id":"second", "role":"write", "tracks":["t2"]})
        );
        draft.tracks.push("missing".into());
        assert!(draft.request(&tracks).is_none());
        for role in [Role::Read, Role::Propose] {
            draft.role = role;
            assert_eq!(draft.request(&[]).unwrap()["tracks"], json!([]));
        }
        draft.role = Role::Other;
        assert!(draft.request(&tracks).is_none());
    }

    #[test]
    fn a_disconnect_or_foreign_reply_cannot_transfer_a_draft() {
        let mut page = Participants::default();
        let ctx = egui::Context::default();
        let doc = Document {
            file: "fixture.velto".into(),
            revision: 1,
            project: None,
            source: String::new(),
            error: None,
        };
        let frame = |page: &mut Participants| {
            let mut request = None;
            let mut output = ctx.run_ui(Default::default(), |ui| {
                if let Some(command) = page.show(ui, &doc, false) {
                    assert!(request.replace(command).is_none());
                }
            });
            output.textures_delta.clear();
            request
        };
        assert!(frame(&mut page).is_none());
        page.sync(Some("first-session"));
        assert_eq!(frame(&mut page), Some(json!({"op":"list_participants"})));
        assert!(frame(&mut page).is_none());
        let reply = json!({"ok":true, "result":{"session_id":"first-session",
            "participants":[participant("first"), participant("second")]}});
        page.response("list_participants", &reply);
        page.draft = Some(page.rows.as_ref().unwrap()[1].clone());
        page.sync(Some("first-session"));
        assert_eq!(page.draft.as_ref().unwrap().actor_id, "second");
        page.sync(None);
        assert!(page.draft.is_none() && page.rows.is_none());
        page.sync(Some("next-session"));
        assert_eq!(frame(&mut page), Some(json!({"op":"list_participants"})));
        page.response("list_participants", &reply);
        assert!(page.error.is_some() && page.rows.is_none());
        assert!(frame(&mut page).is_none());
    }
}

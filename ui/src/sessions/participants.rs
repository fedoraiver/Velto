use super::access::{Access, Draft, Role};
use crate::tr;
use egui::{Button, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use velto_protocol::Document;

#[derive(Deserialize)]
struct Participant {
    #[serde(flatten)]
    access: Access,
    actor: String,
    client_id: String,
    following: bool,
    following_client_id: Option<String>,
}

#[derive(Deserialize)]
struct Roster {
    client_id: String,
    participants: Vec<Participant>,
}

impl Roster {
    fn parse(result: &Value) -> Option<Self> {
        let mut roster = Self::deserialize(result).ok()?;
        let mut ids = std::collections::HashSet::new();
        for row in &roster.participants {
            if row.access.actor_id.is_empty()
                || row.client_id.is_empty()
                || !ids.insert(&row.client_id)
            {
                return None;
            }
        }
        roster
            .participants
            .sort_by(|a, b| a.access.actor_id.cmp(&b.access.actor_id));
        if roster.participants.windows(2).any(|pair| {
            pair[0].access.actor_id == pair[1].access.actor_id && pair[0].access != pair[1].access
        }) {
            return None;
        }
        let me = roster.caller()?;
        (me.access.role != Role::Revoked).then_some(roster)
    }

    fn caller(&self) -> Option<&Participant> {
        self.participants
            .iter()
            .find(|row| row.client_id == self.client_id)
    }

    fn show(
        &self,
        ui: &mut Ui,
        doc: &Document,
        zh: bool,
        draft: &mut Option<Draft>,
    ) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let me = self.caller()?;
        let manage = me.access.has("manage") && me.access.tracks.is_empty();
        let mut request = None;
        if me.following && ui.button(t("Stop following")).clicked() {
            request = Some(json!({"op":"follow_selection","follow":false}));
        }
        ui.weak(t("Names can repeat. Verify the actor ID. Access applies to all clients of that actor and persists after disconnect."));
        for clients in self
            .participants
            .chunk_by(|a, b| a.access.actor_id == b.access.actor_id)
        {
            let access = &clients[0].access;
            ui.push_id(&access.actor_id, |ui| {
                ui.separator();
                ui.monospace(format!("{} · {}", t("Actor ID"), access.actor_id));
                access.summary(ui, zh);
                for row in clients {
                    ui.push_id(&row.client_id, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(&row.actor);
                            ui.monospace(format!("{} · {}", t("Client ID"), row.client_id));
                            if row.client_id == me.client_id {
                                ui.strong(t("You"));
                            } else if access.role != Role::Revoked &&
                                me.following_client_id.as_deref() != Some(row.client_id.as_str()) &&
                                ui.button(t("Follow selection")).clicked() {
                                request = Some(json!({"op":"follow_selection","follow":true,"client_id":row.client_id}));
                            }
                        });
                        if row.following {
                            let target = row.following_client_id.as_deref().unwrap_or_default();
                            ui.weak(format!("{} {target}", t("Following selection")));
                        }
                    });
                }
                if !manage {
                    return;
                }
                if let Some(edit) = draft.as_mut().filter(|edit| edit.actor_id() == access.actor_id) {
                    if me.access.actor_id == access.actor_id {
                        ui.colored_label(ui.visuals().warn_fg_color, t("Changing your own access can remove your ability to manage this session."));
                    }
                    let update = edit.editor(ui, doc, zh);
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(update.is_some(), Button::new(t("Apply access"))).clicked() {
                            request = update;
                        }
                        if ui.button(t("Cancel")).clicked() {
                            *draft = None;
                        }
                    });
                } else if ui.button(t("Edit access")).clicked() {
                    *draft = Some(Draft::new(access));
                }
            });
        }
        request
    }
}

#[derive(Default)]
pub(super) struct Participants {
    session_id: Option<String>,
    roster: Option<Roster>,
    draft: Option<Draft>,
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
        self.roster = None;
        self.draft = None;
        if reply["ok"] != true {
            self.error = Some(
                reply["error"]
                    .as_str()
                    .unwrap_or("Participant request failed.")
                    .into(),
            );
            return;
        }
        // Re-read all grants and follow targets after a successful mutation.
        if op == "list_participants" {
            let result = &reply["result"];
            if result["session_id"].as_str() != self.session_id() {
                self.error = Some("The participant list belongs to a different session.".into());
                return;
            }
            self.roster = Roster::parse(result);
            if self.roster.is_none() {
                self.error = Some("Invalid participant list.".into());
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
        if refresh || (self.roster.is_none() && self.error.is_none()) {
            self.pending = Some("list_participants");
            self.error = None;
            self.roster = None;
            self.draft = None;
            return Some(json!({"op":"list_participants"}));
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, t(error));
        }
        let request = self.roster.as_ref()?.show(ui, doc, zh, &mut self.draft)?;
        self.pending = Some(match request["op"].as_str()? {
            "set_participant" => "set_participant",
            "follow_selection" => "follow_selection",
            _ => return None,
        });
        self.draft = None;
        Some(request)
    }
}

#[cfg(test)]
#[path = "participants_tests.rs"]
mod tests;

use crate::tr;
use egui::Ui;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use velto_protocol::{Document, Track};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Role {
    Owner,
    Editor,
    Contributor,
    Reviewer,
    Viewer,
    Revoked,
}

const CAPABILITIES: [(&str, &str); 11] = [
    ("edit", "Edit"),
    ("structure", "Change structure"),
    ("propose", "Propose edits"),
    ("review", "Review proposals"),
    ("manage", "Manage access"),
    ("files", "Files"),
    ("plugins", "Plug-ins"),
    ("devices", "Devices"),
    ("transport", "Transport"),
    ("undo", "Undo"),
    ("save", "Save workspace"),
];

impl Role {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Owner => "Owner",
            Self::Editor => "Editor",
            Self::Contributor => "Contributor",
            Self::Reviewer => "Reviewer",
            Self::Viewer => "Viewer",
            Self::Revoked => "Revoked",
        }
    }

    fn grants_by_default(self, key: &str) -> bool {
        match self {
            Self::Owner => true,
            Self::Editor => matches!(key, "edit" | "structure" | "propose" | "review" | "undo"),
            Self::Contributor => matches!(key, "edit" | "propose" | "undo"),
            Self::Reviewer => matches!(key, "propose" | "review"),
            Self::Viewer | Self::Revoked => false,
        }
    }

    fn allows(self, key: &str) -> bool {
        self.grants_by_default(key) || (self == Self::Editor && key == "save")
    }

    fn defaults(self) -> Vec<String> {
        CAPABILITIES
            .iter()
            .filter(|(key, _)| self.grants_by_default(key))
            .map(|(key, _)| (*key).to_owned())
            .collect()
    }
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
pub(super) struct Access {
    pub actor_id: String,
    pub role: Role,
    pub tracks: Vec<String>,
    pub capabilities: Vec<String>,
}

impl Access {
    pub fn has(&self, key: &str) -> bool {
        self.role.allows(key) && self.capabilities.iter().any(|cap| cap == key)
    }

    pub fn summary(&self, ui: &mut Ui, zh: bool) {
        let t = |s: &str| tr(zh, s);
        let scope = if self.tracks.is_empty() {
            t("Entire project")
        } else {
            self.tracks.join(", ")
        };
        let caps: Vec<_> = CAPABILITIES
            .iter()
            .filter(|(key, _)| self.has(key))
            .map(|(_, label)| t(label))
            .collect();
        let permissions = if caps.is_empty() {
            t("No capabilities")
        } else {
            caps.join(", ")
        };
        ui.label(format!("{} · {scope}", t(self.role.label())));
        ui.weak(format!("{} · {permissions}", t("Capabilities")));
    }
}

pub(super) struct Draft {
    access: Access,
    scoped: bool,
    use_defaults: bool,
}

impl Draft {
    pub fn new(access: &Access) -> Self {
        let mut access = access.clone();
        if !access.role.allows("save") {
            access.capabilities.retain(|key| key != "save");
        }
        Self {
            scoped: access.role == Role::Contributor || !access.tracks.is_empty(),
            access,
            // The roster reports effective capabilities. Preserve them explicitly on scope edits.
            use_defaults: false,
        }
    }

    pub fn actor_id(&self) -> &str {
        &self.access.actor_id
    }

    fn set_role(&mut self, role: Role) {
        self.access.role = role;
        if role == Role::Contributor {
            self.scoped = true;
        }
        self.access.capabilities = role.defaults();
        self.use_defaults = true;
    }

    fn request(&self, available: &[Track]) -> Option<Value> {
        let access = &self.access;
        if access.actor_id.is_empty() || (access.role == Role::Contributor && !self.scoped) {
            return None;
        }
        let tracks: &[String] = if self.scoped && access.role != Role::Revoked {
            if access.tracks.is_empty()
                || access
                    .tracks
                    .iter()
                    .any(|id| !available.iter().any(|track| track.id == *id))
            {
                return None;
            }
            &access.tracks
        } else {
            &[]
        };
        let mut request = json!({"op":"set_participant", "actor_id":access.actor_id,
            "role":access.role, "tracks":tracks});
        if !self.use_defaults {
            request["capabilities"] = json!(access.capabilities);
        }
        Some(request)
    }

    pub fn editor(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        ui.horizontal_wrapped(|ui| {
            for role in [
                Role::Owner,
                Role::Editor,
                Role::Contributor,
                Role::Reviewer,
                Role::Viewer,
                Role::Revoked,
            ] {
                if ui
                    .selectable_label(self.access.role == role, t(role.label()))
                    .clicked()
                    && self.access.role != role
                {
                    self.set_role(role);
                }
            }
        });
        if self.access.role == Role::Revoked {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t("Revoke access for all clients of this actor."),
            );
            return self.request(&[]);
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(t("Capabilities"));
            if ui.button(t("Use role defaults")).clicked() {
                self.set_role(self.access.role);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (key, label) in CAPABILITIES {
                let mut enabled = self.access.has(key);
                if ui
                    .add_enabled(
                        self.access.role.allows(key),
                        egui::Checkbox::new(&mut enabled, t(label)),
                    )
                    .changed()
                {
                    self.use_defaults = false;
                    if enabled {
                        self.access.capabilities.push(key.into());
                    } else {
                        self.access.capabilities.retain(|cap| cap != key);
                    }
                }
            }
        });
        if self.access.role.allows("save") {
            ui.weak(t(
                "Saving writes the entire workspace, including other participants' unsaved edits.",
            ));
        }
        if self.access.role == Role::Owner {
            ui.weak(t(
                "File, plug-in, device and transport operations still require local authorization.",
            ));
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(t("Scope"));
            ui.add_enabled_ui(self.access.role != Role::Contributor, |ui| {
                ui.selectable_value(&mut self.scoped, false, t("Entire project"));
            });
            ui.selectable_value(&mut self.scoped, true, t("Selected tracks"));
        });
        let available = doc
            .project
            .as_ref()
            .filter(|_| doc.error.is_none())
            .map_or(&[][..], |project| project.tracks.as_slice());
        if self.scoped {
            ui.weak(t(if self.access.role == Role::Contributor {
                "Contributors require at least one selected track."
            } else {
                "Project-wide changes, global undo and access management require the entire project."
            }));
            for track in available {
                let mut selected = self.access.tracks.contains(&track.id);
                if ui
                    .checkbox(&mut selected, format!("{} · {}", track.name, track.id))
                    .changed()
                {
                    if selected {
                        self.access.tracks.push(track.id.clone());
                    } else {
                        self.access.tracks.retain(|id| *id != track.id);
                    }
                }
            }
            if self
                .access
                .tracks
                .iter()
                .any(|id| !available.iter().any(|track| track.id == *id))
            {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    t("A selected track is missing. Refresh participants before applying access."),
                );
            } else if self.access.tracks.is_empty() && self.access.role != Role::Contributor {
                ui.weak(t("Select at least one track."));
            }
        }
        self.request(available)
    }
}

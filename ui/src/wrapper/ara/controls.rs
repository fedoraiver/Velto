use super::*;
use crate::ara::Candidate;
use egui::{Button, ScrollArea, TextEdit};

impl View {
    pub(in crate::wrapper) fn ara_controls(
        &mut self,
        ui: &mut Ui,
        editors: &mut Editors,
        doc: &Document,
        uid: &str,
        zh: bool,
    ) {
        let t = |key| tr(zh, key);
        let panel = self.ara.as_mut().unwrap();
        let status = editors.current(doc);
        let row = status.map_or(&Value::Null, |s| s.row(uid));
        if let Some(reason) = self
            .request_error
            .as_deref()
            .map(|s| if s.is_empty() { REFUSED } else { s })
            .or(editors.error.as_deref())
            .or_else(|| row["error"].as_str())
            .or_else(|| status.and_then(|s| s.error.as_deref()))
        {
            ui.colored_label(ui.visuals().error_fg_color, t(reason));
        }
        if let Some(reason) = self.failure.as_deref() {
            ui.colored_label(ui.visuals().warn_fg_color, t(reason));
        }
        if let Some(opening) = &mut panel.opening {
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                if opening.cancel {
                    ui.label(t("Closing ARA editor…"));
                } else {
                    ui.label(t("Opening ARA editor…"));
                    if ui.button(t("Cancel")).clicked() {
                        opening.cancel = true;
                    }
                }
            });
            return;
        }
        let Some(status) = status else {
            ui.spinner();
            return;
        };
        let Some(region) = clip(doc, uid).and_then(|c| c.media.as_ref()) else {
            return;
        };
        let binding = region.edits.ara.as_ref();
        let companion = binding.and_then(|b| status.candidates.iter().find(|c| c.matches(b)));
        let can_start = companion.is_some() || row["generation"].is_u64();
        let missing = status
            .error
            .as_deref()
            .unwrap_or("Discover the pinned ARA companion first.");
        let mut mode = self.mode;
        if mode == Mode::Parameters {
            mode = Mode::Native;
        }
        let mut edit = None;
        let mut focus = false;
        let busy =
            editors.editing() || editors.error.is_some() || status.busy || row["pending"] == true;
        ui.push_id((doc.revision, self.generation, uid), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (target, label) in [(Mode::Native, "Native"), (Mode::External, "External")] {
                    if ui.selectable_label(mode == target, t(label)).clicked() {
                        mode = target;
                    }
                }
                if busy {
                    ui.spinner();
                }
                if let Some(binding) = binding {
                    ui.separator();
                    if self.open {
                        focus = ui
                            .add_enabled(!busy, Button::new(t("Focus editor")))
                            .clicked();
                    } else if ui
                        .add_enabled(
                            !busy && !binding.bypassed && can_start,
                            Button::new(t("Open ARA editor")),
                        )
                        .on_disabled_hover_text(t(if can_start {
                            "Enable the clip and wait for the editor."
                        } else {
                            missing
                        }))
                        .clicked()
                    {
                        edit = Some(command(doc.revision, uid, open_action(mode), None));
                    }
                    if ui
                        .add_enabled(
                            !busy && row["generation"].is_u64(),
                            Button::new(t("Save ARA edits")),
                        )
                        .on_hover_text(t("Save the editor document in this project."))
                        .clicked()
                    {
                        edit = Some(command(doc.revision, uid, "save", None));
                    }
                    let (label, action) = if binding.bypassed {
                        ("Enable ARA", "enable")
                    } else {
                        ("Bypass", "bypass")
                    };
                    let toggle = ui.add_enabled(
                        !busy && (!binding.bypassed || can_start),
                        Button::new(t(label)),
                    );
                    if toggle.clicked() {
                        edit = Some(command(doc.revision, uid, action, None));
                    } else if binding.bypassed && !can_start {
                        toggle.on_disabled_hover_text(t(missing));
                    }
                    if ui
                        .add_enabled(!busy, Button::new(t("Remove ARA…")))
                        .clicked()
                    {
                        panel.remove = Some(doc.revision);
                    }
                }
            });
            if let Some(binding) = binding {
                let name = companion
                    .map(|c| c.name.as_str())
                    .unwrap_or(&binding.class_id);
                ui.horizontal_wrapped(|ui| {
                    ui.strong(name)
                        .on_hover_text(format!("{}\n{}", binding.module_id, binding.class_id));
                    if binding.bypassed {
                        ui.weak(t("Bypassed"));
                    }
                    if panel
                        .saved
                        .is_some_and(|s| s.elapsed() < Duration::from_secs(3))
                    {
                        ui.weak(t("ARA edits saved to the project."));
                    }
                });
                if panel.remove == Some(doc.revision) {
                    ui.label(t(
                        "Remove the ARA binding and its saved edits from this clip?",
                    ));
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!busy, Button::new(t("Remove"))).clicked() {
                            edit = Some(command(doc.revision, uid, "remove", None));
                        }
                        if ui.button(t("Cancel")).clicked() {
                            panel.remove = None;
                        }
                    });
                }
            } else if let Some(choice) = picker(ui, status, &mut panel.search, zh, !busy) {
                edit = Some(command(doc.revision, uid, open_action(mode), Some(choice)));
            }
        });
        if let Some(cmd) = edit {
            panel.remove = None;
            panel.saved = None;
            self.request_error = None;
            if cmd["action"] == open_action(mode) {
                panel.opening = Some(Opening {
                    revision: doc.revision,
                    choice: cmd["module_id"].as_str().map(|module| {
                        (
                            module.to_owned(),
                            cmd["class_id"].as_str().unwrap().to_owned(),
                        )
                    }),
                    accepted: false,
                    cancel: false,
                    generation: None,
                });
            }
            editors.queued = Some(cmd);
        }
        if mode != self.mode {
            self.set_mode(mode);
            self.failure = None;
            self.forget_placement();
        }
        if focus {
            self.begin(Operation::Focus, doc.revision);
        }
    }
}

fn open_action(mode: Mode) -> &'static str {
    if mode == Mode::External {
        "open"
    } else {
        "open_embedded"
    }
}

fn picker<'a>(
    ui: &mut Ui,
    status: &'a Status,
    search: &mut String,
    zh: bool,
    enabled: bool,
) -> Option<&'a Candidate> {
    let t = |key| tr(zh, key);
    if status.candidates.is_empty() {
        if status.error.is_none() && !status.busy {
            ui.weak(t(
                "No candidates. Check the VST3 catalog in Plug-ins settings.",
            ));
        }
        return None;
    }
    ui.label(t(
        "Choose a trusted plug-in to open this clip. ARA support is checked on startup.",
    ));
    ui.add(TextEdit::singleline(search).hint_text(t("Filter plug-ins")));
    let filter = search.trim().to_lowercase();
    ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut any = false;
            for candidate in &status.candidates {
                if !filter.is_empty() && !candidate.name.to_lowercase().contains(&filter) {
                    continue;
                }
                any = true;
                let label = if candidate.verified {
                    candidate.name.clone()
                } else {
                    format!("{} · {}", candidate.name, t("ARA unverified"))
                };
                let key = (&candidate.module_id, &candidate.class_id);
                let clicked = ui
                    .push_id(key, |ui| {
                        ui.add_enabled(enabled, Button::new(label))
                            .on_hover_text(format!("{}\n{}", key.0, key.1))
                            .clicked()
                    })
                    .inner;
                if clicked {
                    return Some(candidate);
                }
            }
            if !any {
                ui.weak(t("No matching plug-ins."));
            }
            None
        })
        .inner
}

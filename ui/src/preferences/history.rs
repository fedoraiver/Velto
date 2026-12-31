use super::Preferences;
use crate::{tr, widgets};
use egui::{Button, Grid, TextEdit, Ui};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Storage {
    #[default]
    Local,
    Adjacent,
    Package,
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    runtime_steps: Option<u64>,
    runtime_bytes: Option<u64>,
    persisted_steps: Option<u64>,
    persisted_bytes: Option<u64>,
    git_commits: Option<u64>,
    git_bytes: Option<u64>,
    storage: Storage,
    #[serde(skip_serializing_if = "Option::is_none")]
    directory: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            runtime_steps: Some(20),
            runtime_bytes: None,
            persisted_steps: Some(20),
            persisted_bytes: None,
            git_commits: None,
            git_bytes: None,
            storage: Storage::Local,
            directory: None,
        }
    }
}

impl Settings {
    pub(super) fn retention_changed(&self) -> bool {
        self != &Self {
            storage: self.storage,
            directory: self.directory.clone(),
            ..Self::default()
        }
    }

    pub(super) fn storage_changed(&self) -> bool {
        self.storage != Storage::Local || self.directory.is_some()
    }

    pub(super) fn validate(&self) -> Result<(), &'static str> {
        match &self.directory {
            None if self.storage != Storage::Custom => Ok(()),
            Some(path) if !path.contains('\0') && Path::new(path).is_absolute() => Ok(()),
            _ => Err("Enter an absolute path for the history folder."),
        }
    }
}

// Keep partial input out of the auto-saved desktop. Text also preserves the
// full u64 range, including values that a floating-point widget would round.
pub(super) struct Editor {
    file: String,
    base: Settings,
    limits: [[String; 2]; 3],
    storage: Storage,
    directory: String,
}

fn limit(input: &str) -> Result<Option<u64>, &'static str> {
    let input = input.trim();
    if input.is_empty() {
        return Ok(None);
    }
    input
        .parse::<u64>()
        .map(Some)
        .map_err(|_| "Enter whole numbers from 0 to 18446744073709551615 or leave fields blank.")
}

impl Editor {
    pub(super) fn dirty(&self) -> bool {
        self.proposed().as_ref() != Ok(&self.base)
    }

    fn new(file: &str, settings: &Settings) -> Self {
        Self {
            file: file.to_owned(),
            base: settings.clone(),
            limits: [
                [settings.runtime_steps, settings.runtime_bytes],
                [settings.persisted_steps, settings.persisted_bytes],
                [settings.git_commits, settings.git_bytes],
            ]
            .map(|row| row.map(|v| v.map(|n| n.to_string()).unwrap_or_default())),
            storage: settings.storage,
            directory: settings.directory.clone().unwrap_or_default(),
        }
    }

    fn proposed(&self) -> Result<Settings, &'static str> {
        let [runtime, persisted, git] = &self.limits;
        let settings = Settings {
            runtime_steps: limit(&runtime[0])?,
            runtime_bytes: limit(&runtime[1])?,
            persisted_steps: limit(&persisted[0])?,
            persisted_bytes: limit(&persisted[1])?,
            git_commits: limit(&git[0])?,
            git_bytes: limit(&git[1])?,
            storage: self.storage,
            directory: match self.storage {
                Storage::Custom => Some(self.directory.clone()),
                _ if self.storage == self.base.storage => self.base.directory.clone(),
                _ => None,
            },
        };
        settings.validate()?;
        Ok(settings)
    }

    fn draw(&mut self, ui: &mut Ui, zh: bool) {
        let t = |s: &str| tr(zh, s);
        ui.strong(t("History retention"));
        ui.label(t(
            "Leave a limit blank for unlimited history. Enter 0 to keep no earlier entries.",
        ));
        Grid::new("history-limits").show(ui, |ui| {
            ui.label(t("History"));
            ui.label(t("Steps or commits"));
            ui.label(t("Bytes"));
            ui.end_row();
            let labels = ["Undo while open", "Undo after closing", "Local Git history"];
            for (label, row) in labels.into_iter().zip(&mut self.limits) {
                ui.label(t(label));
                for field in row {
                    let invalid = limit(field).is_err();
                    let mut input = TextEdit::singleline(field)
                        .desired_width(160.)
                        .hint_text(t("Unlimited"));
                    if invalid {
                        input = input.text_color(ui.visuals().error_fg_color);
                    }
                    widgets::text_field(ui, input);
                }
                ui.end_row();
            }
        });
        ui.weak(t("Draft recovery is independent of undo limits."));
        ui.weak(t("Git limits apply only to repositories without remotes."));
        ui.separator();
        ui.strong(t("History storage"));
        ui.horizontal_wrapped(|ui| {
            for (storage, label) in [
                (Storage::Local, "Local app data"),
                (Storage::Package, "Inside the project package"),
                (Storage::Adjacent, "Beside the project package"),
                (Storage::Custom, "Custom folder"),
            ] {
                ui.selectable_value(&mut self.storage, storage, t(label));
            }
        });
        if self.storage == Storage::Package {
            ui.weak(t("Saving includes protected shared undo history. Recovery and independent drafts stay local."));
        }
        if self.storage == Storage::Custom {
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 100.).max(80.);
                widgets::path_field(ui, &mut self.directory, t("Absolute folder path"), width);
                #[cfg(any(windows, target_os = "macos"))]
                if ui.button(t("Browse")).clicked()
                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                    && let Some(path) = folder.to_str()
                {
                    self.directory = path.to_owned();
                }
            });
        }
    }
}

impl Preferences {
    pub(super) fn history_controls(&mut self, ui: &mut Ui, current: &mut Settings) {
        let zh = self.zh;
        let t = |s: &str| tr(zh, s);
        let editor = self
            .history
            .get_or_insert_with(|| Box::new(Editor::new(&self.file, current)));
        // A preferences reload supersedes any unapplied copy of this policy.
        if editor.file != self.file || editor.base != *current {
            **editor = Editor::new(&self.file, current);
        }
        editor.draw(ui, zh);
        let proposed = editor.proposed();
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, t(error));
        } else if let Err(error) = &proposed {
            ui.colored_label(ui.visuals().warn_fg_color, t(error));
        }
        ui.horizontal_wrapped(|ui| {
            let changed = proposed.as_ref() != Ok(&*current);
            let valid = self.error.is_none() && proposed.is_ok();
            if ui
                .add_enabled(changed && valid, Button::new(t("Apply history settings")))
                .clicked()
                && let Ok(settings) = proposed
            {
                *current = settings;
                self.history = None;
            }
            if ui
                .add_enabled(changed, Button::new(t("Discard changes")))
                .clicked()
            {
                self.history = None;
            }
        });
    }
}

#[cfg(test)]
mod tests;

//! Shared by the package dialog and the save-before-freeze workflow. File
//! choices live only in this view of this challenge, never in preferences.
use crate::tr;
use egui::{Button, Label, ScrollArea, Ui};
use serde_json::Value;
use std::path::Path;

pub(crate) fn requested(plan: &Value) -> bool {
    plan.get("package_access").is_some()
}

fn paths(plan: &Value) -> Option<Vec<&str>> {
    let list = plan["package_access"].as_array()?;
    if plan["created"] != false
        || plan["media_mode"] != "copy"
        || plan["preview_id"].as_str()?.is_empty()
        || !Path::new(plan["project"].as_str()?).is_absolute()
        || list.is_empty()
    {
        return None;
    }
    list.iter()
        .map(|entry| {
            entry
                .as_str()
                .filter(|name| Path::new(name).is_absolute() && !name.chars().any(char::is_control))
        })
        .collect()
}

#[derive(Clone)]
struct Choices {
    frame: u64,
    checked: Vec<bool>,
}

impl Choices {
    fn resume(previous: Option<Self>, frame: u64, count: usize) -> Self {
        let checked = previous
            .filter(|p| frame.saturating_sub(p.frame) <= 1 && p.checked.len() == count)
            .map_or_else(|| vec![false; count], |p| p.checked);
        Self { frame, checked }
    }

    fn complete(&self) -> bool {
        !self.checked.is_empty() && self.checked.iter().all(|&checked| checked)
    }
}

pub(crate) fn confirm(ui: &mut Ui, zh: bool, plan: &Value) -> bool {
    let t = |key: &str| tr(zh, key);
    let Some(files) = paths(plan) else {
        ui.label(t("Cannot verify the file list. Preview the package again."));
        return false;
    };
    let target = plan["project"].as_str().unwrap();
    let id = ui.id().with((
        "package_access",
        plan["preview_id"].as_str(),
        target,
        &files,
    ));
    let previous = ui.data_mut(|data| data.get_temp::<Choices>(id));
    let mut choices = Choices::resume(previous, ui.ctx().cumulative_frame_nr(), files.len());
    ui.strong(t("Allow file access for this package?"));
    ui.add(Label::new(target).wrap());
    ui.label(t("Check each file you trust, including any retained versions. Access expires after two minutes and applies only to this copy."));
    ScrollArea::vertical()
        .id_salt(id)
        .max_height(180.)
        .show(ui, |ui| {
            for (file, checked) in files.iter().zip(&mut choices.checked) {
                ui.horizontal_top(|ui| {
                    ui.checkbox(checked, "");
                    ui.add(Label::new(*file).wrap().selectable(true));
                });
            }
        });
    let allow = ui
        .add_enabled(
            choices.complete(),
            Button::new(t("Allow reading these files and preview")),
        )
        .clicked();
    ui.data_mut(|data| {
        if allow {
            data.remove::<Choices>(id);
        } else {
            data.insert_temp(id, choices);
        }
    });
    allow
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn package_access_requires_every_file_and_resets_after_dismissal() {
        let mut choices = Choices::resume(None, 10, 2);
        choices.checked[0] = true;
        assert!(!choices.complete());
        choices.checked[1] = true;
        assert!(Choices::resume(Some(choices.clone()), 11, 2).complete());
        assert!(!Choices::resume(Some(choices.clone()), 12, 2).complete());
        assert!(!Choices::resume(Some(choices), 11, 1).complete());
        assert!(!Choices::resume(None, 11, 2).complete());
    }

    #[test]
    fn malformed_access_lists_never_become_package_previews() {
        let root = if cfg!(windows) {
            "D:/Folder"
        } else {
            "/Folder"
        };
        let mut plan = json!({
            "created":false, "media_mode":"copy", "project":format!("{root}/Copy.veltopack"),
            "preview_id":"challenge", "package_access":[format!("{root}/Original.aiff")]
        });
        assert!(requested(&plan) && paths(&plan).is_some());
        for list in [
            json!([]),
            json!(["relative.wav"]),
            json!([null]),
            Value::Null,
        ] {
            plan["package_access"] = list;
            assert!(requested(&plan) && paths(&plan).is_none());
        }
        assert!(!requested(&json!({"preview_id":"reviewed"})));
    }
}

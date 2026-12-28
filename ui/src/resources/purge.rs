use super::*;
use std::collections::HashSet;

#[derive(Deserialize)]
struct Entry {
    #[serde(flatten)]
    resource: Resource,
    #[serde(default)]
    version: String,
    candidate: bool,
    reasons: Vec<String>,
    dependencies: Vec<String>,
    recursive_dependencies: Vec<String>,
    history: Vec<String>,
    backups: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct Preview {
    preview_id: Value,
    recursive: bool,
    include_history: bool,
    candidates: Vec<String>,
    resources: Vec<Entry>,
    reclaimable_bytes: u64,
    affected_history: Vec<String>,
    // A reply or a saved layout can never supply the user's consent.
    #[serde(skip)]
    confirm_history: bool,
}

#[derive(Deserialize)]
pub(super) struct Receipt {
    pub(super) preview_id: Value,
    pub(super) revision: u64,
    purged: Vec<String>,
    reclaimed_bytes: u64,
    affected_history: Vec<String>,
}

fn details(ui: &mut Ui, zh: bool, label: &str, values: &[String]) {
    if !values.is_empty() {
        ui.label(format!("{} · {}", tr(zh, label), values.join(", ")));
    }
}

impl Receipt {
    pub(super) fn draw(&self, ui: &mut Ui, zh: bool) {
        ui.strong(format!(
            "{} · {}    {} · {} B",
            tr(zh, "Purged"),
            self.purged.len(),
            tr(zh, "Reclaimed"),
            self.reclaimed_bytes
        ));
        details(ui, zh, "Affected history", &self.affected_history);
    }
}

impl Preview {
    pub(super) fn request(revision: u64, recursive: bool, include_history: bool) -> Value {
        json!({"op":PREVIEW,"revision":revision,"recursive":recursive,"include_history":include_history})
    }

    // A confirmation covers exactly the rows shown as candidates. Never
    // reconstruct the candidate set or byte savings from the visible page.
    pub(super) fn matches(&self, request: &Value) -> bool {
        if !(self
            .preview_id
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
            || self.preview_id.is_u64())
            || self.recursive != request["recursive"]
            || self.include_history != request["include_history"]
            || (!self.include_history && !self.affected_history.is_empty())
        {
            return false;
        }
        let mut candidates: HashSet<_> = self.candidates.iter().collect();
        let mut seen = HashSet::new();
        candidates.len() == self.candidates.len()
            && self.resources.iter().all(|row| {
                let r = &row.resource;
                !r.id.is_empty()
                    && seen.insert(&r.id)
                    && row.candidate == candidates.remove(&r.id)
                    && (!row.candidate || (r.users == 0 && !r.protected))
            })
            && candidates.is_empty()
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        zh: bool,
        revision: u64,
        close: &mut bool,
    ) -> Option<Value> {
        let text = |key| tr(zh, key);
        let mut recursive = self.recursive;
        let mut force = self.include_history;
        ui.horizontal_wrapped(|ui| {
            *close = ui.button(text("Cancel")).clicked();
            ui.strong(text("Purge preview"));
            ui.checkbox(&mut recursive, text("Recursive"));
            ui.checkbox(&mut force, text("Force · include history"));
        });
        if *close {
            return None;
        }
        if recursive != self.recursive || force != self.include_history {
            return Some(Self::request(revision, recursive, force));
        }
        ui.label(format!(
            "{} · {}    {} · {} B",
            text("Candidates"),
            self.candidates.len(),
            text("Reclaimable"),
            self.reclaimable_bytes
        ));
        ui.weak(text(
            "Shared data may stay on disk. External originals are never removed.",
        ));
        ui.separator();
        for row in &self.resources {
            row.draw(ui, zh);
        }
        ui.separator();
        if self.affected_history.is_empty() {
            ui.label(text("History unaffected"));
        } else {
            details(ui, zh, "Affected history", &self.affected_history);
        }
        if self.candidates.is_empty() {
            ui.weak(text("Nothing to purge"));
            return None;
        }
        if force {
            ui.checkbox(
                &mut self.confirm_history,
                text("I accept the loss of the listed undo and redo steps."),
            );
        }
        ui.colored_label(
            ui.visuals().warn_fg_color,
            text("Purging cannot be undone."),
        );
        if ui
            .add_enabled(
                !force || self.confirm_history,
                Button::new(text("Confirm purge")),
            )
            .clicked()
        {
            let mut request = json!({"op":PURGE,"revision":revision,"preview_id":self.preview_id});
            if force {
                request["confirm_history"] = json!(true);
            }
            return Some(request);
        }
        None
    }
}

impl Entry {
    fn draw(&self, ui: &mut Ui, zh: bool) {
        let r = &self.resource;
        let reason = |code: &String| {
            tr(
                zh,
                match code.as_str() {
                    "in_use" => "Currently used",
                    "protected" => "Protected",
                    "history" => "History",
                    "backup" => "Backup",
                    "dependency" => "Dependency",
                    "unused" => "Unused",
                    _ => return code.clone(),
                },
            )
        };
        let reasons = self
            .reasons
            .iter()
            .map(reason)
            .collect::<Vec<_>>()
            .join(", ");
        let title = format!(
            "{} · {}    {}    {} {}    {} B    {reasons}",
            tr(
                zh,
                if self.candidate {
                    "Candidate"
                } else {
                    "Skipped"
                }
            ),
            r.display_name(),
            r.kind_name(zh),
            tr(zh, "Users"),
            r.users,
            r.size_bytes
        );
        CollapsingHeader::new(title).id_salt(&r.id).show(ui, |ui| {
            ui.label(&r.id);
            r.details(ui, zh, &self.version);
            ui.weak(tr(
                zh,
                if r.in_source {
                    "In project source"
                } else {
                    "Retained resource"
                },
            ));
            details(ui, zh, "History", &self.history);
            details(ui, zh, "Backups", &self.backups);
            details(ui, zh, "Dependencies", &self.dependencies);
            details(
                ui,
                zh,
                "Recursive dependencies",
                &self.recursive_dependencies,
            );
        });
    }
}

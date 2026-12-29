//! A/B refers to immutable project resources. It never captures a controller
//! value, assumes that a save succeeded, or grants load permission.
use super::{Button, Intent, Target, Ui, Value, json, tr};

#[derive(Default)]
pub(super) struct Catalog {
    project: Value,
    revision: Option<u64>,
    devices: Value,
    presets: Value,
}

impl Catalog {
    pub(super) fn update(&mut self, page: &Value) {
        self.revision = page["revision"].as_u64();
        for (cached, key) in [
            (&mut self.project, "project_id"),
            (&mut self.devices, "devices"),
            (&mut self.presets, "presets"),
        ] {
            if *cached != page[key] {
                cached.clone_from(&page[key]);
            }
        }
    }

    pub(super) fn device(&self, target: &Target<'_>) -> Option<&Value> {
        let doc = target.doc;
        if doc.error.is_some()
            || self.revision != Some(doc.revision)
            || self.project != doc.project.as_ref()?.id
        {
            return None;
        }
        let device = target.device;
        self.devices.as_array()?.iter().find(|d| {
            d["instance_id"] == device.instance_id
                && d["format"] == device.format.key()
                && d["class_id"] == device.class_id
                && d["fingerprint"].as_str() == device.fingerprint.as_deref()
                && d["bypassed"] == device.bypassed
        })
    }

    pub(super) fn presets<'a>(&'a self, device: Option<&'a Value>) -> Presets<'a> {
        Presets {
            device,
            rows: &self.presets,
        }
    }
}

pub(super) struct Presets<'a> {
    device: Option<&'a Value>,
    rows: &'a Value,
}

impl Presets<'_> {
    fn compatible(&self) -> impl Iterator<Item = &Value> {
        self.rows
            .as_array()
            .into_iter()
            .flatten()
            .filter(move |row| {
                self.device.is_some_and(|d| {
                    row["id"]
                        .as_str()
                        .is_some_and(|id| id.starts_with("plugin_state:"))
                        && row["version"].is_string()
                        && row["plugin_id"].is_string()
                        && row["plugin_id"] == d["plugin_id"]
                        && row["state_version"].is_u64()
                        && (d["state_version"].is_null()
                            || d["state_version"] == row["state_version"])
                })
            })
    }

    fn current(&self) -> Option<&str> {
        self.device?["preset"].as_str()
    }

    pub(super) fn recall(&self, target: &Target<'_>, id: &str) -> Option<Intent> {
        if self.current() == Some(id) || !self.compatible().any(|p| p["id"] == id) {
            return None;
        }
        Some(Intent::Command(
            json!({"op":"edit_plugin_device","revision":target.doc.revision,
            "action":"preset","instance":target.device.instance_id,"preset":id}),
        ))
    }

    pub(super) fn compare(
        &self,
        ui: &mut Ui,
        slots: &mut [Option<String>; 2],
        target: &Target<'_>,
    ) -> Option<Intent> {
        let current = self
            .current()
            .filter(|id| self.compatible().any(|p| p["id"] == *id));
        for (slot, label) in slots.iter_mut().zip(["A", "B"]) {
            let stored = slot
                .as_deref()
                .and_then(|id| self.compatible().find(|p| p["id"] == id));
            let selected = stored.is_some() && slot.as_deref() == self.current();
            let hint = stored.map_or_else(
                || tr(target.zh, "Assign the saved state to this slot."),
                |p| p["version"].as_str().unwrap_or_default().to_owned(),
            );
            let clicked = ui
                .push_id((label, slot.as_deref()), |ui| {
                    ui.add_enabled(
                        stored.is_some() || current.is_some(),
                        Button::new(label).small().selected(selected),
                    )
                    .on_hover_text(hint)
                    .on_disabled_hover_text(tr(
                        target.zh,
                        "Save or choose a state in Presets first.",
                    ))
                    .clicked()
                })
                .inner;
            if clicked {
                if let Some(p) = stored {
                    return self.recall(target, p["id"].as_str()?);
                }
                *slot = current.map(str::to_owned);
            }
        }
        None
    }

    pub(super) fn draw(
        &self,
        ui: &mut Ui,
        slots: &mut [Option<String>; 2],
        target: &Target<'_>,
    ) -> Option<Intent> {
        let t = |s| tr(target.zh, s);
        let mut intent = None;
        ui.horizontal_wrapped(|ui| {
            if target.live()
                && target.row["can_save_state"] == true
                && ui.button(t("Save plug-in state")).clicked()
            {
                intent = Some(target.host("save_state"));
            }
            if slots.iter().any(Option::is_some) && ui.small_button(t("Clear A/B")).clicked() {
                *slots = Default::default();
            }
        });
        if self.device.is_none() {
            ui.weak(t("Waiting for device states…"));
            return intent;
        }
        let mut found = false;
        for p in self.compatible() {
            let Some(id) = p["id"].as_str() else { continue };
            let version = p["version"].as_str().unwrap_or_default();
            let label = version.get(..10).unwrap_or(version);
            let selected = self.current() == Some(id);
            found = true;
            ui.push_id(id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(selected, label)
                        .on_hover_text(version)
                        .clicked()
                    {
                        intent = self.recall(target, id);
                    }
                    for (slot, label) in slots.iter_mut().zip(["Set A", "Set B"]) {
                        if ui
                            .add(
                                Button::new(t(label))
                                    .small()
                                    .selected(slot.as_deref() == Some(id)),
                            )
                            .clicked()
                        {
                            *slot = Some(id.to_owned());
                        }
                    }
                    let protected = p["protected"] == true;
                    if ui
                        .small_button(t(if protected { "Unprotect" } else { "Protect" }))
                        .clicked()
                    {
                        intent = Some(Intent::Command(
                            json!({"op":"protect_resource","revision":target.doc.revision,
                            "id":id,"protected":!protected}),
                        ));
                    }
                    if let Some(bytes) = p["size_bytes"].as_u64() {
                        ui.weak(format!("{bytes} B"));
                    }
                });
            });
        }
        if !found {
            ui.weak(t("No saved states"));
        }
        intent
    }
}

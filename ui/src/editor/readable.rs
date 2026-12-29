//! Read the engine's last valid arrangement and the desktop's existing catalog.
use crate::{plugins::placement, theme::Theme, tr};
use egui::{Button, CollapsingHeader, Label, RichText, ScrollArea, Ui};
use std::{collections::HashMap, sync::Arc};
use velto_protocol::{
    Document, Project,
    plugins::{InstrumentPart, PluginCatalog, PluginDevice, plugin_device_names},
};

#[cfg(test)]
mod tests;

pub(super) enum Action {
    Jump(&'static str, String),
    Annotate(String),
}

#[derive(Default)]
pub(super) struct View {
    source: Option<References>,
    labels: Option<Labels>,
}

// These two pieces of metadata live only in valid source, outside Project.
struct References {
    file: String,
    project: String,
    states: HashMap<String, String>,
    names: HashMap<String, String>,
}

impl References {
    fn new(doc: &Document, project: &Project) -> Self {
        let states = doc
            .source
            .lines()
            .filter_map(|line| {
                // State fields are unquoted tokens. Never read the referenced resources.
                let line = line.split_once("//").map_or(line, |(code, _)| code);
                let mut fields = line.split_whitespace();
                if fields.next()? != "plugin_state" {
                    return None;
                }
                Some((fields.next()?.to_owned(), line.trim().to_owned()))
            })
            .collect();
        Self {
            file: doc.file.clone(),
            project: project.id.clone(),
            states,
            names: plugin_device_names(&doc.source),
        }
    }
}

struct Labels {
    catalog: Arc<PluginCatalog>,
    zh: bool,
    devices: HashMap<String, DeviceLabel>,
    parts: HashMap<String, usize>,
}

struct DeviceLabel {
    title: String,
    owner: String,
    warning: Option<&'static str>,
    saved: bool,
}

fn local_name<'a>(
    device: &PluginDevice,
    candidates: &[(Option<&str>, &'a str)],
    discovered: bool,
) -> Result<&'a str, &'static str> {
    if candidates.is_empty() {
        return Err(if discovered {
            "No local match"
        } else {
            "Catalog unavailable"
        });
    }
    let mut matches = candidates
        .iter()
        .filter(|(hash, _)| device.fingerprint.is_none() || device.fingerprint.as_deref() == *hash);
    let &(_, name) = matches.next().ok_or("Fingerprint mismatch")?;
    if name.is_empty() || matches.any(|(_, other)| *other != name) {
        return Err("No unique catalog name");
    }
    Ok(name)
}

impl Labels {
    fn new(
        project: &Project,
        catalog: Arc<PluginCatalog>,
        source: Option<&References>,
        zh: bool,
    ) -> Self {
        // Keep all builds of one class. The last catalog entry may have a different pin.
        let mut classes = HashMap::new();
        for module in catalog.modules.iter().filter(|m| m.error.is_none()) {
            for class in &module.classes {
                classes
                    .entry((module.format, class.cid.as_str()))
                    .or_insert_with(Vec::new)
                    .push((module.fingerprint.as_deref(), class.name.trim()));
            }
        }
        let mut devices = HashMap::new();
        let mut counts = HashMap::new();
        for (track, pos, _, device) in project.plugin_devices() {
            let candidates = classes
                .get(&(device.format, device.class_id.as_str()))
                .map_or(&[][..], Vec::as_slice);
            let local = local_name(device, candidates, catalog.discovered);
            let saved = source.and_then(|s| s.names.get(&device.instance_id));
            let title = local
                .ok()
                .or_else(|| saved.map(String::as_str))
                .map(str::to_owned)
                .unwrap_or_else(|| tr(zh, "Plug-in name unavailable"));
            *counts.entry(title.clone()).or_insert(0) += 1;
            devices.insert(
                device.instance_id.clone(),
                DeviceLabel {
                    title,
                    owner: format!("{} · {} {}", track.name, tr(zh, "Slot"), pos + 1),
                    warning: local.err(),
                    saved: saved.is_some(),
                },
            );
        }
        let mut seen = HashMap::new();
        for (_, _, _, device) in project.plugin_devices() {
            let title = &mut devices.get_mut(&device.instance_id).unwrap().title;
            if counts[title.as_str()] > 1 {
                let n = seen.entry(title.clone()).or_insert(0);
                *n += 1;
                title.push_str(&format!(" #{n}"));
            }
        }
        Self {
            catalog,
            zh,
            devices,
            parts: project
                .instrument_parts
                .iter()
                .enumerate()
                .map(|(i, part)| (part.track.clone(), i))
                .collect(),
        }
    }
}

impl View {
    pub(super) fn update(&mut self, doc: &Document) {
        self.labels = None;
        let Some(project) = doc
            .project
            .as_ref()
            .filter(|p| p.plugin_devices().next().is_some())
        else {
            self.source = None;
            return;
        };
        if doc.error.is_none() {
            self.source = Some(References::new(doc, project));
        } else if self
            .source
            .as_ref()
            .is_some_and(|s| s.file != doc.file || s.project != project.id)
        {
            self.source = None;
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        zh: bool,
        theme: &Theme,
        clean: bool,
    ) -> Option<Action> {
        let t = |key: &str| tr(zh, key);
        let Some(project) = &doc.project else {
            ui.weak(t("No valid project. Open Raw source to repair the text."));
            return None;
        };
        let catalog = placement::catalog(ui.ctx());
        if self
            .labels
            .as_ref()
            .is_none_or(|l| l.zh != zh || !Arc::ptr_eq(&l.catalog, &catalog))
        {
            self.labels = Some(Labels::new(project, catalog, self.source.as_ref(), zh));
        }
        let labels = self.labels.as_ref().unwrap();
        let mut rows = Rows {
            labels,
            source: self.source.as_ref(),
            theme,
            can_annotate: clean && !labels.catalog.busy && labels.catalog.error.is_none(),
            action: None,
        };
        ScrollArea::vertical()
            .id_salt(("readable-source", &project.id))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.heading(&project.title);
                    ui.weak(format!(
                        "{} BPM · {}/{} · {} {}",
                        project.tempo,
                        project.meter.0,
                        project.meter.1,
                        t("Bars"),
                        project.bars
                    ));
                });
                for (i, track) in project.tracks.iter().enumerate() {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("{} · {}", i + 1, track.name))
                            .on_hover_text(&track.id);
                        if ui.small_button(t("Track source")).clicked() {
                            rows.action = Some(Action::Jump("track", track.id.clone()));
                        }
                    });
                    if let Some(&index) = labels.parts.get(&track.id) {
                        rows.part(ui, &project.instrument_parts[index]);
                    }
                    for (pos, slot) in track.inserts.iter().enumerate() {
                        if let Some(device) = &slot.device {
                            rows.device(ui, pos, &slot.id, device);
                        }
                    }
                }
            });
        rows.action
    }
}

struct Rows<'a> {
    labels: &'a Labels,
    source: Option<&'a References>,
    theme: &'a Theme,
    can_annotate: bool,
    action: Option<Action>,
}

impl Rows<'_> {
    fn part(&mut self, ui: &mut Ui, part: &InstrumentPart) {
        let zh = self.labels.zh;
        let t = |key: &str| tr(zh, key);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} · {}", t("Shared instrument"), part.name));
            if let Some(owner) = self.labels.devices.get(&part.instance) {
                ui.strong(&owner.title).on_hover_text(&part.instance);
                ui.weak(&owner.owner);
            }
            ui.label(format!(
                "{} {} · {} {}",
                t("MIDI channel"),
                part.midi_channel,
                t("Stereo output"),
                part.output
            ));
            if ui.small_button(t("Part source")).clicked() {
                self.action = Some(Action::Jump("instrument_part", part.id.clone()));
            }
        });
        CollapsingHeader::new(t("Part details"))
            .id_salt(("part", &part.id))
            .show(ui, |ui| {
                field(ui, zh, "Part ID", &part.id);
                field(ui, zh, "Instance ID", &part.instance);
                if ui.small_button(t("Device source")).clicked() {
                    self.action = Some(Action::Jump("plugin_device", part.instance.clone()));
                }
            });
    }

    fn device(&mut self, ui: &mut Ui, pos: usize, slot: &str, device: &PluginDevice) {
        let zh = self.labels.zh;
        let t = |key: &str| tr(zh, key);
        let id = &device.instance_id;
        let label = &self.labels.devices[id];
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!("{} {}", t("Slot"), pos + 1));
            ui.strong(&label.title);
            ui.label(device.format.key().to_ascii_uppercase());
            if device.bypassed {
                ui.colored_label(self.theme.muted, t("Bypassed"));
            } else {
                ui.colored_label(self.theme.success, t("Enabled"));
            }
            if let Some(warning) = label.warning {
                if label.saved {
                    ui.weak(t("Saved name"));
                }
                ui.colored_label(self.theme.warning, t(warning));
            }
            if ui.small_button(t("Device source")).clicked() {
                self.action = Some(Action::Jump("plugin_device", id.clone()));
            }
        });
        CollapsingHeader::new(t("Technical details"))
            .id_salt(("device", id))
            .show(ui, |ui| {
                field(ui, zh, "Instance ID", id);
                field(ui, zh, "Slot ID", slot);
                field(ui, zh, "Class ID", &device.class_id);
                if let Some(hash) = &device.fingerprint {
                    field(ui, zh, "Fingerprint", hash);
                } else {
                    ui.weak(t("No fingerprint specified"));
                }
                if let Some(state) = self.source.and_then(|s| s.states.get(id)) {
                    let keys = [
                        "State plug-in ID",
                        "State version",
                        "Component",
                        "Controller",
                    ];
                    for (key, value) in keys.into_iter().zip(state.split_whitespace().skip(2)) {
                        field(ui, zh, key, value);
                    }
                    if ui.small_button(t("State source")).clicked() {
                        self.action = Some(Action::Jump("plugin_state", id.clone()));
                    }
                } else if self.source.is_some() {
                    ui.weak(t("No saved state"));
                } else {
                    ui.weak(t("State references unavailable"));
                }
                if !label.saved
                    && label.warning.is_none()
                    && self.labels.catalog.device_comment(device).is_some()
                    && ui
                        .add_enabled(self.can_annotate, Button::new(t("Add plug-in comment")))
                        .clicked()
                {
                    self.action = Some(Action::Annotate(id.clone()));
                }
            });
    }
}

fn field(ui: &mut Ui, zh: bool, key: &str, value: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.weak(tr(zh, key));
        if ui.small_button(tr(zh, "Copy value")).clicked() {
            ui.ctx().copy_text(value.to_owned());
        }
        ui.add(
            Label::new(RichText::new(value).monospace())
                .wrap()
                .selectable(true),
        );
    });
}

//! A local, revision-scoped draft. Only Apply changes the project's routing.
use crate::tr;
use egui::{Button, ComboBox, DragValue, Ui};
use serde_json::{Value, json};
use std::collections::HashMap;
use velto_protocol::{
    Project, Track,
    plugins::{PluginCatalog, PluginDevice, PluginFormat, ScanOutcome},
};

pub(super) use velto_protocol::plugins::InstrumentPart as Part;

/// Only VST2 declares adjacent pins in the catalog. Other formats report
/// their bus layout through the running host.
pub(crate) struct Declarations<'a>(HashMap<(&'a str, &'a str), (usize, usize)>);

impl<'a> Declarations<'a> {
    pub(crate) fn new(catalog: &'a PluginCatalog) -> Self {
        let mut buses = HashMap::new();
        for module in &catalog.modules {
            if module.format == PluginFormat::Vst2
                && module.error.is_none()
                && let Some(pin) = module.fingerprint.as_deref()
                && pin.len() == 64
                && pin.bytes().all(|b| b.is_ascii_hexdigit())
                && let Some(scan) = module.scan
                && scan.outcome == ScanOutcome::Success
                && let Some((inputs, outputs)) = scan.declared_io.and_then(|io| io.vst2_buses())
            {
                for class in &module.classes {
                    buses.insert(
                        (pin, class.cid.as_str()),
                        (inputs as usize, outputs as usize),
                    );
                }
            }
        }
        Self(buses)
    }

    pub(crate) fn get(&self, device: &PluginDevice) -> Option<(usize, usize)> {
        if device.format != PluginFormat::Vst2 {
            return None;
        }
        self.0
            .get(&(device.fingerprint.as_deref()?, device.class_id.as_str()))
            .copied()
    }
}

/// Small layouts fit inline. A larger layout uses one numeric selector,
/// initially on its last auxiliary bus. Editing the number never connects it.
#[derive(Clone, Copy, Debug, Hash)]
pub(crate) struct BusChoice {
    pub first: usize,
    pub last: usize,
}

impl BusChoice {
    pub(crate) fn auxiliary(count: usize) -> impl Iterator<Item = Self> {
        // Host counts include the main bus and are u32 on the wire.
        let last = u32::try_from(count).unwrap_or(0).saturating_sub(1) as usize;
        let grouped = last > 4;
        (1..=if grouped { 1 } else { last }).map(move |first| Self {
            first,
            last: if grouped { last } else { first },
        })
    }

    pub(crate) fn number(self, ui: &mut Ui, zh: bool) -> usize {
        if self.first == self.last {
            return self.first;
        }
        let key = ui.id().with(("bus-number", self));
        let mut bus = ui.data(|d| d.get_temp::<usize>(key)).unwrap_or(self.last);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, "Bus number"));
            ui.add(DragValue::new(&mut bus).range(self.first..=self.last));
            ui.weak(format!("/ {}", self.last));
        });
        ui.data_mut(|d| d.insert_temp(key, bus));
        bus
    }
}

pub(crate) fn inlet_address(track: &str, slot: &str, bus: usize) -> String {
    if bus == 1 {
        format!("{track}:{slot}")
    } else {
        format!("{track}:{slot}:{bus}")
    }
}

pub(super) fn summary(ui: &mut Ui, parts: &[Part], project: &Project, track: &Track, zh: bool) {
    for part in parts.iter().filter(|p| p.track == track.id) {
        let owner = parts
            .iter()
            .find(|p| p.instance == part.instance && p.output == 1)
            .and_then(|p| project.tracks.iter().find(|t| t.id == p.track));
        ui.strong(format!("{} · {}", tr(zh, "Shared instrument"), part.name))
            .on_hover_text(&part.id);
        let mut route = format!(
            "MIDI {} → OUT {} · {}",
            part.midi_channel, part.output, part.instance
        );
        if let Some(n) = part.mixer_insert {
            route.push_str(&format!(" · {} {n}", tr(zh, "Mixer insert note")));
        }
        ui.label(route);
        if let Some(owner) = owner {
            ui.weak(format!(
                "{} · {} ({})",
                tr(zh, "Device track"),
                owner.name,
                owner.id
            ));
        }
    }
}

fn append(
    draft: &mut Vec<Part>,
    saved: &[Part],
    instance: &str,
    track: &Track,
    rev: u64,
    preset: Option<&str>,
) {
    let id = (1..)
        .map(|n| format!("part_{rev}_{n}"))
        .find(|id| !saved.iter().chain(draft.iter()).any(|p| p.id == *id))
        .unwrap();
    // At most 15 channels are occupied when adding a part, even if its
    // neighbor uses a much higher output number.
    let midi_channel = (1..=16)
        .find(|n| !draft.iter().any(|p| p.midi_channel == *n))
        .unwrap();
    let output = (1..=draft.len() as u32 + 1)
        .find(|n| !draft.iter().any(|p| p.output == *n))
        .unwrap();
    draft.push(Part {
        id,
        instance: instance.into(),
        track: track.id.clone(),
        name: preset.unwrap_or(&track.name).to_owned(),
        midi_channel,
        output,
        mixer_insert: preset.map(|_| insert_note(output)),
    });
}

fn insert_note(output: u32) -> u16 {
    output.clamp(1, 500) as u16
}

fn problem(draft: &[Part], saved: &[Part], outputs: Option<u32>) -> Option<&'static str> {
    for (i, part) in draft.iter().enumerate() {
        if part.name.trim().is_empty() {
            return Some("Enter a name for each part.");
        }
        if part.output > outputs.unwrap_or(1)
            && !saved
                .iter()
                .any(|p| p.id == part.id && p.output == part.output)
        {
            return Some("Choose an available output before applying.");
        }
        if draft[..i]
            .iter()
            .any(|p| p.midi_channel == part.midi_channel || p.output == part.output)
        {
            return Some("Use a different MIDI channel and OUT for each part.");
        }
    }
    None
}

fn row(
    ui: &mut Ui,
    part: &mut Part,
    owner: &Track,
    targets: &[&Track],
    outputs: Option<u32>,
    zh: bool,
) -> bool {
    let t = |s| tr(zh, s);
    let main = part.track == owner.id;
    let mut remove = false;
    ui.separator();
    let label = |track: &Track| format!("{} · {}", track.name, track.id);
    if main {
        ui.strong(format!("{} · {}", t("Device track"), label(owner)));
    } else {
        let selected = targets
            .iter()
            .find(|t| t.id == part.track)
            .map(|t| label(t))
            .unwrap_or_else(|| part.track.clone());
        ComboBox::from_id_salt("target")
            .width(ui.available_width())
            .truncate()
            .selected_text(selected)
            .show_ui(ui, |ui| {
                for track in targets {
                    ui.selectable_value(&mut part.track, track.id.clone(), label(track));
                }
            });
    }
    ui.horizontal(|ui| {
        ui.label(t("Name")).on_hover_text(&part.id);
        ui.add(egui::TextEdit::singleline(&mut part.name).desired_width(ui.available_width()));
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("MIDI");
        ui.add(DragValue::new(&mut part.midi_channel).range(1..=16));
        ui.label("OUT");
        if main {
            ui.label("1");
        } else if let Some(last @ 2..) = outputs {
            ui.add(
                DragValue::new(&mut part.output)
                    .range(2..=last)
                    .clamp_existing_to_range(false),
            );
            if ui.small_button(format!("OUT {last}")).clicked() {
                part.output = last;
            }
        } else {
            ui.label(part.output.to_string());
        }
        if outputs.is_some_and(|last| part.output > last) {
            ui.colored_label(ui.visuals().warn_fg_color, t("Unavailable output"));
        }
    });
    ui.horizontal_wrapped(|ui| {
        let mut annotate = part.mixer_insert.is_some();
        if ui.checkbox(&mut annotate, t("Mixer insert note")).changed() {
            part.mixer_insert = annotate.then(|| insert_note(part.output));
        }
        if let Some(insert) = &mut part.mixer_insert {
            ui.add(DragValue::new(insert).range(1..=500));
        }
        if !main {
            remove = ui.small_button(t("Remove")).clicked();
        }
    });
    remove
}

fn fl_setup(ui: &mut Ui, zh: bool) {
    let t = |s| tr(zh, s);
    ui.collapsing(t("Manual FL Studio Multi setup"), |ui| {
        ui.label(t("Use FL Studio VSTi Multi x64 directly as VST2 or through an approved VST3 wrapper. Load each instrument in FL Studio and match its MIDI channel to the part."));
        ui.label(t("Route each instrument to a separate Mixer insert. Set its OUT to FL 1, FL 2, etc. to match OUT here. Avoid also sending it through the Master."));
        ui.weak(t("Mixer insert numbers are notes only. Velto does not configure FL Studio."));
    });
}

fn rows(
    ui: &mut Ui,
    draft: &mut Vec<Part>,
    owner: &Track,
    targets: &[&Track],
    key: egui::Id,
    outputs: Option<u32>,
    zh: bool,
) {
    let mut remove = None;
    for i in 0..draft.len() {
        let id = draft[i].id.clone();
        let old = draft[i].track.clone();
        if ui
            .push_id((key, id), |ui| {
                row(ui, &mut draft[i], owner, targets, outputs, zh)
            })
            .inner
        {
            remove = Some(i);
        }
        // Selecting an occupied target swaps the two assignments.
        if draft[i].track != old
            && let Some(j) = draft
                .iter()
                .position(|p| p.id != draft[i].id && p.track == draft[i].track)
        {
            draft[j].track = old;
        }
    }
    if let Some(i) = remove {
        draft.remove(i);
    }
}

fn apply(
    ui: &mut Ui,
    draft: &[Part],
    instance: &str,
    rev: u64,
    error: Option<&str>,
    zh: bool,
) -> (Option<Value>, bool) {
    if let Some(message) = error {
        ui.colored_label(ui.visuals().warn_fg_color, tr(zh, message));
    }
    ui.horizontal_wrapped(|ui| {
        let label = if draft.is_empty() { "Remove all parts" } else { "Apply parts" };
        let request = ui.add_enabled(error.is_none(), Button::new(tr(zh, label))).clicked().then(|| {
            json!({"op":"set_instrument_parts","revision":rev,"instance":instance,"parts":draft})
        });
        (request, ui.small_button(tr(zh, "Cancel")).clicked())
    }).inner
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn editor(
    ui: &mut Ui,
    parts: &[Part],
    project: &Project,
    owner: &Track,
    instance: &str,
    rev: u64,
    outputs: Option<u32>,
    zh: bool,
) -> Option<Value> {
    let t = |s| tr(zh, s);
    let mut request = None;
    ui.collapsing(t("Instrument parts"), |ui| {
        if parts
            .iter()
            .any(|p| p.track == owner.id && p.instance != instance)
        {
            ui.weak(t("This track already belongs to another instrument."));
            return;
        }
        let key = ui.id().with((&project.id, rev, instance));
        let saved: Vec<_> = parts
            .iter()
            .filter(|p| p.instance == instance)
            .cloned()
            .collect();
        let mut draft = ui
            .data_mut(|d| d.remove_temp::<Vec<Part>>(key))
            .unwrap_or_else(|| saved.clone());
        let targets: Vec<_> = project
            .tracks
            .iter()
            .filter(|track| {
                track.id != owner.id
                    && track.frozen_clips.is_empty()
                    && !track.clips.iter().any(|clip| clip.media.is_some())
                    && !parts
                        .iter()
                        .any(|p| p.track == track.id && p.instance != instance)
            })
            .collect();
        ui.weak(t(
            "OUT 1 stays on the device track. Applying creates sends for the other outputs.",
        ));
        let outputs = outputs.or_else(|| {
            let device = owner.inserts.first()?.device.as_ref()?;
            if device.instance_id != instance || device.format != PluginFormat::Vst2 {
                return None;
            }
            let catalog = super::placement::catalog(ui.ctx());
            let (_, count) = Declarations::new(&catalog).get(device)?;
            u32::try_from(count).ok()
        });
        if let Some(count) = outputs {
            ui.weak(format!("{} {count}", t("Available outputs")));
        } else {
            ui.weak(t(
                "Output layout unknown. Existing assignments are preserved.",
            ));
        }
        let capacity = outputs.unwrap_or(1).min(16) as usize;
        fl_setup(ui, zh);
        if draft.is_empty() {
            let ready = targets.len() >= 2 && capacity >= 3;
            if ui
                .add_enabled(
                    ready,
                    Button::new(t("FLEX · Sytrus · Harmor template")).wrap(),
                )
                .clicked()
            {
                let tracks = std::iter::once(owner).chain(targets.iter().copied());
                for (name, track) in ["FLEX", "Sytrus", "Harmor"].into_iter().zip(tracks) {
                    append(&mut draft, parts, instance, track, rev, Some(name));
                }
            }
            if targets.len() < 2 {
                ui.weak(t("The template needs three available tracks."));
            }
        }
        rows(ui, &mut draft, owner, &targets, key, outputs, zh);
        ui.horizontal_wrapped(|ui| {
            let next = if draft.is_empty() {
                Some(owner)
            } else {
                targets
                    .iter()
                    .copied()
                    .find(|t| !draft.iter().any(|p| p.track == t.id))
            };
            if ui
                .add_enabled(
                    draft.len() < capacity && next.is_some(),
                    Button::new(t("Add part")),
                )
                .clicked()
                && let Some(track) = next
            {
                append(&mut draft, parts, instance, track, rev, None);
            }
            if !draft.is_empty() && ui.small_button(t("Clear parts")).clicked() {
                draft.clear();
            }
        });
        if draft != saved {
            let error = problem(&draft, &saved, outputs);
            let (command, cancel) = ui
                .push_id(key, |ui| apply(ui, &draft, instance, rev, error, zh))
                .inner;
            request = command;
            if !cancel {
                ui.data_mut(|d| d.insert_temp(key, draft));
            }
        }
    });
    request
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_declarations_require_a_matching_successful_vst2_scan() {
        let hash = "a".repeat(64);
        let mut catalog: PluginCatalog = serde_json::from_value(json!({
            "busy":false,"discovered":true,"modules":[{
                "format":"vst2","id":"wide","path":"mock","source":"factory","fingerprint":hash,
                "classes":[{"cid":"01234567","name":"Wide","vendor":"Mock","role":"effect"}],
                "duplicates":[],"scan":{"outcome":"success","declared_io":{"inputs":64,"outputs":128}}
            }]
        }))
        .unwrap();
        let mut device = PluginDevice::new(
            PluginFormat::Vst2,
            "wide".into(),
            "01234567",
            Some(&hash),
            false,
        )
        .unwrap();
        let layout =
            |catalog: &PluginCatalog, device: &PluginDevice| Declarations::new(catalog).get(device);
        assert_eq!(layout(&catalog, &device), Some((32, 64)));
        for format in [PluginFormat::Vst3, PluginFormat::Clap] {
            device.format = format;
            assert_eq!(layout(&catalog, &device), None);
        }
        device.format = PluginFormat::Vst2;
        device.fingerprint = None;
        assert_eq!(layout(&catalog, &device), None);
        device.fingerprint = Some("b".repeat(64));
        assert_eq!(layout(&catalog, &device), None);
        device.fingerprint = Some(hash);
        catalog.modules[0].error = Some("Scan failed".into());
        assert_eq!(layout(&catalog, &device), None);
        catalog.modules[0].error = None;
        catalog.modules[0].scan.as_mut().unwrap().outcome = ScanOutcome::UnsupportedLayout;
        assert_eq!(layout(&catalog, &device), None);
    }

    #[test]
    fn sparse_output_drafts_keep_saved_assignments_and_bound_only_the_insert_note() {
        let mut part = Part {
            id: "return".into(),
            track: "aux".into(),
            instance: "wide".into(),
            name: "Return".into(),
            midi_channel: 2,
            output: 70_000,
            mixer_insert: Some(17),
        };
        let saved = [part.clone()];
        part.name = "Renamed".into();
        assert_eq!(problem(&[part.clone()], &saved, None), None);
        assert_eq!(problem(&[part.clone()], &saved, Some(32)), None);
        assert_eq!(insert_note(part.output), 500);
        assert_eq!(insert_note(64), 64);
        assert_eq!(insert_note(u32::MAX), 500);
        part.output = 64;
        assert!(problem(&[part.clone()], &saved, None).is_some());
        assert!(problem(&[part.clone()], &saved, Some(63)).is_some());
        assert_eq!(problem(&[part.clone()], &saved, Some(64)), None);
        assert_eq!(part.mixer_insert, Some(17));
    }
}

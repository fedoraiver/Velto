//! A local, revision-scoped draft. Only Apply changes the project's routing.
use crate::tr;
use egui::{Button, ComboBox, DragValue, Ui};
use serde_json::{Value, json};
use velto_protocol::{Project, Track};

pub(super) use velto_protocol::plugins::InstrumentPart as Part;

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
    let free = |field: fn(&Part) -> u8| {
        (1..=16)
            .find(|n| !draft.iter().any(|p| field(p) == *n))
            .unwrap()
    };
    let output = free(|p| p.output);
    draft.push(Part {
        id,
        instance: instance.into(),
        track: track.id.clone(),
        name: preset.unwrap_or(&track.name).to_owned(),
        midi_channel: free(|p| p.midi_channel),
        output,
        mixer_insert: preset.map(|_| output.into()),
    });
}

fn problem(draft: &[Part]) -> Option<&'static str> {
    for (i, part) in draft.iter().enumerate() {
        if part.name.trim().is_empty() {
            return Some("Enter a name for each part.");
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

fn row(ui: &mut Ui, part: &mut Part, owner: &Track, targets: &[&Track], zh: bool) -> bool {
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
        } else {
            let last = owner
                .inserts
                .first()
                .and_then(|slot| slot.device.as_ref())
                .map_or(16, |d| 1 + d.format.auxiliary_buses().1);
            ui.add(DragValue::new(&mut part.output).range(2..=last));
        }
    });
    ui.horizontal_wrapped(|ui| {
        let mut annotate = part.mixer_insert.is_some();
        if ui.checkbox(&mut annotate, t("Mixer insert note")).changed() {
            part.mixer_insert = annotate.then_some(part.output.into());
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
    zh: bool,
) {
    let mut remove = None;
    for i in 0..draft.len() {
        let id = draft[i].id.clone();
        let old = draft[i].track.clone();
        if ui
            .push_id((key, id), |ui| row(ui, &mut draft[i], owner, targets, zh))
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

fn apply(ui: &mut Ui, draft: &[Part], instance: &str, rev: u64, zh: bool) -> (Option<Value>, bool) {
    let error = problem(draft);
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

pub(crate) fn editor(
    ui: &mut Ui,
    parts: &[Part],
    project: &Project,
    owner: &Track,
    instance: &str,
    rev: u64,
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
        fl_setup(ui, zh);
        if draft.is_empty() {
            let ready = targets.len() >= 2;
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
            if !ready {
                ui.weak(t("The template needs three available tracks."));
            }
        }
        rows(ui, &mut draft, owner, &targets, key, zh);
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
                    draft.len() < 16 && next.is_some(),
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
            let (command, cancel) = ui
                .push_id(key, |ui| apply(ui, &draft, instance, rev, zh))
                .inner;
            request = command;
            if !cancel {
                ui.data_mut(|d| d.insert_temp(key, draft));
            }
        }
    });
    request
}

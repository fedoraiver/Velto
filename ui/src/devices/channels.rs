//! Channel edits stay in the device draft until the user applies it.
use crate::tr;
use egui::{Button, ComboBox, DragValue, Ui};
use velto_protocol::{
    Project,
    devices::{AudioSettings, BusOutput, MAX_BUS_OUTPUTS},
};

pub(super) fn route(
    ui: &mut Ui,
    zh: bool,
    label: &str,
    channels: &mut Vec<u16>,
    max: u16,
    automatic: bool,
) -> bool {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        for (mode, title) in [(0, "Automatic"), (1, "Mono"), (2, "Stereo")] {
            if mode == 0 && !automatic {
                continue;
            }
            if ui
                .add_enabled(
                    mode <= usize::from(max),
                    Button::selectable(channels.len() == mode, tr(zh, title)),
                )
                .clicked()
                && mode != channels.len()
            {
                let first = channels.first().copied().unwrap_or(1);
                channels.clear();
                if mode > 0 {
                    channels.push(first);
                }
                if mode == 2 {
                    channels.push(if first < max { first + 1 } else { first - 1 });
                }
            }
        }
        let stereo = channels.len() == 2;
        for (index, channel) in channels.iter_mut().enumerate() {
            if stereo {
                ui.label(if index == 0 { "L" } else { "R" });
            }
            if max == 0 {
                ui.weak(channel.to_string());
            } else if max > 64 {
                ui.add(
                    DragValue::new(channel)
                        .range(1..=max)
                        .clamp_existing_to_range(false),
                );
            } else {
                ComboBox::from_id_salt(("channel", index))
                    .width(48.)
                    .selected_text(channel.to_string())
                    .show_ui(ui, |ui| {
                        for n in 1..=max {
                            ui.selectable_value(channel, n, n.to_string());
                        }
                    });
            }
        }
    });
    max != 0 && channels.iter().all(|&n| (1..=max).contains(&n))
}

fn free_channels(settings: &AudioSettings, id: &str, max: u16) -> Vec<u16> {
    (1..=max)
        .filter(|n| {
            !settings.master_route(max).contains(n)
                && !settings.outputs_for(id).any(|bus| bus.channels.contains(n))
        })
        .take(2)
        .collect()
}

fn assignments(ui: &mut Ui, zh: bool, settings: &AudioSettings, project: &Project, max: u16) {
    if !(1..=16).contains(&max) {
        return;
    }
    let master = tr(zh, "Master");
    let mut ports = vec![Vec::new(); usize::from(max)];
    let routes = std::iter::once((master.as_str(), settings.master_route(max))).chain(
        settings
            .outputs_for(&project.id)
            .map(|bus| (bus.track.as_str(), bus.channels.as_slice())),
    );
    for (name, route) in routes {
        for (side, &channel) in route.iter().enumerate() {
            if let Some(port) = ports.get_mut(usize::from(channel.saturating_sub(1))) {
                let suffix = match (route.len(), side) {
                    (2, 0) => " L",
                    (2, 1) => " R",
                    _ => "",
                };
                port.push(format!("{name}{suffix}"));
            }
        }
    }
    ui.horizontal_wrapped(|ui| {
        for (index, names) in ports.iter().enumerate() {
            let n = index + 1;
            match names.as_slice() {
                [] => ui.weak(format!("{n} —")),
                [name] => ui.label(format!("{n} · {name}")),
                _ => ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("{n} · {}", names.join(" / ")),
                ),
            };
        }
    });
}

pub(super) fn buses(
    ui: &mut Ui,
    zh: bool,
    settings: &mut AudioSettings,
    project: Option<&Project>,
    max: u16,
) -> bool {
    let t = |key: &str| tr(zh, key);
    if settings.output.is_none() {
        if max > 2 {
            ui.weak(t("Choose a named output device to assign buses."));
        }
        return true;
    }
    if settings.bus_outputs.is_empty() && max == 0 {
        return true;
    }
    ui.strong(t("Physical bus outputs"));
    let mut valid = true;
    let mut remove = None;
    let current = project.map(|p| p.id.as_str());
    for (index, bus) in settings.bus_outputs.iter_mut().enumerate() {
        if Some(bus.project_id.as_str()) != current {
            continue;
        }
        let track = project.and_then(|p| p.tracks.iter().find(|track| track.id == bus.track));
        let name = track.map_or_else(|| t("Unavailable"), |track| track.name.clone());
        ui.push_id(("bus", &bus.track), |ui| {
            valid &= route(
                ui,
                zh,
                &format!("{name} · {}", bus.track),
                &mut bus.channels,
                max,
                false,
            );
            if ui.small_button(t("Remove")).clicked() {
                remove = Some(index);
            }
        });
    }
    if settings
        .bus_outputs
        .iter()
        .any(|bus| Some(bus.project_id.as_str()) != current)
    {
        ui.collapsing(t("Other projects"), |ui| {
            for (index, bus) in settings.bus_outputs.iter().enumerate() {
                if Some(bus.project_id.as_str()) != current {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!(
                            "{} · {} → {:?}",
                            bus.project_id, bus.track, bus.channels
                        ));
                        if ui.small_button(t("Remove")).clicked() {
                            remove = Some(index);
                        }
                    });
                }
            }
        });
    }
    if let Some(index) = remove {
        settings.bus_outputs.remove(index);
    }
    let Some(project) = project else {
        return valid;
    };
    if !project.id_persisted {
        ui.weak(t("Save the project ID before assigning buses."));
        return valid;
    }
    let free = free_channels(settings, &project.id, max);
    let count = settings.outputs_for(&project.id).count();
    if count < MAX_BUS_OUTPUTS && count < project.tracks.len() && !free.is_empty() {
        let mut add = None;
        ComboBox::from_id_salt("add_bus")
            .selected_text(t("Add bus output"))
            .show_ui(ui, |ui| {
                for track in &project.tracks {
                    if !settings
                        .outputs_for(&project.id)
                        .any(|bus| bus.track == track.id)
                        && ui
                            .selectable_label(false, format!("{} · {}", track.name, track.id))
                            .clicked()
                    {
                        add = Some(track.id.clone());
                    }
                }
            });
        if let Some(track) = add {
            settings.bus_outputs.push(BusOutput {
                project_id: project.id.clone(),
                track,
                channels: free,
            });
        }
    } else if max > 0 && free.is_empty() {
        ui.weak(t("No free output channels."));
    }
    if count > 0 {
        ui.weak(t("Post-fader sends leave the master mix unchanged."));
        assignments(ui, zh, settings, project, max);
    }
    valid
}

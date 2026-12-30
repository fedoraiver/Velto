//! The picker targets a slot. Its numbered menu acts on the current instance.
use super::*;
use crate::plugins::placement::{self, Target};
use velto_protocol::{
    Project,
    plugins::{PluginCatalog, PluginDevice, PluginRole},
    routing::{Insert, MAX_INSERTS, Tap},
};

#[cfg(test)]
mod tests;

const GAP: f32 = 2.;

pub(super) fn height(ui: &Ui, project: &Project) -> f32 {
    let rows = project
        .tracks
        .iter()
        .map(|t| t.inserts.len())
        .max()
        .unwrap_or(0)
        .min(3);
    let row = ui.spacing().interact_size.y;
    row + rows as f32 * (row + GAP)
}

struct Channel<'a> {
    doc: &'a Document,
    project: &'a Project,
    track: &'a Track,
    zh: bool,
}

pub(super) fn strip(
    ui: &mut Ui,
    doc: &Document,
    project: &Project,
    track: &Track,
    zh: bool,
    height: f32,
) -> Option<Value> {
    let channel = Channel {
        doc,
        project,
        track,
        zh,
    };
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
        ui.set_min_height(height);
        ui.spacing_mut().item_spacing = Vec2::splat(GAP);
        let mut command = None;
        if !track.inserts.is_empty() {
            let catalog = placement::catalog(ui.ctx());
            ScrollArea::vertical()
                .id_salt("effects")
                .min_scrolled_height(0.)
                .max_height(height - ui.spacing().interact_size.y - GAP)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (index, slot) in track.inserts.iter().enumerate() {
                        let response = ui.push_id(&slot.id, |ui| {
                            ui.horizontal(|ui| channel.row(ui, &catalog, index + 1, slot))
                                .inner
                        });
                        command = command.take().or(response.inner);
                    }
                });
        }
        if track.inserts.len() == MAX_INSERTS {
            ui.add(Label::new(tr(zh, "Inserts full")).truncate());
            command
        } else {
            command.or(placement::slot(ui, doc, track, Target::Effect(None), zh))
        }
    })
    .inner
}

impl Channel<'_> {
    fn row(
        &self,
        ui: &mut Ui,
        catalog: &PluginCatalog,
        number: usize,
        slot: &Insert,
    ) -> Option<Value> {
        let zh = self.zh;
        let Some(device) = &slot.device else {
            let label = format!("{number} · {}", tr(zh, "Reserved insert"));
            ui.add(Label::new(label).truncate()).on_hover_text(format!(
                "{} · {} {}",
                slot.id,
                slot.latency_frames,
                tr(zh, "frames")
            ));
            return None;
        };

        // A shared owner is authoritative even when its module is offline.
        let shared = placement::shared(self.project, &device.instance_id);
        let role = role(catalog, device);
        if shared
            || role == PluginRole::Instrument
            || (number == 1
                && mixer::managed(ui.ctx(), self.doc).instrument(&self.track.id, &slot.id))
        {
            let kind = if shared {
                "Shared instrument"
            } else {
                "Instrument"
            };
            let label = format!("{number} · {}", tr(zh, kind));
            self.device_label(
                ui,
                device,
                &label,
                format!("{label} · {}", device.instance_id),
            );
            return None;
        }

        let key = ui.make_persistent_id((
            "effect",
            &self.project.id,
            self.doc.revision,
            &device.instance_id,
        ));
        let unknown = number == 1
            && role == PluginRole::Unknown
            && !ui.data(|d| d.get_temp::<bool>(key)).unwrap_or_default();
        let label = RichText::new(if unknown {
            format!("{number}?")
        } else {
            format!("{number}…")
        });
        let label = if device.bypassed {
            label.strikethrough()
        } else {
            label
        };
        let hint = if unknown {
            "Unknown plug-in type"
        } else if device.bypassed {
            "Bypassed"
        } else {
            "Effect options"
        };
        let button = ui
            .add(Button::new(label).selected(device.bypassed))
            .on_hover_text(tr(zh, hint));
        let mut command = None;
        if !button.enabled() {
            Popup::close_id(ui.ctx(), key);
        } else {
            let confirm = key.with("remove");
            if button.clicked() {
                ui.data_mut(|d| d.remove::<bool>(confirm));
            }
            Popup::menu(&button)
                .id(key)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_width(210.);
                    ui.strong(format!(
                        "{} · {number} · {}",
                        self.track.name, device.instance_id
                    ));
                    if unknown {
                        ui.label(tr(zh, "The first insert may be an instrument."));
                        if ui.button(tr(zh, "Treat as effect")).clicked() {
                            ui.data_mut(|d| d.insert_temp(key, true));
                            ui.close();
                        }
                    } else {
                        command = self.actions(ui, slot, device, confirm);
                    }
                });
        }
        if unknown {
            self.device_label(
                ui,
                device,
                &device.instance_id,
                tr(zh, "The first insert may be an instrument."),
            );
            None
        } else {
            command.or(placement::slot(
                ui,
                self.doc,
                self.track,
                Target::Effect(Some(&slot.id)),
                zh,
            ))
        }
    }

    fn device_label(&self, ui: &mut Ui, device: &PluginDevice, label: &str, hint: String) {
        let response = ui
            .add(
                Label::new(label)
                    .truncate()
                    .selectable(false)
                    .sense(Sense::click()),
            )
            .on_hover_text(hint);
        placement::open_editor(&response, self.doc, self.track, &device.instance_id);
    }

    fn actions(
        &self,
        ui: &mut Ui,
        slot: &Insert,
        device: &PluginDevice,
        confirm: Id,
    ) -> Option<Value> {
        let zh = self.zh;
        if ui.data(|d| d.get_temp::<bool>(confirm)).unwrap_or_default() {
            ui.label(tr(zh, "Remove this effect and its insert?"));
            if ui.button(tr(zh, "Cancel")).clicked() {
                ui.close();
            }
            if ui.button(tr(zh, "Remove effect")).clicked() {
                ui.close();
                return Some(
                    json!({"op":"edit_plugin_device","revision":self.doc.revision,
                    "instance":device.instance_id,"action":"delete"}),
                );
            }
        } else {
            let mut bypass = device.bypassed;
            if ui.toggle_value(&mut bypass, tr(zh, "Bypass")).changed() {
                ui.close();
                return Some(
                    json!({"op":"edit_plugin_device","revision":self.doc.revision,
                    "instance":device.instance_id,"action":"bypass","bypassed":bypass}),
                );
            }
            if connected(self.project, self.track, slot) {
                ui.weak(tr(
                    zh,
                    "Disconnect sidechains and auxiliary sends in Mixer before removal.",
                ));
            } else if ui.button(tr(zh, "Remove effect…")).clicked() {
                ui.data_mut(|d| d.insert_temp(confirm, true));
            }
        }
        None
    }
}

fn role(catalog: &PluginCatalog, device: &PluginDevice) -> PluginRole {
    // Do not infer an instrument from the display name or a different build.
    let Some(hash) = &device.fingerprint else {
        return PluginRole::Unknown;
    };
    catalog
        .modules
        .iter()
        .filter(|m| {
            m.format == device.format && m.fingerprint.as_ref() == Some(hash) && m.error.is_none()
        })
        .flat_map(|m| &m.classes)
        .find(|class| class.cid == device.class_id)
        .map_or(PluginRole::Unknown, |class| class.role)
}

fn connected(project: &Project, track: &Track, slot: &Insert) -> bool {
    let inlet = format!("{}:{}", track.id, slot.id);
    project
        .tracks
        .iter()
        .flat_map(|t| &t.sends)
        .any(|s| s.targets(&inlet))
        || track
            .sends
            .iter()
            .any(|s| matches!(&s.tap, Tap::Output { insert, .. } if insert == &slot.id))
}

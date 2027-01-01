//! A wrapper owns its temporary comparison slots. Only toolbar choices are saved.
mod automation;
mod presets;
#[cfg(test)]
mod tests;

use super::{Intent, Mode};
use crate::{plugins, tr};
use egui::{Button, Id, ScrollArea, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use velto_protocol::{Document, plugins::PluginDevice};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Tool {
    Bypass,
    Presets,
    Compare,
    Reload,
    Routing,
    Performance,
}

impl Tool {
    const ALL: [Self; 6] = [
        Self::Bypass,
        Self::Presets,
        Self::Compare,
        Self::Reload,
        Self::Routing,
        Self::Performance,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Bypass => "Bypass",
            Self::Presets => "Presets",
            Self::Compare => "A/B",
            Self::Reload => "Reload",
            Self::Routing => "MIDI / I/O",
            Self::Performance => "CPU and latency",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Preferences {
    tools: Vec<Tool>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            tools: Tool::ALL.to_vec(),
        }
    }
}

impl Preferences {
    fn customize(&mut self, ui: &mut Ui, zh: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr(zh, "Toolbar"));
            if ui.small_button(tr(zh, "Reset toolbar")).clicked() {
                *self = Self::default();
            }
        });
        let mut order = Tool::ALL;
        order.sort_by_key(|tool| {
            self.tools
                .iter()
                .position(|t| t == tool)
                .unwrap_or(usize::MAX)
        });
        for tool in order {
            ui.horizontal_wrapped(|ui| {
                let position = self.tools.iter().position(|t| *t == tool);
                let mut shown = position.is_some();
                if ui.checkbox(&mut shown, tr(zh, tool.label())).changed() {
                    self.tools.retain(|t| *t != tool);
                    if shown {
                        self.tools.push(tool);
                    }
                } else if let Some(i) = position {
                    ui.weak(format!("#{}", i + 1));
                    for (delta, label) in [(-1, "Earlier"), (1, "Later")] {
                        let next = i
                            .checked_add_signed(delta)
                            .filter(|j| *j < self.tools.len());
                        if ui
                            .add_enabled(next.is_some(), Button::new(tr(zh, label)).small())
                            .clicked()
                            && let Some(j) = next
                        {
                            self.tools.swap(i, j);
                        }
                    }
                }
            });
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Drawer {
    Customize,
    Presets,
    Reload,
    Routing,
}

#[derive(Default)]
pub(crate) struct Controls {
    scope: Option<Id>,
    drawer: Option<Drawer>,
    catalog: presets::Catalog,
    slots: [Option<String>; 2],
}

struct Target<'a> {
    doc: &'a Document,
    device: &'a PluginDevice,
    group: &'a Value,
    row: &'a Value,
    zh: bool,
}

impl Target<'_> {
    fn generation(&self) -> Option<u64> {
        self.group["generation"].as_u64()
    }

    fn live(&self) -> bool {
        self.generation().is_some() && self.row["instance"] == self.device.instance_id
    }

    fn editor(&self) -> bool {
        self.live() && self.row["editor_supported"] == true && !self.device.bypassed
    }

    fn host(&self, action: &str) -> Intent {
        Intent::Command(
            json!({"op":"control_plugin_host","revision":self.doc.revision,
            "instance":self.device.instance_id,"generation":self.generation(),"action":action}),
        )
    }

    fn reload(&self, ui: &mut Ui, device: Option<&Value>) -> Option<Intent> {
        let t = |s| tr(self.zh, s);
        let failed = self.generation().is_some()
            && self.group["instances"].as_array().is_some_and(|ids| {
                ids.iter()
                    .any(|id| id.as_str() == Some(self.device.instance_id.as_str()))
            });
        if failed && let Some(cause) = self.group["error"].as_str() {
            ui.colored_label(ui.visuals().warn_fg_color, t(cause));
        }
        if failed
            && ui
                .add_enabled(
                    self.group["restartable"] == true && !self.device.bypassed,
                    Button::new(t("Restart group…")),
                )
                .on_disabled_hover_text(t("No verified checkpoint"))
                .clicked()
        {
            return Some(self.host("restart"));
        }
        if self.live() || failed {
            ui.weak(t(
                "Save changes before stopping the group. Start the plug-in again to reload it.",
            ));
            if ui
                .button(t("Stop group"))
                .on_hover_text(t("Stop all instances in this host group."))
                .clicked()
            {
                return Some(self.host("stop"));
            }
        } else {
            let ready = self.generation().is_none()
                && !self.device.bypassed
                && self.device.fingerprint.is_some()
                && device.is_some_and(|d| d["status"] == "unauthorized");
            if ui
                .add_enabled(ready, Button::new(t("Start chain…")))
                .on_disabled_hover_text(t("Enable the device and wait for an available host."))
                .clicked()
            {
                return Some(Intent::Command(
                    json!({"op":"control_plugin_host","revision":self.doc.revision,
                    "instance":self.device.instance_id,"action":"start","isolated":false}),
                ));
            }
        }
        None
    }

    fn routing(&self, ui: &mut Ui) -> Option<Intent> {
        let project = self.doc.project.as_ref()?;
        let id = &self.device.instance_id;
        let (track, position, _, _) = project
            .plugin_devices()
            .find(|(_, _, _, d)| d.instance_id == *id)?;
        let t = |s| tr(self.zh, s);
        ui.label(format!(
            "{} · {} ({})",
            t("Device track"),
            track.name,
            track.id
        ));
        if let Some((inputs, outputs)) = self.row["audio_inputs"]
            .as_u64()
            .zip(self.row["audio_outputs"].as_u64())
        {
            ui.label(format!(
                "{}  {inputs} / {outputs}",
                t("Stereo inputs / outputs")
            ));
        }
        for source in self.row["signal"]["sources"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let (Some(track), Some(channel), Some(pair)) = (
                source["track"].as_str(),
                source["midi_channel"].as_u64(),
                source["output_pair"].as_u64(),
            ) {
                ui.label(format!("{track} · MIDI {channel} → OUT {pair}"));
            }
        }
        if position == 0
            && self.device.format.supports_instrument_parts()
            && self.row["instrument"] != false
        {
            return plugins::parts::editor(
                ui,
                &project.instrument_parts,
                project,
                track,
                id,
                self.doc.revision,
                self.row["audio_outputs"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok()),
                self.zh,
            )
            .map(Intent::Command);
        }
        None
    }

    fn performance(&self, ui: &mut Ui) {
        let t = |s| tr(self.zh, s);
        let frames = |v: &Value| {
            v.as_u64()
                .map_or_else(|| t("Unknown"), |n| format!("{n} {}", t("frames")))
        };
        // The host exposes no CPU meter. Misses and late frames are not CPU usage.
        ui.small(format!(
            "CPU {}  ·  {} {}",
            t("Unknown"),
            t("Latency"),
            frames(&self.row["latency_frames"])
        ))
        .on_hover_text(format!(
            "{} {}\n{} {}",
            t("Group latency"),
            frames(&self.group["latency_frames"]),
            t("Pipeline latency"),
            frames(&self.group["pipeline_frames"])
        ));
    }
}

fn toggle(ui: &mut Ui, drawer: &mut Option<Drawer>, item: Drawer, label: &str) {
    let active = *drawer == Some(item);
    if ui
        .add(Button::new(label).small().selected(active))
        .clicked()
    {
        *drawer = (!active).then_some(item);
    }
}

impl Controls {
    pub(crate) fn devices(&mut self, page: &Value) {
        self.catalog.update(page);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Preferences,
        doc: &Document,
        instance: &str,
        group: &Value,
        row: &Value,
        zh: bool,
        mode: Mode,
        scale: f32,
        failure: Option<&str>,
        parameters: &mut plugins::parameters::Editor,
    ) -> Option<Intent> {
        let placed = doc
            .project
            .as_ref()
            .filter(|_| doc.error.is_none())
            .and_then(|project| {
                project
                    .plugin_devices()
                    .find(|(_, _, _, d)| d.instance_id == instance)
                    .map(|(_, _, _, device)| (project, device))
            });
        let Some((project, device)) = placed else {
            self.scope = None;
            self.slots = Default::default();
            ui.weak(tr(zh, "Unavailable"));
            return None;
        };
        let row = if row["instance"] == instance
            && group["generation"].is_u64()
            && row["class_id"]
                .as_str()
                .is_none_or(|id| id == device.class_id)
            && row["format"]
                .as_str()
                .is_none_or(|format| format == device.format.key())
            && row["fingerprint"]
                .as_str()
                .is_none_or(|pin| Some(pin) == device.fingerprint.as_deref())
        {
            row
        } else {
            &Value::Null
        };
        let target = Target {
            doc,
            device,
            group,
            row,
            zh,
        };
        let scope = Id::new((
            &doc.file,
            &project.id,
            instance,
            device.format,
            &device.class_id,
            &device.fingerprint,
            target.generation(),
        ));
        if self.scope.replace(scope) != Some(scope) {
            self.drawer = None;
            self.slots = Default::default();
        }
        ui.push_id(scope, |ui| {
            let mut intent = ui
                .push_id(doc.revision, |ui| self.toolbar(ui, prefs, &target, mode))
                .inner;
            // The caller measures the native slot immediately after this scope.
            // A click must select the body before the browser consumes any space.
            let body = match intent {
                Some(Intent::Mode(next)) => next,
                _ => mode,
            };
            if let Some(message) = failure.filter(|_| body != Mode::Native) {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    tr(zh, "The editor needs a separate window."),
                )
                .on_hover_text(tr(zh, message));
            } else if row["editor_supported"] == false {
                ui.weak(tr(zh, "No native editor. Use the parameter controls."));
            }
            if body == Mode::Parameters {
                super::parameter_zoom(ui, scale);
                let generation = target.generation().filter(|_| target.live());
                let edit =
                    parameters.browser(ui, doc, device, generation, zh, |ui, address, value| {
                        automation::button(ui, doc, address, value, zh)
                    });
                intent = intent.or_else(|| edit.map(Intent::Command));
            }
            intent
        })
        .inner
    }

    fn toolbar(
        &mut self,
        ui: &mut Ui,
        prefs: &mut Preferences,
        target: &Target<'_>,
        mode: Mode,
    ) -> Option<Intent> {
        let t = |s| tr(target.zh, s);
        let device = self.catalog.device(target);
        let presets = self.catalog.presets(device);
        let mut intent = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.spacing_mut().button_padding = egui::vec2(4., 2.);
            for (view, label) in [
                (Mode::Native, "Native"),
                (Mode::External, "External"),
                (Mode::Parameters, "Parameters"),
            ] {
                let button = Button::new(t(label)).small().selected(mode == view);
                if ui
                    .add_enabled(view == Mode::Parameters || target.editor(), button)
                    .on_disabled_hover_text(t("Requires a running host with a supported editor."))
                    .clicked()
                    && view != mode
                {
                    intent = Some(Intent::Mode(view));
                    self.drawer = None;
                }
            }
            ui.separator();
            for &tool in &prefs.tools {
                let label = t(tool.label());
                match tool {
                    Tool::Bypass => {
                        let bypass = target.device.bypassed;
                        if ui
                            .add(Button::new(label).small().selected(bypass))
                            .clicked()
                        {
                            intent = Some(Intent::Command(json!({
                                "op":"edit_plugin_device", "action":"bypass",
                                "revision":target.doc.revision,
                                "instance":target.device.instance_id, "bypassed":!bypass
                            })));
                        }
                    }
                    Tool::Presets => toggle(ui, &mut self.drawer, Drawer::Presets, &label),
                    Tool::Compare => {
                        if let Some(edit) = presets.compare(ui, &mut self.slots, target) {
                            intent = Some(edit);
                        }
                    }
                    Tool::Reload => toggle(ui, &mut self.drawer, Drawer::Reload, &label),
                    Tool::Routing => toggle(ui, &mut self.drawer, Drawer::Routing, &label),
                    Tool::Performance => target.performance(ui),
                }
            }
            toggle(ui, &mut self.drawer, Drawer::Customize, &t("Toolbar"));
        });
        // Keep expanded controls above the native child window, even in a narrow dock.
        if let Some(drawer) = self.drawer {
            let action = ScrollArea::vertical()
                .id_salt(("wrapper-tools", drawer))
                .max_height((ui.available_height() * 0.55).min(280.))
                .show(ui, |ui| match drawer {
                    Drawer::Customize => {
                        prefs.customize(ui, target.zh);
                        None
                    }
                    Drawer::Presets => presets.draw(ui, &mut self.slots, target),
                    Drawer::Reload => target.reload(ui, device),
                    Drawer::Routing => target.routing(ui),
                })
                .inner;
            intent = intent.or(action);
        }
        intent
    }
}

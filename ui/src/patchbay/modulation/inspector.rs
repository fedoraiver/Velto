use super::*;

fn number(ui: &mut Ui, label: String, v: &mut f32, min: f32, max: f32, unit: &str) {
    ui.label(label);
    let speed = if max > 100. {
        1.
    } else if max > 2. {
        0.05
    } else {
        0.005
    };
    if let Some(value) = widgets::number(
        ui,
        f64::from(*v),
        f64::from(min)..=f64::from(max),
        speed,
        3,
        unit,
    ) {
        *v = value as f32;
    }
}

fn source_controls(ui: &mut Ui, p: &Project, source: &mut Source, zh: bool) {
    match source {
        Source::Lfo {
            waveform,
            rate_hz,
            phase,
            amplitude,
        } => {
            let waves = [
                (Waveform::Sine, "Sine"),
                (Waveform::Triangle, "Triangle"),
                (Waveform::Saw, "Saw"),
                (Waveform::Square, "Square"),
            ];
            let name = waves.iter().find(|(wave, _)| *wave == *waveform).unwrap().1;
            widgets::dropdown(
                ui,
                ComboBox::from_id_salt("wave")
                    .width(82.)
                    .selected_text(tr(zh, name)),
                |ui| {
                    for (wave, label) in waves {
                        ui.selectable_value(waveform, wave, tr(zh, label));
                    }
                },
            );
            number(
                ui,
                tr(zh, "Rate"),
                rate_hz,
                Input::Rate.range().0,
                Input::Rate.range().1,
                " Hz",
            );
            number(ui, tr(zh, "Amplitude"), amplitude, 0., 1., "");
            number(ui, tr(zh, "Phase"), phase, 0., 1., "");
        }
        Source::Envelope {
            track,
            tap,
            attack_ms,
            release_ms,
            sensitivity,
        } => {
            let name = p
                .tracks
                .iter()
                .find(|t| t.id == *track)
                .map_or_else(|| track.clone(), |t| t.name.clone());
            widgets::dropdown(
                ui,
                ComboBox::from_id_salt("detector")
                    .width(110.)
                    .selected_text(name),
                |ui| {
                    for t in &p.tracks {
                        ui.selectable_value(track, t.id.clone(), format!("{} · {}", t.name, t.id));
                    }
                },
            );
            let label = if *tap == Tap::Pre {
                "Pre-fader"
            } else {
                "Post-fader"
            };
            if ui.small_button(tr(zh, label)).clicked() {
                *tap = if *tap == Tap::Pre {
                    Tap::Post
                } else {
                    Tap::Pre
                };
            }
            number(ui, tr(zh, "Attack time"), attack_ms, 0., 5000., " ms");
            number(ui, tr(zh, "Release time"), release_ms, 0., 5000., " ms");
            number(
                ui,
                tr(zh, "Sensitivity"),
                sensitivity,
                0.,
                Input::Sensitivity.range().1,
                "×",
            );
        }
    }
}

impl Editor {
    pub fn tools(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        let mut patch = project.modulation.clone();
        let writable = ui.is_enabled()
            && doc.error.is_none()
            && ui.ctx().memory(|m| m.top_modal_layer().is_none());
        ui.add_enabled_ui(writable, |ui| {
            ui.push_id(
                ("modulation-tools", &doc.file, &project.id, doc.revision),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_enabled_ui(patch.nodes.len() < MAX_NODES, |ui| {
                            for (prefix, label) in
                                [("lfo", "+ LFO"), ("env", "+ Envelope follower")]
                            {
                                if !ui.small_button(tr(zh, label)).clicked() {
                                    continue;
                                }
                                let id = self.fresh(&patch, prefix);
                                let source = if prefix == "lfo" {
                                    Source::Lfo {
                                        waveform: Waveform::Sine,
                                        rate_hz: 1.,
                                        phase: 0.,
                                        amplitude: 0.5,
                                    }
                                } else {
                                    let Some(detector) = project
                                        .tracks
                                        .iter()
                                        .find(|t| status.track.as_ref() == Some(&t.id))
                                        .or_else(|| project.tracks.first())
                                    else {
                                        continue;
                                    };
                                    Source::Envelope {
                                        track: detector.id.clone(),
                                        tap: Tap::Pre,
                                        attack_ms: 5.,
                                        release_ms: 180.,
                                        sensitivity: 1.,
                                    }
                                };
                                patch.nodes.push(Node {
                                    id: id.clone(),
                                    source,
                                });
                                self.focus = Some(id.clone());
                                self.selected = Some(Selection::Node(id));
                            }
                        });
                        ui.separator();
                        self.controls(ui, project, &mut patch, zh);
                    });
                },
            );
        });
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, tr(zh, error));
        }
        if !writable || ui.input(widgets::pointer_cancelled) {
            return None;
        }
        self.submit(doc, &patch)
    }

    fn controls(&mut self, ui: &mut Ui, project: &Project, patch: &mut Modulation, zh: bool) {
        match self.selected.clone() {
            Some(Selection::Node(id)) => {
                let Some(node) = patch.nodes.iter_mut().find(|n| n.id == id) else {
                    return;
                };
                ui.label(&id);
                ui.push_id(&id, |ui| source_controls(ui, project, &mut node.source, zh));
                if ui
                    .small_button(tr(zh, "Remove modulator"))
                    .on_hover_text(tr(zh, "Remove this source and its cables"))
                    .clicked()
                {
                    let prefix = format!("modulator:{id}:");
                    patch
                        .connections
                        .retain(|c| c.source != id && !c.target.starts_with(&prefix));
                    patch.nodes.retain(|n| n.id != id);
                    self.selected = None;
                }
            }
            Some(Selection::Cable(id)) => {
                let Some(link) = patch.connections.iter_mut().find(|c| c.id == id) else {
                    return;
                };
                let limit = link.depth_limit();
                let suffix = match link.unit() {
                    "normalized" => "",
                    "x" => "×",
                    "Hz" => " Hz",
                    _ => " dB",
                };
                ui.label(format!("{} → {}", link.source, link.target))
                    .on_hover_text(&id);
                ui.push_id(&id, |ui| {
                    number(ui, tr(zh, "Depth"), &mut link.depth, 0., limit, suffix)
                });
                ui.checkbox(&mut link.inverted, tr(zh, "Invert polarity"));
                ui.checkbox(&mut link.bypass, tr(zh, "Bypass"));
                if ui.small_button(tr(zh, "Disconnect")).clicked() {
                    patch.connections.retain(|c| c.id != id);
                    self.selected = None;
                }
            }
            None => {
                ui.weak(tr(
                    zh,
                    "Drag an output to a parameter. Select a cable to edit depth.",
                ));
            }
        }
    }
}

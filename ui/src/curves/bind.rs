use super::*;

mod mpe;

pub(super) fn unused(c: &Curves, prefix: &str) -> String {
    (1..)
        .map(|n| format!("{prefix}{n}"))
        .find(|id| {
            c.source(id).is_none()
                && !c
                    .instances
                    .iter()
                    .any(|i| i.id == *id || i.transform.id == *id)
        })
        .unwrap()
}

#[derive(Default)]
pub(super) struct Binding {
    revision: Option<u64>,
    editing: Option<String>,
    track: String,
    kind: usize,
    channel: u8,
    controller: u8,
    mock: String,
    clip_address: String,
    plugin_instance: String,
    plugin_format: velto_protocol::plugins::PluginFormat,
    param_id: u32,
    target: String,
    source: String,
    start: f64,
    length: f64,
    from: f64,
    to: f64,
}

impl Binding {
    pub(super) fn load(
        &mut self,
        doc: &Document,
        status: &Status,
        instance: Option<&CurveInstance>,
    ) {
        let project = doc.project.as_ref().unwrap();
        let track = project
            .tracks
            .iter()
            .find(|t| Some(&t.id) == status.track.as_ref())
            .or_else(|| project.tracks.first());
        let clip = track.and_then(|t| t.clips.iter().find(|c| Some(&c.id) == status.clip.as_ref()));
        *self = Self {
            revision: Some(doc.revision),
            track: track.map_or(String::new(), |t| t.id.clone()),
            channel: 1,
            controller: 1,
            mock: "mix".into(),
            start: clip.map_or(0., |c| c.start),
            length: clip.map_or(project.beats(), |c| c.length),
            ..Default::default()
        };
        if let Some(i) = instance {
            self.editing = Some(i.id.clone());
            self.target = i.target.clone();
            self.source = i.source.clone();
            self.start = i.start;
            self.length = i.length;
            self.from = i.transform.from;
            self.to = i.transform.to;
            let t = project.curve_target(&i.target).unwrap();
            self.track = t.track().into();
            self.kind = match t {
                Target::Parameter { parameter, .. } => usize::from(parameter.key() == "pan"),
                Target::Velocity { .. } => 2,
                Target::Cc {
                    channel,
                    controller,
                    ..
                } => {
                    self.channel = channel;
                    self.controller = controller;
                    3
                }
                Target::PitchBend { channel, .. } => {
                    self.channel = channel;
                    4
                }
                Target::ChannelPressure { channel, .. } => {
                    self.channel = channel;
                    5
                }
                Target::Clip { .. } => {
                    self.clip_address = i.target.clone();
                    7
                }
                Target::Mock { parameter, .. } => {
                    self.mock = parameter.into();
                    6
                }
                Target::Plugin {
                    format,
                    instance,
                    param_id,
                    ..
                } => {
                    self.plugin_instance = instance.into();
                    self.plugin_format = format;
                    self.param_id = param_id;
                    8
                }
            };
        }
    }

    fn address(&self) -> String {
        let t = &self.track;
        let ch = self.channel;
        match self.kind {
            0 => format!("track:{t}:gain"),
            1 => format!("track:{t}:pan"),
            2 => format!("track:{t}:velocity"),
            3 => format!("midi:{t}:{ch}:cc:{}", self.controller),
            4 => format!("midi:{t}:{ch}:pitch_bend"),
            5 => format!("midi:{t}:{ch}:channel_pressure"),
            7 => self.clip_address.clone(),
            8 => format!(
                "plugin:{}:{}_{}",
                self.plugin_instance,
                self.plugin_format.key(),
                self.param_id
            ),
            _ => format!("mock:{t}:{}", self.mock),
        }
    }

    fn changes(&self, c: &Curves) -> (String, Vec<CurveChange>) {
        let mut changes = Vec::new();
        let prior = c
            .instances
            .iter()
            .find(|i| Some(&i.id) == self.editing.as_ref());
        let source = if self.source.is_empty() {
            let id = unused(c, &format!("shape_{}_", self.revision.unwrap_or_default()));
            changes.push(CurveChange::AddSource {
                source: CurveSource {
                    id: id.clone(),
                    length: self.length,
                    points: vec![edit::point("first".into(), 0., 0.5)],
                },
            });
            id
        } else {
            self.source.clone()
        };
        if let Some(i) = prior {
            if i.source == source {
                changes.push(CurveChange::UpdateInstance {
                    id: i.id.clone(),
                    start: Some(self.start),
                    length: Some(self.length),
                    target: Some(self.target.clone()),
                    from: Some(self.from),
                    to: Some(self.to),
                });
                return (i.id.clone(), changes);
            }
            // Rebind without changing either stable ID. Both changes are staged together.
            changes.push(CurveChange::DeleteInstance { id: i.id.clone() });
        }
        let id = prior.map_or_else(|| unused(c, "lane"), |i| i.id.clone());
        let map = prior.map_or_else(|| unused(c, "map"), |i| i.transform.id.clone());
        changes.push(CurveChange::AddInstance {
            instance: CurveInstance {
                chain: prior.map(|i| i.chain.clone()).unwrap_or_default(),
                note_id: prior.and_then(|i| i.note_id.clone()),
                link: prior.and_then(|i| i.link.clone()),
                id: id.clone(),
                source,
                start: self.start,
                length: self.length,
                target: self.target.clone(),
                transform: CurveTransform {
                    id: map,
                    from: self.from,
                    to: self.to,
                },
            },
        });
        (id, changes)
    }

    pub(super) fn mapping(&self, path: usize) -> velto_protocol::curve_io::Mapping {
        velto_protocol::curve_io::Mapping {
            path,
            target: self.target.clone(),
            from: Some(self.from),
            to: Some(self.to),
        }
    }

    pub(super) fn target_form(&mut self, ui: &mut Ui, project: &Project, zh: bool) -> bool {
        let t = |s: &str| tr(zh, s);
        if project.tracks.is_empty() {
            ui.label(t("Add a track first."));
            return false;
        }
        let kinds = [
            "Gain",
            "Pan",
            "Velocity",
            "MIDI CC",
            "Pitch bend",
            "Channel pressure",
            "Mock parameter",
            "Media clip",
            "Plug-in parameter",
        ];
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("track")
                .width(112.)
                .selected_text(&self.track)
                .show_ui(ui, |ui| {
                    for track in &project.tracks {
                        ui.selectable_value(
                            &mut self.track,
                            track.id.clone(),
                            format!("{} · {}", track.id, track.name),
                        );
                    }
                });
            ComboBox::from_id_salt("target")
                .width(128.)
                .selected_text(t(kinds[self.kind]))
                .show_ui(ui, |ui| {
                    for (k, name) in kinds.into_iter().enumerate() {
                        ui.selectable_value(&mut self.kind, k, t(name));
                    }
                });
        });
        if (3..=5).contains(&self.kind) {
            ui.horizontal(|ui| {
                ui.label(t("Channel"));
                ui.add(DragValue::new(&mut self.channel).range(1..=16));
                if self.kind == 3 {
                    ui.label("CC");
                    ui.add(DragValue::new(&mut self.controller).range(0..=127));
                }
            });
        } else if self.kind == 6 {
            ui.text_edit_singleline(&mut self.mock);
        } else if self.kind == 8 {
            let choices = || {
                project
                    .plugin_devices()
                    .filter(|(track, ..)| track.id == self.track)
                    .map(|(_, _, _, device)| &device.instance_id)
            };
            if !choices().any(|id| *id == self.plugin_instance) {
                self.plugin_instance = choices().next().cloned().unwrap_or_default();
            }
            ui.horizontal(|ui| {
                ComboBox::from_id_salt("plugin-instance")
                    .selected_text(&self.plugin_instance)
                    .show_ui(ui, |ui| {
                        for id in choices() {
                            ui.selectable_value(&mut self.plugin_instance, id.clone(), id);
                        }
                    });
                if let Some((_, _, _, device)) = project
                    .plugin_devices()
                    .find(|(_, _, _, d)| d.instance_id == self.plugin_instance)
                {
                    self.plugin_format = device.format;
                }
                ui.label(format!(
                    "{} ID",
                    self.plugin_format.key().to_ascii_uppercase()
                ));
                ui.add(DragValue::new(&mut self.param_id).range(0..=u32::MAX - 1));
            });
        } else if self.kind == 7 {
            let track = project.tracks.iter().find(|track| track.id == self.track);
            let choices = || {
                track
                    .into_iter()
                    .flat_map(|track| &track.clips)
                    .filter(|clip| clip.media.is_some())
                    .flat_map(|clip| {
                        velto_protocol::media::ClipParameter::ALL
                            .into_iter()
                            .filter(|p| p.domain().is_some())
                            .map(move |p| p.address(&clip.uid))
                    })
            };
            if !choices().any(|s| s == self.clip_address) {
                self.clip_address = choices().next().unwrap_or_default();
            }
            ComboBox::from_id_salt("clip-parameter")
                .selected_text(&self.clip_address)
                .show_ui(ui, |ui| {
                    for address in choices() {
                        ui.selectable_value(&mut self.clip_address, address.clone(), address);
                    }
                });
        }
        let address = self.address();
        let Ok(target) = project.curve_target(&address) else {
            ui.label(t("Invalid target"));
            return false;
        };
        let domain = target.domain();
        if address != self.target {
            self.target = address;
            self.from = domain.min;
            self.to = domain.max;
        }
        ui.horizontal(|ui| {
            ui.label(t("Range"));
            for end in [&mut self.from, &mut self.to] {
                let value = DragValue::new(end)
                    .range(domain.min..=domain.max)
                    .speed(if domain.step > 0. { 1. } else { 0.01 });
                ui.add(if domain.step > 0. {
                    value.max_decimals(0)
                } else {
                    value
                });
            }
            ui.label(domain.unit);
        });
        true
    }
    fn form(&mut self, ui: &mut Ui, project: &Project, zh: bool) -> bool {
        if !self.target_form(ui, project, zh) {
            return false;
        }
        let t = |s: &str| tr(zh, s);
        ui.horizontal(|ui| {
            ui.label(t("Curve source"));
            ComboBox::from_id_salt("shape")
                .width(163.)
                .selected_text(if self.source.is_empty() {
                    t("New source")
                } else {
                    self.source.clone()
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.source, String::new(), t("New source"));
                    for s in &project.curves.sources {
                        ui.selectable_value(&mut self.source, s.id.clone(), &s.id);
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label(t("Start"));
            ui.add(
                DragValue::new(&mut self.start)
                    .speed(0.05)
                    .range(0.0..=project.beats()),
            );
            ui.label(t("Beats"));
            ui.add(
                DragValue::new(&mut self.length)
                    .speed(0.05)
                    .range(0.0001..=project.beats()),
            );
        });
        ui.button(t(if self.editing.is_some() {
            "Update binding"
        } else {
            "Create lane"
        }))
        .clicked()
    }
}

impl Editor {
    pub(super) fn binding_menu(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        zh: bool,
        edit: bool,
    ) -> Option<Value> {
        let mut cmd = None;
        let c = &doc.project.as_ref()?.curves;
        let instance = if edit {
            Some(Lane::get(c, &self.focus)?.i)
        } else {
            None
        };
        let label = if edit { "Binding" } else { "+ Target" };
        ui.menu_button(tr(zh, label), |ui| {
            if self.binding.revision != Some(doc.revision)
                || self.binding.editing.as_ref() != instance.map(|i| &i.id)
            {
                self.binding.load(doc, status, instance);
            }
            ui.set_min_width(255.);
            if !edit {
                cmd = self.mpe_menu(ui, doc, status, zh);
                ui.separator();
            }
            if self.binding.form(ui, doc.project.as_ref().unwrap(), zh) {
                let (id, changes) = self.binding.changes(c);
                cmd = self.request(doc, doc.revision, changes);
                if cmd.is_some() {
                    self.pending_lane = Some((doc.revision, id));
                    self.binding = Default::default();
                    ui.close();
                }
            }
            if let Some(i) = instance {
                ui.separator();
                if ui.button(tr(zh, "Remove instance")).clicked() {
                    cmd = self.request(
                        doc,
                        doc.revision,
                        vec![CurveChange::DeleteInstance { id: i.id.clone() }],
                    );
                    ui.close();
                }
            }
        });
        cmd
    }
}

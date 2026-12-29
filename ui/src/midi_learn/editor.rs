use super::*;
use crate::{
    custom_panels::{argument_fields, track_choice},
    extensions::defaults_for,
    midi_ports::{Ports, name},
    preferences::Desktop,
    tr,
};
use egui::{Button, ComboBox, DragValue, TextEdit, Ui};
use velto_protocol::{
    Project, conditions,
    keyboard::BASE,
    midi_learn::{MAX_BINDINGS, validate},
};

#[derive(Default)]
pub struct Editor {
    pub(super) listening: bool,
    pub(super) armed: bool,
    draft: Option<Mapping>,
    search: String,
}

fn empty_action() -> Target {
    Target::Action {
        command: String::new(),
        args: json!({}),
        edge: Edge::Press,
        threshold: 64,
    }
}

fn device(source: &Source, ports: &Ports, zh: bool) -> String {
    ports
        .inputs()
        .find(|p| p.id == source.port)
        .map(name)
        .unwrap_or_else(|| {
            let suffix = source
                .port
                .get(source.port.len().saturating_sub(6)..)
                .unwrap_or_default();
            format!("{} · {suffix}", tr(zh, "Disconnected"))
        })
}

fn kind(kind: Kind, zh: bool) -> String {
    tr(zh, if kind == Kind::Note { "Note" } else { "CC" })
}

impl Editor {
    pub fn cancel(&mut self) {
        self.listening = false;
        self.armed = false;
    }

    pub(super) fn capture(&mut self, page: &MidiPage, bindings: &[Mapping]) {
        if !self.listening || !self.armed {
            return;
        }
        let Some(source) = page
            .events
            .iter()
            .filter(|e| page.streams.get(&e.port) == Some(&e.stream))
            .find_map(Source::learn)
        else {
            return;
        };
        if let Some(draft) = &mut self.draft {
            draft.source = source;
        } else {
            let id = (1..)
                .map(|n| format!("controller-{n}"))
                .find(|id| bindings.iter().all(|m| m.id != *id))
                .unwrap();
            self.draft = Some(Mapping {
                id,
                source,
                enabled: true,
                layer: None,
                when: String::new(),
                target: empty_action(),
            });
        }
        self.cancel();
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        ext: &Extensions,
        project: Option<&Project>,
        ports: &Ports,
        zh: bool,
    ) {
        let t = |k| tr(zh, k);
        let connected = ports.inputs().next().is_some();
        ui.horizontal_wrapped(|ui| {
            ui.strong(t("MIDI Learn"));
            if self.listening {
                if ui.button(t("Cancel learning")).clicked() {
                    self.cancel();
                }
                ui.label(t(if self.armed {
                    "Press a note or move a CC control."
                } else {
                    "Waiting for a fresh cursor…"
                }));
            } else if ui
                .add_enabled(
                    connected && (self.draft.is_some() || d.midi_bindings.len() < MAX_BINDINGS),
                    Button::new(t(if self.draft.is_some() {
                        "Relearn"
                    } else {
                        "Learn control"
                    })),
                )
                .clicked()
            {
                self.listening = true;
            }
        });
        if !connected {
            self.cancel();
            if ports.enabled() {
                ui.weak(t("Connect a MIDI input below to learn a control."));
            }
        } else {
            ui.weak(t("Mappings pause in Settings. Input routes stay live. Leave targets empty for control only."));
        }

        if let Some(draft) = &mut self.draft {
            let mut save = false;
            let mut close = false;
            ui.group(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(device(&draft.source, ports, zh))
                        .on_hover_text(&draft.source.port);
                    ui.label(t("Channel"));
                    ui.add(DragValue::new(&mut draft.source.channel).range(1..=16));
                    ui.label(kind(draft.source.kind, zh));
                    let max = if draft.source.kind == Kind::Note {
                        127
                    } else {
                        119
                    };
                    ui.add(DragValue::new(&mut draft.source.number).range(0..=max));
                });
                let ready = target(ui, draft, &mut self.search, ext, project, zh);
                ui.horizontal_wrapped(|ui| {
                    ComboBox::from_id_salt("controller-layer")
                        .selected_text(draft.layer.clone().unwrap_or_else(|| t("Any layer")))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut draft.layer, None, t("Any layer"));
                            ui.selectable_value(
                                &mut draft.layer,
                                Some(BASE.to_owned()),
                                t("Default"),
                            );
                            for layer in &d.layers {
                                ui.selectable_value(
                                    &mut draft.layer,
                                    Some(layer.id.clone()),
                                    layer.title(),
                                );
                            }
                        });
                    ui.label("when");
                    ui.add(
                        TextEdit::singleline(&mut draft.when)
                            .desired_width(190.)
                            .hint_text("hasProject"),
                    )
                    .on_hover_text(conditions::KEYS.join(", "));
                });
                let valid = draft.validate();
                if let Err(err) = &valid {
                    if !matches!(&draft.target, Target::Action {command,..} if command.is_empty()) {
                        ui.colored_label(ui.visuals().warn_fg_color, err);
                    }
                }
                ui.horizontal(|ui| {
                    save = ui
                        .add_enabled(
                            !self.listening && ready && valid.is_ok(),
                            Button::new(t("Apply mapping")),
                        )
                        .clicked();
                    close = ui.button(t("Cancel")).clicked();
                });
            });
            if save {
                let mut next = d.midi_bindings.clone();
                if let Some(old) = next.iter_mut().find(|m| m.id == draft.id) {
                    *old = draft.clone();
                } else {
                    next.push(draft.clone());
                }
                if validate(&next).is_ok() {
                    d.midi_bindings = next;
                    close = true;
                }
            }
            if close {
                *self = Self::default();
            }
            return;
        }

        let mut remove = None;
        for (index, m) in d.midi_bindings.iter_mut().enumerate() {
            let mut edit = false;
            ui.push_id(&m.id, |ui| {
                let src = &m.source;
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut m.enabled, t("Enabled"));
                    ui.label(format!(
                        "{} · {} {} · {} {}",
                        device(src, ports, zh),
                        t("Channel"),
                        src.channel,
                        kind(src.kind, zh),
                        src.number
                    ))
                    .on_hover_text(&src.port);
                    edit = ui.small_button(t("Edit")).clicked();
                    if ui.small_button(t("Remove")).clicked() {
                        remove = Some(index);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    match &m.target {
                        Target::Action {
                            command,
                            edge,
                            threshold,
                            args,
                        } => {
                            ui.monospace(command).on_hover_text(args.to_string());
                            ui.label(t(if *edge == Edge::Press {
                                "Press"
                            } else {
                                "Release"
                            }));
                            if src.kind == Kind::Cc {
                                ui.label(format!("≥ {threshold}"));
                            }
                            if !valid_action(ext, command, args) {
                                ui.weak(t("Command unavailable"));
                            }
                        }
                        Target::Parameter {
                            project: id,
                            address,
                            low,
                            high,
                        } => {
                            ui.monospace(format!("{address}  {low} → {high}"))
                                .on_hover_text(id);
                            if project.is_none_or(|p| {
                                p.id != *id || Parameter::resolve(p, address).is_none()
                            }) {
                                ui.weak(t("Parameter unavailable in this project"));
                            }
                        }
                    }
                    if let Some(layer) = &m.layer {
                        ui.label(layer);
                    }
                    if !m.when.is_empty() {
                        ui.monospace(format!("when {}", m.when));
                    }
                });
            });
            if edit {
                self.cancel();
                self.draft = Some(m.clone());
            }
        }
        if let Some(index) = remove {
            d.midi_bindings.remove(index);
        }
    }
}

fn target(
    ui: &mut Ui,
    draft: &mut Mapping,
    search: &mut String,
    ext: &Extensions,
    project: Option<&Project>,
    zh: bool,
) -> bool {
    let t = |k| tr(zh, k);
    ui.horizontal_wrapped(|ui| {
        let current = match &draft.target {Target::Action {command,..} if !command.is_empty() => command.clone(), _ => t("Choose action")};
        ComboBox::from_id_salt("controller-action").close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).selected_text(current).show_ui(ui, |ui| {
            ui.add(TextEdit::singleline(search).hint_text(t("Find an action")));
            let term = search.to_lowercase();
            for (id,name) in ext.commands(zh) {
                if action_target(&id) && format!("{name} {id}").to_lowercase().contains(&term)
                    && ui.selectable_label(matches!(&draft.target, Target::Action {command,..} if *command==id),name).on_hover_text(&id).clicked() {
                    let args = ext.registry.iter().find(|a| a["id"] == id && actions::resolve(&id).is_none()).map(defaults_for).unwrap_or_else(||json!({}));
                    if let Target::Action {command,args:existing,..} = &mut draft.target {
                        *command = id;
                        *existing = args;
                    } else {
                        draft.target = Target::Action {command:id,args,edge:Edge::Press,threshold:64};
                    }
                    search.clear();
                    ui.close();
                }
            }
        });
        if draft.source.kind == Kind::Cc && let Some(p) = project {
            let current = match &draft.target { Target::Parameter {address,..} => address.as_str(), _ => "" };
            if let Some(address) = track_choice(ui,Some(p),current,true,zh)
                && let Some((_,param)) = Parameter::resolve(p,&address)
                && let Some(range) = param.range() {
                draft.target = Target::Parameter {project:p.id.clone(),address,low:*range.start(),high:*range.end()};
            }
        }
    });
    match &mut draft.target {
        Target::Action {
            command,
            args,
            edge,
            threshold,
        } => {
            if command.is_empty() {
                return false;
            }
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(edge, Edge::Press, t("Press"));
                ui.selectable_value(edge, Edge::Release, t("Release"));
                if draft.source.kind == Kind::Cc {
                    ui.label(t("CC threshold"));
                    ui.add(DragValue::new(threshold).range(1..=127));
                }
            });
            if actions::resolve(command).is_none()
                && let Some(a) = ext.registry.iter().find(|a| a["id"] == *command)
            {
                if let Some(rule) = a["when"].as_str().filter(|s| !s.is_empty()) {
                    ui.monospace(format!("when  {rule}"));
                }
                argument_fields(ui, a, args, zh);
            }
            let valid = valid_action(ext, command, args);
            if !valid {
                ui.weak(t("Check the action and its arguments."));
            }
            valid
        }
        Target::Parameter {
            project: id,
            address,
            low,
            high,
        } => {
            let Some((p, range)) = project
                .filter(|p| p.id == *id)
                .and_then(|p| Some((p, Parameter::resolve(p, address)?.1.range()?)))
            else {
                ui.weak(t("Parameter unavailable in this project"));
                return false;
            };
            ui.horizontal_wrapped(|ui| {
                ui.label("CC 0");
                ui.add(DragValue::new(low).range(range.clone()).speed(0.01));
                ui.label("CC 127");
                ui.add(DragValue::new(high).range(range).speed(0.01));
                ui.weak(t("One edit after 350 ms of inactivity."));
            });
            if !p.id_persisted {
                ui.weak(t(
                    "Use Save project ID to keep this target across restarts.",
                ));
            }
            true
        }
    }
}

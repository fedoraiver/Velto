use super::{buttons::*, *};
use crate::{
    Studio,
    extensions::defaults_for,
    layout::{Panel, Workspace},
    widgets::{Control as ButtonControl, text_field},
};
use egui::*;
use velto_protocol::{Project, conditions};

#[derive(Default)]
pub struct Editor {
    pub open: bool,
    selected: Option<Panel>,
    control: Option<u64>,
    remove: bool,
    search: String,
}

impl Studio {
    pub(crate) fn manage_panels(&mut self, ctx: &Context, project: Option<&Project>) {
        if !self.panel_editor.open {
            return;
        }
        let zh = self.settings.zh;
        let mut open = true;
        crate::floating::Target::Panels.show(
            ctx,
            Window::new(tr(zh, "Manage panels"))
                .id(Id::new("panel-editor"))
                .default_size([675., 420.])
                .min_width(500.),
            Frame::window(&ctx.global_style()),
            &mut open,
            |ui| {
                self.panel_editor.draw(
                    ui,
                    &mut self.desktop,
                    &self.extensions.registry,
                    zh,
                    project,
                    &mut self.settings.plugins.parameters,
                );
            },
        );
        if !open {
            self.panel_editor.close();
        }
        if self.dock.drag.is_some_and(|p| {
            !self.desktop.panels.contains(p) || self.desktop.workspace.disabled.contains(&p)
        }) {
            self.dock.drag = None;
        }
    }
}

impl Editor {
    pub(crate) fn close(&mut self) {
        self.open = false;
        self.remove = false;
    }

    pub(super) fn select(&mut self, panel: Panel) {
        self.open = true;
        self.selected = Some(panel);
        self.control = None;
        self.remove = false;
        self.search.clear();
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        registry: &[Value],
        zh: bool,
        project: Option<&Project>,
        parameters: &mut crate::plugins::parameters::Editor,
    ) {
        let t = |key: &str| tr(zh, key);
        let p = self
            .selected
            .filter(|p| d.panels.contains(*p))
            .unwrap_or(Panel::Transport);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(ButtonControl::new(&d.theme, &t("New panel")))
                .clicked()
                && let Some(new) = d.create_panel(None, zh)
            {
                self.select(new);
            }
            if ui
                .add(ButtonControl::new(&d.theme, &t("Copy panel")))
                .clicked()
                && let Some(new) = d.create_panel(Some(p), zh)
            {
                self.select(new);
            }
            if let Panel::Custom(id) = p {
                if self.remove {
                    if ui.button(t("Delete from all layouts")).clicked() {
                        d.delete_panel(id);
                        self.select(Panel::Transport);
                    }
                    if ui.button(t("Cancel")).clicked() {
                        self.remove = false;
                    }
                } else if ui.button(t("Delete panel")).clicked() {
                    self.remove = true;
                }
            }
            if ui.button(t("Reset workspace")).clicked() {
                d.workspace = Workspace::default();
            }
        });
        ui.separator();
        let height = ui.available_height().max(180.);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(155., height), Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical().id_salt("panels").show(ui, |ui| {
                    for (i, panel) in d.panels.all().enumerate() {
                        if i == Panel::ALL.len() {
                            ui.separator();
                        }
                        let title = panel.title(zh, &d.panels);
                        let mut label = RichText::new(title);
                        if d.workspace.disabled.contains(&panel) {
                            label = label.weak();
                        }
                        if ui
                            .add_sized(
                                [145., 24.],
                                Button::selectable(p == panel, label).truncate(),
                            )
                            .on_hover_text(panel.id())
                            .clicked()
                        {
                            self.select(panel);
                        }
                    }
                });
            });
            ui.separator();
            let panel = self
                .selected
                .filter(|p| d.panels.contains(*p))
                .unwrap_or(Panel::Transport);
            ui.allocate_ui_with_layout(ui.available_size(), Layout::top_down(Align::Min), |ui| {
                let theme = d.theme.for_panel(panel);
                theme.apply_style(ui.style_mut());
                ui.painter().rect_filled(
                    ui.available_rect_before_wrap(),
                    theme.radius,
                    theme.panel,
                );
                ScrollArea::vertical()
                    .id_salt(("definition", panel))
                    .show(ui, |ui| {
                        self.definition(ui, d, registry, panel, zh, project, parameters);
                    });
            });
        });
    }

    fn definition(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        registry: &[Value],
        panel: Panel,
        zh: bool,
        project: Option<&Project>,
        parameters: &mut crate::plugins::parameters::Editor,
    ) {
        let t = |key: &str| tr(zh, key);
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            let mut enabled = !d.workspace.disabled.contains(&panel);
            if ui.checkbox(&mut enabled, t("Enabled")).changed() {
                if enabled {
                    d.workspace.disabled.retain(|other| *other != panel);
                    d.workspace.apply(Op::Show(panel));
                } else {
                    d.workspace.apply(Op::Hide(panel));
                    d.workspace.disabled.push(panel);
                }
            }
            let mut visible = d.workspace.visible(panel);
            if ui
                .add_enabled(enabled, Checkbox::new(&mut visible, t("Visible")))
                .changed()
            {
                if d.workspace.windows.iter().any(|w| w.panel == panel) {
                    d.workspace.toggle(panel);
                } else {
                    d.workspace.apply(if visible {
                        Op::Show(panel)
                    } else {
                        Op::Hide(panel)
                    });
                }
            }
            let detached = d.workspace.windows.iter().any(|w| w.panel == panel);
            if ui
                .add_enabled(
                    enabled,
                    Button::new(t(if detached { "Dock" } else { "Detach" })),
                )
                .clicked()
            {
                d.workspace.apply(if detached {
                    Op::Return(panel)
                } else {
                    Op::Detach(panel)
                });
            }
            ui.weak(panel.id());
        });
        ui.separator();
        if panel == Panel::Mixer {
            d.mixer.knob_editor(ui, zh);
            d.mixer.fader_editor(ui, zh);
            d.mixer.meter_editor(ui, zh);
            if ui.button(t("Reset mixer controls")).clicked() {
                d.mixer = Default::default();
            }
            ui.separator();
        }
        let Panel::Custom(id) = panel else {
            ui.label(t(
                "Copy this panel to add controls, or start with a blank panel.",
            ));
            return;
        };
        let base = d.panels.items[&id].base.map(|p| p.title(zh, &d.panels));
        let definition = d.panels.items.get_mut(&id).unwrap();
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Panel name"));
            text_field(
                ui,
                TextEdit::singleline(&mut definition.name)
                    .char_limit(64)
                    .desired_width(160.)
                    .hint_text(t("Custom panel")),
            );
            ui.label(t("Columns"));
            ui.add(DragValue::new(&mut definition.columns).range(1..=12));
        });
        if let Some(title) = base {
            ui.horizontal(|ui| {
                ui.label(title);
                if ui.small_button(t("Remove built-in content")).clicked() {
                    definition.base = None;
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            for mut kind in Kind::choices() {
                if ui.button(format!("+ {}", t(kind.name()))).clicked() {
                    if let Kind::Envelope(address) = &mut kind
                        && let Some(track) = project.and_then(|p| p.tracks.first())
                    {
                        *address = Parameter::Gain.address(&track.id);
                    }
                    self.control = definition.add(kind);
                    self.search.clear();
                }
            }
        });
        ui.separator();
        let theme = d.theme.for_panel(panel);
        ui.horizontal_wrapped(|ui| {
            for (index, c) in definition.controls.iter().enumerate() {
                let title = format!("{}  {}", index + 1, c.title(registry, zh));
                if ui
                    .add(
                        ButtonControl::new(&theme, &title)
                            .id(ui.id().with((panel, c.id)))
                            .selected(self.control == Some(c.id))
                            .quiet(),
                    )
                    .clicked()
                {
                    self.control = Some(c.id);
                    self.search.clear();
                }
            }
        });
        if definition.controls.is_empty() {
            ui.weak(t("Add a control above."));
            return;
        }
        let list = &mut definition.controls;
        let index = list
            .iter()
            .position(|c| Some(c.id) == self.control)
            .unwrap_or(0);
        self.control = Some(list[index].id);
        let mut deleted = false;
        ui.horizontal(|ui| {
            ui.strong(t(list[index].kind.name()));
            if ui
                .add_enabled(index > 0, Button::new(t("Earlier")))
                .clicked()
            {
                list.swap(index, index - 1);
            } else if ui
                .add_enabled(index + 1 < list.len(), Button::new(t("Later")))
                .clicked()
            {
                list.swap(index, index + 1);
            } else if ui.button(t("Remove control")).clicked() {
                list.remove(index);
                deleted = true;
            }
        });
        if !deleted && let Some(c) = list.iter_mut().find(|c| Some(c.id) == self.control) {
            ui.push_id(c.id, |ui| {
                self.properties(ui, c, registry, theme.text, zh, project, parameters)
            });
        }
    }

    fn properties(
        &mut self,
        ui: &mut Ui,
        c: &mut Control,
        registry: &[Value],
        text: Color32,
        zh: bool,
        project: Option<&Project>,
        parameters: &mut crate::plugins::parameters::Editor,
    ) {
        let t = |key: &str| tr(zh, key);
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Label"));
            text_field(
                ui,
                TextEdit::singleline(&mut c.label)
                    .desired_width(135.)
                    .char_limit(64)
                    .hint_text(t("Automatic")),
            );
            let mut custom = c.color.is_some();
            if ui.checkbox(&mut custom, t("Text color")).changed() {
                c.color = custom.then_some(text);
            }
            if let Some(color) = &mut c.color {
                ui.color_edit_button_srgba(color);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Width"));
            ui.add(DragValue::new(&mut c.width).range(64..=800));
            ui.label(t("Height"));
            ui.add(DragValue::new(&mut c.height).range(24..=240));
            ui.weak(t(
                if matches!(c.kind, Kind::Status(_) | Kind::Meter(_) | Kind::Envelope(_)) {
                    "Read only"
                } else if matches!(c.kind, Kind::Button { .. }) {
                    "Action"
                } else if matches!(c.kind, Kind::Plugin(_)) {
                    "Plug-in parameter"
                } else {
                    "Writable"
                },
            ));
        });
        match &mut c.kind {
            Kind::Plugin(binding) => {
                if let Some(p) = project {
                    parameters.choose(ui, p, binding, zh);
                } else {
                    ui.weak(t("Unavailable"));
                }
            }
            Kind::Number(value) | Kind::Fader(value) | Kind::Knob(value) => {
                ui.horizontal_wrapped(|ui| {
                    if let Some(address) = track_choice(ui, project, value.name(), true, zh) {
                        *value = Number::Track(address);
                    }
                    for p in [Number::Tempo, Number::MasterGain] {
                        let name = t(p.name());
                        ui.selectable_value(value, p, name);
                    }
                });
                match c.kind {
                    Kind::Knob(_) => c.options.knob_editor(ui, zh),
                    Kind::Fader(_) => c.options.fader_editor(ui, zh),
                    _ => {}
                }
            }
            Kind::Envelope(address) => {
                if let Some(next) = track_choice(ui, project, address, true, zh) {
                    *address = next;
                }
            }
            Kind::Meter(target) => {
                ComboBox::from_label(t("Level meter"))
                    .selected_text(target.clone().unwrap_or_else(|| t("Master")))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(target, None, t("Master"));
                        for track in project.into_iter().flat_map(|p| &p.tracks) {
                            ui.selectable_value(
                                target,
                                Some(track.id.clone()),
                                format!("{} · {}", track.name, track.id),
                            );
                        }
                    });
                c.options.meter_editor(ui, zh);
            }
            Kind::Switch(value) => {
                ui.horizontal_wrapped(|ui| {
                    if let Some(address) = track_choice(ui, project, value.name(), false, zh) {
                        *value = Switch::Track(address);
                    }
                    for p in [Switch::Metronome, Switch::Loop] {
                        let name = t(p.name());
                        ui.selectable_value(value, p, name);
                    }
                });
            }
            Kind::Status(key) => {
                ComboBox::from_label(t("Context"))
                    .selected_text(t(key))
                    .show_ui(ui, |ui| {
                        for name in ["title", "tempo", "beat", "track", "clip", "revision"]
                            .into_iter()
                            .chain(conditions::KEYS.iter().copied())
                        {
                            ui.selectable_value(key, name.to_string(), t(name));
                        }
                    });
            }
            Kind::Button { binding, arguments } => {
                let id = &mut binding.command;
                ComboBox::from_id_salt("action")
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .width(280.)
                    .selected_text(if id.is_empty() {
                        t("Choose action")
                    } else {
                        id.clone()
                    })
                    .show_ui(ui, |ui| {
                        text_field(
                            ui,
                            TextEdit::singleline(&mut self.search)
                                .hint_text(t("Find an action"))
                                .desired_width(250.),
                        );
                        let term = self.search.to_lowercase();
                        let mut choice =
                            |ui: &mut Ui,
                             command: &str,
                             name: String,
                             descriptor: Option<&Value>| {
                                if format!("{name} {command}").to_lowercase().contains(&term)
                                    && ui
                                        .selectable_label(*id == command, &name)
                                        .on_hover_text(command)
                                        .clicked()
                                {
                                    *id = command.to_string();
                                    *arguments =
                                        descriptor.map(defaults_for).unwrap_or_else(|| json!({}));
                                    self.search.clear();
                                    ui.close();
                                }
                            };
                        for a in registry.iter().filter(|a| {
                            registered(a) && local_action(a["id"].as_str().unwrap()).is_none()
                        }) {
                            choice(
                                ui,
                                a["id"].as_str().unwrap(),
                                descriptor_name(a, zh),
                                Some(a),
                            );
                        }
                        for &(a, name, _) in actions::CATALOG {
                            if local_action(a.id()).is_some() {
                                choice(ui, a.id(), t(name), None);
                            }
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    ui.label("when");
                    ui.add(
                        TextEdit::singleline(&mut binding.when)
                            .desired_width(145.)
                            .hint_text("hasProject"),
                    )
                    .on_hover_text(conditions::KEYS.join(", "));
                    ui.label(t("Panel shortcut"));
                    ui.add(
                        TextEdit::singleline(&mut binding.key)
                            .desired_width(110.)
                            .hint_text(t("Key sequence")),
                    );
                });
                let validation = if binding.key.is_empty() {
                    conditions::validate(&binding.when)
                } else {
                    velto_protocol::keyboard::check_binding(binding)
                };
                if let Err(e) = validation {
                    ui.label(e);
                }
                let id = &binding.command;
                if local_action(id).is_none() && !id.is_empty() {
                    if let Some(a) = registry.iter().find(|a| a["id"] == *id && registered(a)) {
                        ui.weak(a["description"].as_str().unwrap_or_default());
                        if let Some(s) = a["when"].as_str().filter(|s| !s.is_empty()) {
                            ui.monospace(format!("when  {s}"));
                        }
                        argument_fields(ui, a, arguments, zh);
                    } else {
                        ui.label(t("Command unavailable"));
                    }
                }
            }
        }
    }
}

pub(crate) fn track_choice(
    ui: &mut Ui,
    project: Option<&Project>,
    current: &str,
    numeric: bool,
    zh: bool,
) -> Option<String> {
    let mut selected = None;
    let label = if current.starts_with("track:") || current.starts_with("send:") {
        binding_label(current, zh)
    } else {
        tr(zh, "Track parameter")
    };
    ComboBox::from_id_salt("track-parameter")
        .selected_text(label)
        .show_ui(ui, |ui| {
            for track in project.into_iter().flat_map(|p| &p.tracks) {
                let track_params = Parameter::ALL
                    .into_iter()
                    .filter(|p| p.range().is_some() == numeric)
                    .map(|key| key.address(&track.id));
                let sends = track
                    .sends
                    .iter()
                    .filter(|_| numeric)
                    .map(|send| send.address(track));
                for address in track_params.chain(sends) {
                    let name = format!("{} · {}", track.name, binding_label(&address, zh));
                    if ui
                        .selectable_label(current == address, name)
                        .on_hover_text(&address)
                        .clicked()
                    {
                        selected = Some(address);
                    }
                }
            }
        });
    selected
}

pub(crate) fn argument_fields(ui: &mut Ui, a: &Value, args: &mut Value, zh: bool) {
    let schema = &a["inputSchema"];
    let Some(properties) = schema["properties"].as_object() else {
        return;
    };
    if properties.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.strong(tr(zh, "Arguments"));
        if ui.small_button(tr(zh, "Reset arguments")).clicked() {
            *args = defaults_for(a);
        }
    });
    let Some(obj) = args.as_object_mut() else {
        return;
    };
    for (key, rule) in properties {
        if a["kind"] == "builtin" && key == "revision" {
            continue;
        }
        ui.push_id(key, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut active = obj.contains_key(key);
                if required(schema, key) {
                    ui.label(key);
                    active = true;
                } else {
                    ui.checkbox(&mut active, key);
                }
                if !active {
                    obj.remove(key);
                    return;
                }
                let choices = rule["enum"].as_array();
                let kind = value_type(rule);
                let v = obj.entry(key.clone()).or_insert_with(|| {
                    rule.get("default")
                        .or_else(|| choices?.first())
                        .cloned()
                        .unwrap_or_else(|| match kind {
                            Some("integer" | "number") => {
                                rule.get("minimum").cloned().unwrap_or(json!(0))
                            }
                            Some("boolean") => json!(false),
                            Some("array") => json!([]),
                            Some("object") => json!({}),
                            _ => json!(""),
                        })
                });
                if let Some(options) = choices {
                    ComboBox::from_id_salt("option")
                        .selected_text(v.to_string())
                        .show_ui(ui, |ui| {
                            for opt in options {
                                ui.selectable_value(v, opt.clone(), opt.to_string());
                            }
                        });
                } else {
                    match kind {
                        Some("number" | "integer") => {
                            let mut n = v.as_f64().unwrap_or_default();
                            let min = rule["minimum"].as_f64().unwrap_or(f64::MIN);
                            let max = rule["maximum"].as_f64().unwrap_or(f64::MAX);
                            let integer = kind == Some("integer");
                            if min > max {
                                ui.label(tr(zh, "Invalid action arguments"));
                                return;
                            }
                            let field = DragValue::new(&mut n).range(min..=max).speed(if integer {
                                1.
                            } else {
                                0.1
                            });
                            if ui
                                .add(if integer {
                                    field.max_decimals(0)
                                } else {
                                    field
                                })
                                .changed()
                            {
                                *v = if integer {
                                    json!(n.round() as i64)
                                } else {
                                    json!(n)
                                };
                            }
                        }
                        Some("boolean") => {
                            let mut b = v.as_bool().unwrap_or(false);
                            if ui.checkbox(&mut b, "").changed() {
                                *v = json!(b)
                            }
                        }
                        Some("string") => {
                            if let Value::String(s) = v {
                                ui.text_edit_singleline(s);
                            }
                        }
                        _ => {
                            let mut raw = v
                                .as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| v.to_string());
                            if ui.text_edit_singleline(&mut raw).changed() {
                                *v = serde_json::from_str(&raw).unwrap_or(Value::String(raw));
                            }
                        }
                    }
                }
            });
        });
    }
    if !valid_arguments(a, args) {
        ui.label(tr(zh, "Invalid action arguments"));
    }
}

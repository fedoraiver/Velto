use super::*;
use crate::{Action, Document, Status, Studio, layout::Panel, widgets};
use egui::*;
use std::ops::RangeInclusive;

impl Number {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Tempo => "BPM",
            Self::MasterGain => "Master gain (dB)",
        }
    }
    fn read(self, doc: &Document, state: &Status) -> Option<(f64, RangeInclusive<f64>)> {
        match self {
            Self::Tempo => Some((doc.project.as_ref()?.tempo, 20.0..=400.0)),
            Self::MasterGain => Some((state.master_gain as f64, -90.0..=12.0)),
        }
    }
    fn write(self, doc: &Document, value: f64) -> Value {
        match self {
            Self::Tempo => json!({"op":"set_tempo","tempo":value,"revision":doc.revision}),
            Self::MasterGain => json!({"op":"set_transport","master_gain":value}),
        }
    }
}

impl Switch {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Loop => "Loop",
            Self::Metronome => "Metronome",
        }
    }
}

fn status(key: &str, doc: &Document, state: &Status, view: &Value) -> Option<String> {
    match key {
        "title" => Some(doc.project.as_ref()?.title.clone()),
        "beat" => Some(format!("{:.2}", state.beat)),
        "tempo" => Some(format!("{:.2}", doc.project.as_ref()?.tempo)),
        "track" => state.track.clone(),
        "clip" => state.clip.clone(),
        _ => match &view[key] {
            Value::String(s) => Some(s.clone()),
            v @ (Value::Bool(_) | Value::Number(_)) => Some(v.to_string()),
            _ => None,
        },
    }
}

// Keep drag previews local. One release yields one revision-checked project edit.
fn slider(ui: &mut Ui, value: f64, range: RangeInclusive<f64>) -> Option<f64> {
    let id = ui.id().with("preview");
    let mut preview = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(value);
    ui.spacing_mut().slider_width = (ui.available_width() - 54.).max(32.);
    let r = ui.add(Slider::new(&mut preview, range).max_decimals(2));
    if r.is_pointer_button_down_on() || r.dragged() {
        ui.data_mut(|d| d.insert_temp(id, preview));
        None
    } else {
        let previous = ui.data_mut(|d| d.remove_temp::<f64>(id));
        (preview != value
            && (r.changed()
                || r.drag_stopped()
                || (previous.is_some() && ui.input(|i| i.pointer.any_released()))))
        .then_some(preview)
    }
}

impl Studio {
    pub(crate) fn custom_panel(
        &mut self,
        ui: &mut Ui,
        id: u64,
        doc: &Document,
        action: &mut Option<Action>,
    ) -> Option<Value> {
        let panel = self.desktop.panels.items.get(&id)?;
        let zh = self.settings.zh;
        let base = panel.base;
        let mut cmd = None;
        let mut clicked = None;
        let registry = &self.extensions.registry;
        let view = self.views.last().unwrap_or(&Value::Null);
        if panel.controls.is_empty() && base.is_none() && ui.button(tr(zh, "Edit panel")).clicked()
        {
            self.panel_editor.select(Panel::Custom(id));
        }
        if !panel.controls.is_empty() {
            let height = ui.available_height() * if base.is_some() { 0.5 } else { 1. };
            ScrollArea::both()
                .id_salt(("controls", id))
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    Frame::new().inner_margin(6).show(ui, |ui| {
                        for row in panel.controls.chunks(panel.columns) {
                            ui.horizontal(|ui| {
                                for c in row {
                                    let size = vec2(c.width as f32, c.height as f32);
                                    let label = c.title(registry, zh);
                                    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                                    let mut cell = crate::layout::child(
                                        ui,
                                        rect,
                                        Id::new((id, c.id)),
                                        Layout::left_to_right(Align::Center),
                                    );
                                    let ui = &mut cell;
                                    if let Some(color) = c.color {
                                        ui.visuals_mut().override_text_color = Some(color);
                                        ui.visuals_mut().selection.bg_fill =
                                            color.gamma_multiply(0.4);
                                    }
                                    if self.offline.is_some() {
                                        ui.disable();
                                    }
                                    match &c.kind {
                                        Kind::Button { binding, .. } => {
                                            let target = c.invoke(registry, view);
                                            let reason = target.as_ref().err().copied();
                                            if reason.is_some() {
                                                ui.disable();
                                            }
                                            let hints = &self.extensions.hints;
                                            let mut title = binding.command.clone();
                                            if matches!(target, Ok(buttons::Invocation::Local(_))) {
                                                title = hints.tooltip(&binding.command, title);
                                            }
                                            let r = ui
                                                .add_sized(size, Button::new(label).truncate())
                                                .on_hover_text(hints.tooltip(&c.shortcut_id(id), title));
                                            if r.clicked() {
                                                clicked = target.ok();
                                            }
                                            if let Some(reason) = reason {
                                                r.on_disabled_hover_text(tr(zh, reason));
                                            }
                                        }
                                        Kind::Status(key) => {
                                            let value = status(key, doc, &self.state, view)
                                                .unwrap_or_else(|| tr(zh, "Unavailable"));
                                            let text = format!("{label}   {value}");
                                            ui.add(Label::new(&text).truncate())
                                                .on_hover_text(text);
                                        }
                                        Kind::Switch(param) => {
                                            let (mut on, a) = match param {
                                                Switch::Metronome => {
                                                    (self.state.metronome, Action::Click)
                                                }
                                                Switch::Loop => (self.state.looping, Action::Loop),
                                            };
                                            if ui.checkbox(&mut on, label)
                                                .on_hover_text(self.extensions.hints.tooltip(a.id(), tr(zh, a.name())))
                                                .changed() {
                                                *action = Some(a);
                                            }
                                        }
                                        Kind::Number(param) | Kind::Fader(param) => {
                                            let Some((value, range)) = param.read(doc, &self.state)
                                            else {
                                                ui.weak(tr(zh, "Unavailable"));
                                                continue;
                                            };
                                            if *param == Number::Tempo && doc.error.is_some() {
                                                ui.disable();
                                            }
                                            let next = ui
                                                .push_id(
                                                    (doc.file.as_str(), doc.revision, param.name()),
                                                    |ui| {
                                                        ui.label(label);
                                                        if matches!(c.kind, Kind::Fader(_)) {
                                                            slider(ui, value, range)
                                                        } else {
                                                            widgets::number(
                                                                ui,
                                                                value,
                                                                range,
                                                                self.desktop.sensitivity as f64
                                                                    * 0.25,
                                                                2,
                                                                "",
                                                            )
                                                        }
                                                    },
                                                )
                                                .inner;
                                            if let Some(n) = next
                                                && ui.is_enabled()
                                            {
                                                cmd = Some(param.write(doc, n));
                                            }
                                        }
                                    }
                                }
                            });
                        }
                        if panel.controls.iter().any(|c| matches!(&c.kind,
                            Kind::Button { binding, .. } if binding.command == velto_protocol::TAP_TEMPO
                        )) {
                            ui.horizontal_wrapped(|ui| {
                                self.tap.confirmation(ui, zh, doc.revision, &mut self.extensions.pending);
                            });
                        }
                    });
                });
        }
        if let Some(target) = clicked
            && let Some(a) = target.dispatch(&mut self.extensions, view)
        {
            *action = Some(a);
        }
        if let Some(p) = base {
            cmd = self.panel(ui, p, doc, action).or(cmd);
        }
        cmd
    }
}

use super::*;
use crate::music_controls::{self, Controls, ShapeKind};
use crate::{Action, Document, Status, Studio, layout::Panel};
use egui::*;

impl Switch {
    pub(super) fn name(&self) -> &str {
        match self {
            Self::Loop => "Loop",
            Self::Track(address) => address,
            Self::Metronome => "Metronome",
        }
    }
}

fn status(
    ctx: &Context,
    key: &str,
    doc: &Document,
    state: &Status,
    view: &Value,
) -> Option<String> {
    match key {
        "title" => Some(doc.project.as_ref()?.title.clone()),
        "beat" => Some(format!("{:.2}", state.beat)),
        "tempo" => Some(format!(
            "{:.2}",
            Number::Tempo.display(ctx, doc, doc.project.as_ref()?.tempo)
        )),
        "track" => state.track.clone(),
        "clip" => state.clip.clone(),
        _ => match &view[key] {
            Value::String(s) => Some(s.clone()),
            v @ (Value::Bool(_) | Value::Number(_)) => Some(v.to_string()),
            _ => None,
        },
    }
}

fn meter_values(doc: &Document, state: &Status, track: Option<&str>) -> Option<[f32; 2]> {
    let Some(id) = track else {
        return Some(state.peaks);
    };
    let index = doc
        .project
        .as_ref()?
        .tracks
        .iter()
        .position(|t| t.id == id)?;
    state.track_peaks.get(index).copied()
}

fn display_rect(ui: &mut Ui, label: &str, size: Vec2) -> Rect {
    ui.add_sized([size.x * 0.32, size.y], Label::new(label).truncate())
        .on_hover_text(label);
    ui.available_rect_before_wrap()
}

impl Control {
    fn numeric(
        &self,
        ui: &mut Ui,
        doc: &Document,
        state: &Status,
        param: &Number,
        label: &str,
        controls: &Controls<'_>,
    ) -> Option<Value> {
        let Some(reading) = param.read(ui.ctx(), doc, state) else {
            ui.weak(tr(controls.zh, "Unavailable"))
                .on_hover_text(param.name());
            return None;
        };
        if *param != Number::MasterGain && doc.error.is_some() {
            ui.disable();
        }
        let size = ui.available_size();
        let next = ui
            .push_id(reading.binding, |ui| {
                let plain = matches!(self.kind, Kind::Number(_));
                if plain && !matches!(param, Number::Track(_)) {
                    ui.label(label);
                } else {
                    let width = if plain { 0.4 } else { 0.30 };
                    ui.add_sized([size.x * width, size.y], Label::new(label).truncate())
                        .on_hover_text(param.name());
                }
                if plain {
                    let id = ui.next_auto_id();
                    let value = reading.number(ui, f64::from(controls.sensitivity), "");
                    if let Some(address) = reading.automation_address
                        && let Some(r) = ui.ctx().read_response(id)
                    {
                        crate::last_automation::control_menu(&r, address, controls.zh);
                    }
                    value
                } else {
                    let kind = if matches!(self.kind, Kind::Knob(_)) {
                        ShapeKind::Knob
                    } else {
                        ShapeKind::Horizontal
                    };
                    controls.edit(
                        ui,
                        kind,
                        label,
                        &reading,
                        vec2(ui.available_width(), size.y),
                    )
                }
            })
            .inner;
        next.filter(|_| ui.is_enabled())
            .map(|n| param.write(ui.ctx(), doc, n))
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
        let theme = self.desktop.theme.for_panel(Panel::Custom(id));
        let mut cmd = None;
        let mut clicked = None;
        let registry = &self.extensions.registry;
        let view = self.views.last().unwrap_or(&Value::Null);
        if panel.controls.is_empty() && base.is_none() && ui.button(tr(zh, "Edit panel")).clicked()
        {
            crate::floating::Target::Panels.activate(ui.ctx());
            self.panel_editor.select(Panel::Custom(id));
        }
        if !panel.controls.is_empty() {
            let height = ui.available_height() * if base.is_some() { 0.5 } else { 1. };
            ScrollArea::both()
                .id_salt(("controls", id))
                .max_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    Frame::new().inner_margin(theme.padding).show(ui, |ui| {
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
                                        Kind::Plugin(Some(binding)) => {
                                            if let Some(edit) = self.settings.plugins.parameters.panel(ui,doc,binding,&label,zh) {
                                                cmd = Some(edit);
                                            }
                                        }
                                        Kind::Plugin(None) => {
                                            ui.weak(tr(zh,"Choose parameter"));
                                        }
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
                                            let value = status(ui.ctx(), key, doc, &self.state, view)
                                                .unwrap_or_else(|| tr(zh, "Unavailable"));
                                            let text = format!("{label}   {value}");
                                            ui.add(Label::new(&text).truncate())
                                                .on_hover_text(text);
                                        }
                                        Kind::Switch(Switch::Track(address)) => {
                                            let Some(mut on) = doc.project.as_ref()
                                                .and_then(|p| Parameter::resolve(p, address))
                                                .and_then(|(t, k)| k.value(t).as_bool())
                                            else {
                                                ui.weak(tr(zh, "Unavailable")).on_hover_text(address);
                                                continue;
                                            };
                                            let check = Checkbox::new(&mut on, label);
                                            if ui.add_enabled(doc.error.is_none(), check)
                                                .on_hover_text(address).changed()
                                            {
                                                cmd = Some(crate::panels::write_parameter(
                                                    doc, address, json!(on),
                                                ));
                                            }
                                        }
                                        Kind::Switch(param) => {
                                            let (mut on, a) = match param {
                                                Switch::Metronome => {
                                                    (self.state.metronome, Action::Click)
                                                }
                                                Switch::Loop => (self.state.looping, Action::Loop),
                                                Switch::Track(_) => unreachable!(),
                                            };
                                            if ui.checkbox(&mut on, label)
                                                .on_hover_text(self.extensions.hints.tooltip(a.id(), tr(zh, a.name())))
                                                .changed() {
                                                *action = Some(a);
                                            }
                                        }
                                        Kind::Meter(track) => {
                                            let rect = display_rect(ui, &label, size);
                                            if let Some(peaks) = meter_values(doc, &self.state, track.as_deref()) {
                                                ui.push_id((&doc.file, track), |ui| {
                                                    music_controls::meter(ui, rect, peaks, c.options.hold, &theme, &label, zh);
                                                });
                                            } else {
                                                ui.weak(tr(zh, "Unavailable"));
                                            }
                                        }
                                        Kind::Envelope(address) => {
                                            let rect = display_rect(ui, &label, size);
                                            if music_controls::envelope(ui, rect, doc, address, self.state.beat, &theme, zh).is_none() {
                                                ui.weak(tr(zh, "Unavailable"));
                                            }
                                        }
                                        Kind::Number(param) | Kind::Knob(param) | Kind::Fader(param) => {
                                            let controls = Controls {
                                                theme: &theme, options: c.options,
                                                sensitivity: self.desktop.sensitivity, zh,
                                            };
                                            if let Some(request) = c.numeric(ui, doc, &self.state, param, &label, &controls) {
                                                cmd = Some(request);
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

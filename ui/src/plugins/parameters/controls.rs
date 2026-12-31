use super::{Field, ParameterValue, Readbacks, Value, project_key, tr};
use crate::{panels::write_parameter, preview, widgets};
use egui::{Button, ComboBox, DragValue, Label, Sense, TextEdit, Ui};
use serde_json::json;
use velto_protocol::{
    Document,
    parameters::{CurvePoint, Definition, Kind},
};

impl Field {
    pub(super) fn details(&self, zh: bool) -> String {
        let d = &self.definition;
        let mut parts = Vec::new();
        if !d.writable || !d.undoable {
            parts.push(tr(zh, "Read only"));
        }
        if let Some(reason) = &self.fallback {
            parts.push(reason.clone());
        }
        if let (Some(min), Some(max)) = (d.min, d.max) {
            parts.push(format!("{min} … {max}"));
        }
        if let Some(step) = d.step {
            parts.push(format!("{} {step}", tr(zh, "Step")));
        }
        if let Some(unit) = &d.unit {
            parts.push(unit.clone());
        }
        if !d.choices.is_empty() {
            parts.push(d.choices.join(" / "));
        }
        parts.push(tr(
            zh,
            if d.automatable {
                "Automatable"
            } else if self.declared_automatable {
                "Automation unavailable offline"
            } else {
                "No automation"
            },
        ));
        parts.join(" · ")
    }

    pub(super) fn control(
        &self,
        ui: &mut Ui,
        doc: &Document,
        label: &str,
        zh: bool,
        edits: &mut Readbacks,
    ) -> Option<Value> {
        let d = &self.definition;
        let key = self.key(project_key(doc)?);
        let submitted = edits
            .submitted(ui.ctx(), key)
            .filter(|v| d.writable && d.undoable && d.accepts(v));
        let current = submitted.as_ref().unwrap_or(&self.value);
        let hint = format!(
            "{}\n{} · {}\n{}",
            self.address,
            json!(d.provider),
            d.source,
            self.details(zh)
        );
        let writable = d.writable && d.undoable && edits.started.is_some() && ui.is_enabled();
        let automate = edits.started.is_some() && self.automation.is_some() && ui.is_enabled();
        let widget = (key, doc.revision, writable, ui.input(|i| i.focused));
        let response = ui.push_id(widget, |ui| {
            if !writable {
                ui.disable();
            }
            if let ParameterValue::Switch(original) = current {
                let mut on = *original;
                return ui
                    .checkbox(&mut on, label)
                    .changed()
                    .then_some(ParameterValue::Switch(on));
            }
            let width = ui.available_width();
            let mut caption = Label::new(label).truncate();
            if automate && writable {
                caption = caption.sense(Sense::click());
            }
            let caption = ui.add_sized([width * 0.41, ui.spacing().interact_size.y], caption);
            if automate && writable {
                crate::last_automation::control_menu(&caption, &self.address, zh);
            }
            match (&d.kind, current) {
                (Kind::Enum, ParameterValue::Text(current)) => {
                    let mut choice = None;
                    ComboBox::from_id_salt("choice")
                        .width(ui.available_width())
                        .selected_text(current)
                        .show_ui(ui, |ui| {
                            for item in &d.choices {
                                if ui.selectable_label(item == current, item).clicked() {
                                    choice = Some(ParameterValue::Text(item.clone()));
                                }
                            }
                        });
                    choice
                }
                (Kind::String | Kind::Curve | Kind::Array, _) => self.structured(ui, current, zh),
                _ => {
                    let id = ui.next_auto_id();
                    let value = self.number(ui, current.number()?);
                    if automate
                        && writable
                        && let Some(r) = ui.ctx().read_response(id)
                    {
                        crate::last_automation::control_menu(&r, &self.address, zh);
                    }
                    value
                }
            }
        });
        // Native startup values are read-only. Their lane remains accessible
        // without granting permission to write the underlying parameter.
        if automate && !writable {
            let id = response.response.id.with("automation");
            let r = ui.interact(response.response.rect, id, Sense::click());
            crate::last_automation::control_menu(&r, &self.address, zh);
        }
        response
            .response
            .on_hover_text(&hint)
            .on_disabled_hover_text(hint);
        let next = response.inner?;
        if !writable
            || ui.input(widgets::pointer_cancelled)
            || !d.accepts(&next)
            || next.equivalent(current)
        {
            return None;
        }
        let request = write_parameter(doc, &self.address, json!(next));
        preview::stage(ui.ctx(), key, &request, preview::Until::Readback, next);
        edits.keys.insert(key, ui.ctx().clone());
        Some(request)
    }

    fn number(&self, ui: &mut Ui, n: f64) -> Option<ParameterValue> {
        let d = &self.definition;
        let speed = d.step.unwrap_or_else(|| match (d.min, d.max) {
            (Some(a), Some(b)) if b > a => (b - a) / 200.,
            _ => 0.01,
        });
        let range = d.min.unwrap_or(f64::MIN)..=d.max.unwrap_or(f64::MAX);
        let suffix = d
            .unit
            .as_deref()
            .map(|s| format!(" {s}"))
            .unwrap_or_default();
        let value = widgets::number(
            ui,
            n,
            range.clone(),
            speed,
            if d.kind == Kind::Integer { 0 } else { 12 },
            &suffix,
        )?;
        let value = d.snap(value).clamp(*range.start(), *range.end());
        Some(if d.kind == Kind::Integer {
            ParameterValue::Integer(value as i64)
        } else {
            ParameterValue::Number(value)
        })
    }

    fn structured(
        &self,
        ui: &mut Ui,
        current: &ParameterValue,
        zh: bool,
    ) -> Option<ParameterValue> {
        let title = match current {
            ParameterValue::Text(v) if !v.is_empty() => v.clone(),
            ParameterValue::Text(_) => tr(zh, "Edit text"),
            ParameterValue::Order(items) => format!("{} {}", items.len(), tr(zh, "items")),
            ParameterValue::Points(points) => format!("{} {}", points.len(), tr(zh, "points")),
            _ => return None,
        };
        let id = ui.id().with("draft");
        let mut next = None;
        let config = egui::containers::menu::MenuConfig::default()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let (_, popup) = egui::containers::menu::MenuButton::new(title)
            .config(config)
            .ui(ui, |ui| {
                ui.set_min_width(240.);
                let mut draft = ui
                    .data_mut(|data| {
                        let draft = data.get_temp::<ParameterValue>(id);
                        data.remove::<ParameterValue>(id);
                        draft
                    })
                    .unwrap_or_else(|| current.clone());
                match &mut draft {
                    ParameterValue::Text(text) => {
                        widgets::text_field(ui, TextEdit::multiline(text).desired_rows(2));
                        ui.small(format!("{} / {} B", text.len(), Definition::MAX_BYTES));
                    }
                    ParameterValue::Points(points) => edit_curve(ui, points, zh),
                    ParameterValue::Order(items) => edit_order(ui, items, zh),
                    _ => return,
                }
                let valid = self.definition.accepts(&draft);
                if !valid {
                    ui.weak(tr(zh, "Check parameter limits"));
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(valid && draft != *current, Button::new(tr(zh, "Apply")))
                        .clicked()
                    {
                        next = Some(draft);
                        ui.close();
                    } else if ui.button(tr(zh, "Cancel")).clicked() {
                        ui.close();
                    } else {
                        ui.data_mut(|data| data.insert_temp(id, draft));
                    }
                });
            });
        if popup.is_none() {
            ui.data_mut(|d| d.remove::<ParameterValue>(id));
        }
        next
    }
}

fn edit_order(ui: &mut Ui, items: &mut [String], zh: bool) {
    let mut movement = None;
    egui::ScrollArea::vertical()
        .max_height(196.)
        .show(ui, |ui| {
            for (i, item) in items.iter().enumerate() {
                ui.push_id(item, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_sized([136., 20.], Label::new(item).truncate())
                            .on_hover_text(item);
                        if ui.add_enabled(i > 0, Button::new(tr(zh, "Up"))).clicked() {
                            movement = Some((i, i - 1));
                        }
                        if ui
                            .add_enabled(i + 1 < items.len(), Button::new(tr(zh, "Down")))
                            .clicked()
                        {
                            movement = Some((i, i + 1));
                        }
                    });
                });
            }
        });
    if let Some((from, to)) = movement {
        items.swap(from, to);
    }
}

fn edit_curve(ui: &mut Ui, points: &mut Vec<CurvePoint>, zh: bool) {
    ui.weak(tr(zh, "Point ID · X · Y"));
    let mut remove = None;
    let mut add = None;
    let len = points.len();
    egui::ScrollArea::vertical()
        .max_height(196.)
        .show(ui, |ui| {
            for (i, p) in points.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_sized([80., 20.], Label::new(&p.id).truncate())
                        .on_hover_text(&p.id);
                    ui.add_enabled(
                        i > 0 && i + 1 < len,
                        DragValue::new(&mut p.x).range(0.0..=1.0).speed(0.005),
                    );
                    ui.add(DragValue::new(&mut p.y).range(0.0..=1.0).speed(0.005));
                    if i + 1 < len && len < Definition::MAX_POINTS && ui.small_button("+").clicked()
                    {
                        add = Some(i);
                    }
                    if i > 0 && i + 1 < len && ui.small_button("−").clicked() {
                        remove = Some(i);
                    }
                });
            }
        });
    if let Some(i) = remove {
        points.remove(i);
    }
    if let Some(i) = add {
        let id = (1..)
            .map(|n| format!("point{n}"))
            .find(|id| points.iter().all(|p| p.id != *id))
            .unwrap();
        let x = (points[i].x + points[i + 1].x) / 2.;
        let y = (points[i].y + points[i + 1].y) / 2.;
        points.insert(i + 1, CurvePoint { id, x, y });
    }
}

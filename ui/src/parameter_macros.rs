//! A single project macro editor in the Inspector. Parameter rows offer a
//! binding shortcut, using only descriptors supplied by the current catalog.
use crate::{panels::write_parameter, preview, tr, widgets};
use egui::{Button, ComboBox, Id, Slider, TextEdit, Ui, collapsing_header::CollapsingState};
use serde_json::{Value, json};
use velto_protocol::{
    Document, Project, Track,
    media::ClipParameter,
    parameter_macros::{
        MAX_MACROS, MAX_TARGETS, MacroChange, MacroTarget, ParameterMacro, bounds,
        project_definition,
    },
    parameters::{Definition, Kind, Parameter, ParameterValue},
};

fn scope(doc: &Document, project: &Project) -> Id {
    Id::new(("parameter-macros", &doc.file, &project.id))
}

fn request(doc: &Document, change: MacroChange) -> Value {
    json!({"op":"edit_parameter_macro","revision":doc.revision,"change":change})
}

fn add(ui: &mut Ui, doc: &Document, project: &Project, zh: bool) -> Option<Value> {
    let controls = &project.parameter_macros;
    if !ui
        .add_enabled(
            controls.len() < MAX_MACROS,
            Button::new(tr(zh, "Add macro")),
        )
        .clicked()
    {
        return None;
    }
    let id = (1..)
        .map(|n| format!("macro_{}_{n}", doc.revision))
        .find(|id| controls.iter().all(|m| m.id != *id))?;
    let key = scope(doc, project);
    ui.data_mut(|d| d.insert_temp(key, id.clone()));
    ui.data_mut(|d| d.insert_temp(key.with("reveal"), id.clone()));
    let label = tr(zh, "Macro");
    let name = (1..)
        .map(|n| format!("{label} {n}"))
        .find(|name| controls.iter().all(|m| m.name != *name))?;
    Some(request(doc, MacroChange::Add { id, name }))
}

fn bind(
    doc: &Document,
    control: &ParameterMacro,
    address: &str,
    field: &Definition,
    pin: Option<&str>,
) -> Option<Value> {
    let (min, max) = bounds(field)?;
    let target = MacroTarget {
        address: address.into(),
        min,
        max,
        reverse: false,
        binding_id: pin.map(str::to_owned),
    };
    target.map(field, control.value).ok()?;
    Some(request(
        doc,
        MacroChange::Bind {
            id: control.id.clone(),
            address: target.address,
            min,
            max,
            reverse: false,
            binding_id: target.binding_id,
        },
    ))
}

fn unbind(doc: &Document, control: &ParameterMacro, target: &MacroTarget) -> Value {
    request(
        doc,
        MacroChange::Unbind {
            id: control.id.clone(),
            address: target.address.clone(),
        },
    )
}

pub(crate) fn plugin_target(
    ui: &mut Ui,
    doc: &Document,
    address: &str,
    field: &Definition,
    binding_id: Option<&str>,
    zh: bool,
) -> Option<Value> {
    let project = doc.project.as_ref().filter(|_| doc.error.is_none())?;
    let pin = binding_id?;
    bounds(field)?;
    let key = scope(doc, project);
    // Only the presentation uses this data. The engine resolves every endpoint
    // afresh even when the project revision did not change with the grant.
    ui.data_mut(|d| d.insert_temp(key.with((doc.revision, pin)), field.clone()));
    let mut command = None;
    ui.push_id((address, pin, doc.revision), |ui| {
        ui.menu_button(tr(zh, "Macro"), |ui| {
            if let Some(edit) = add(ui, doc, project, zh) {
                command = Some(edit);
                ui.close();
            }
            for control in &project.parameter_macros {
                let current = control
                    .targets
                    .iter()
                    .find(|t| t.binding_id.as_deref() == Some(pin));
                let action = if current.is_some() { "Unbind" } else { "Bind" };
                let label = format!("{} · {}", tr(zh, action), control.name);
                let enabled = current.is_some()
                    || (control.targets.len() < MAX_TARGETS
                        && !control.targets.iter().any(|t| t.address == address));
                if ui
                    .add_enabled(enabled, Button::new(label))
                    .on_hover_text(control.address())
                    .clicked()
                {
                    ui.data_mut(|d| d.insert_temp(key, control.id.clone()));
                    command = match current {
                        Some(target) => Some(unbind(doc, control, target)),
                        None => bind(doc, control, address, field, Some(pin)),
                    };
                    ui.close();
                }
            }
        });
    });
    command
}

fn project_targets(
    ui: &mut Ui,
    doc: &Document,
    project: &Project,
    track: &Track,
    control: &ParameterMacro,
    zh: bool,
) -> Option<Value> {
    let mut command = None;
    ui.menu_button(tr(zh, "Bind track parameter"), |ui| {
        let mut row = |ui: &mut Ui, address: String, label: String| {
            let Some(field) = project_definition(project, &address) else {
                return;
            };
            if bounds(&field).is_none() {
                return;
            }
            let current = control.targets.iter().find(|t| t.address == address);
            let enabled = current.is_some() || control.targets.len() < MAX_TARGETS;
            if ui
                .add_enabled(enabled, Button::new(label).selected(current.is_some()))
                .on_hover_text(&address)
                .clicked()
            {
                command = match current {
                    Some(target) => Some(unbind(doc, control, target)),
                    None => bind(doc, control, &address, &field, None),
                };
                ui.close();
            }
        };
        ui.strong(&track.name);
        for parameter in Parameter::ALL {
            let label = match parameter {
                Parameter::Gain => "Gain",
                Parameter::Pan => "Pan",
                Parameter::Mute => "Mute",
                Parameter::Solo => "Solo",
            };
            row(ui, parameter.address(&track.id), tr(zh, label));
        }
        for send in &track.sends {
            let address = send.address(track);
            row(ui, address.clone(), address);
        }
        for clip in track.clips.iter().filter(|c| c.media.is_some()) {
            ui.menu_button(&clip.id, |ui| {
                for parameter in ClipParameter::ALL {
                    row(ui, parameter.address(&clip.uid), parameter.key().into());
                }
            });
        }
    });
    command
}

/// Retain the scratch value between frames. Only release or an individual
/// keyboard adjustment can send a request. Each revision has its own widget.
fn slider(ui: &mut Ui, current: f64) -> (f64, Option<f64>) {
    let key = ui.id().with("position");
    let previous = ui.data_mut(|d| d.remove_temp::<f64>(key));
    let mut value = previous.unwrap_or(current);
    let response = ui.add(
        Slider::new(&mut value, 0.0..=1.)
            .show_value(false)
            .smart_aim(false),
    );
    if !response.enabled() || ui.input(widgets::pointer_cancelled) {
        if response.dragged() {
            ui.ctx().stop_dragging();
        }
        return (current, None);
    }
    if response.dragged() || response.is_pointer_button_down_on() {
        ui.data_mut(|d| d.insert_temp(key, value));
        return (value, None);
    }
    let finished = if response.drag_stopped() || response.clicked() {
        previous.is_some() || response.changed()
    } else {
        response.changed() && previous.is_none()
    };
    let commit = (finished && value != current).then_some(value);
    (commit.unwrap_or(current), commit)
}

fn mapping(
    ui: &mut Ui,
    doc: &Document,
    control: &ParameterMacro,
    target: &MacroTarget,
    field: Option<&Definition>,
    position: f64,
    zh: bool,
) -> Option<Value> {
    ui.separator();
    ui.label(&target.address);
    let mut command = None;
    ui.horizontal_wrapped(|ui| {
        if ui.small_button(tr(zh, "Unbind")).clicked() {
            command = Some(unbind(doc, control, target));
        }
        if let Some(field) = field
            && let Ok(value) = target.map(field, position)
        {
            let output = match value {
                ParameterValue::Number(n) => format!("{n:.4}"),
                ParameterValue::Text(text) => text,
                other => json!(other).to_string(),
            };
            ui.small(format!(
                "→ {output} {}",
                field.unit.as_deref().unwrap_or("")
            ));
        }
    });
    let Some((field, (lo, hi))) = field.and_then(|f| Some((f, bounds(f)?))) else {
        let (start, end) = if target.reverse {
            (target.max, target.min)
        } else {
            (target.min, target.max)
        };
        ui.small(format!("{start} → {end}"));
        ui.weak(tr(
            zh,
            "Open the bound plug-in parameters to edit this range.",
        ));
        return command;
    };
    let mut next = target.clone();
    ui.horizontal_wrapped(|ui| {
        let discrete = matches!(field.kind, Kind::Integer | Kind::Boolean | Kind::Enum);
        let speed = field
            .step
            .unwrap_or(if discrete { 1. } else { (hi - lo) / 200. });
        if field.kind != Kind::Boolean {
            for (label, endpoint) in [("Minimum", &mut next.min), ("Maximum", &mut next.max)] {
                ui.label(tr(zh, label));
                if let Some(n) = widgets::number(
                    ui,
                    *endpoint,
                    lo..=hi,
                    speed,
                    if discrete { 0 } else { 10 },
                    "",
                ) {
                    *endpoint = field
                        .snap(if discrete { n.round() } else { n })
                        .clamp(lo, hi);
                }
            }
        }
        ui.checkbox(&mut next.reverse, tr(zh, "Reverse"));
    });
    if next != *target && next.map(field, position).is_ok() {
        command = Some(request(
            doc,
            MacroChange::Remap {
                id: control.id.clone(),
                address: target.address.clone(),
                min: next.min,
                max: next.max,
                reverse: next.reverse,
            },
        ));
    }
    command
}

fn editor(
    ui: &mut Ui,
    doc: &Document,
    project: &Project,
    track: &Track,
    control: &ParameterMacro,
    zh: bool,
) -> Option<Value> {
    let key = scope(doc, project);
    let mut command = None;
    let name_key = ui.id().with("name");
    let mut name = ui
        .data(|d| d.get_temp::<String>(name_key))
        .unwrap_or_else(|| control.name.clone());
    ui.horizontal_wrapped(|ui| {
        let response = widgets::text_field(
            ui,
            TextEdit::singleline(&mut name)
                .id(name_key)
                .desired_width(ui.available_width().min(135.)),
        );
        if response.changed() {
            ui.data_mut(|d| d.insert_temp(name_key, name.clone()));
        }
        if ui
            .add_enabled(
                !name.trim().is_empty() && name != control.name && name.len() <= 256,
                Button::new(tr(zh, "Rename")),
            )
            .clicked()
        {
            command = Some(request(
                doc,
                MacroChange::Rename {
                    id: control.id.clone(),
                    name,
                },
            ));
        }
        if ui.small_button(tr(zh, "Delete macro")).clicked() {
            command = Some(request(
                doc,
                MacroChange::Delete {
                    id: control.id.clone(),
                },
            ));
        }
    });
    let value_key = key.with((&control.id, doc.revision));
    let current = preview::get(ui.ctx(), value_key).unwrap_or(control.value);
    let (position, mut changed) = slider(ui, current);
    ui.horizontal_wrapped(|ui| {
        if let Some(n) = widgets::number(ui, position * 100., 0.0..=100., 0.25, 5, " %") {
            changed = Some(n / 100.);
        }
        if ui.small_button(tr(zh, "Apply to targets")).clicked() {
            changed = Some(position);
        }
    });
    if let Some(value) = changed {
        let edit = write_parameter(doc, &control.address(), json!(value));
        preview::stage(
            ui.ctx(),
            value_key,
            &edit,
            preview::Until::Document(doc.revision),
            value,
        );
        command = Some(edit);
    }
    if let Some(edit) = project_targets(ui, doc, project, track, control, zh) {
        command = Some(edit);
    }
    if control.targets.is_empty() {
        ui.weak(tr(
            zh,
            "Bind a track parameter or choose Macro beside a plug-in parameter.",
        ));
    }
    for target in &control.targets {
        let field = match &target.binding_id {
            Some(pin) => ui.data(|d| d.get_temp::<Definition>(key.with((doc.revision, pin)))),
            None => project_definition(project, &target.address),
        };
        let next = ui
            .push_id(&target.address, |ui| {
                mapping(ui, doc, control, target, field.as_ref(), position, zh)
            })
            .inner;
        if next.is_some() {
            command = next;
        }
    }
    command
}

pub(crate) fn show(ui: &mut Ui, doc: &Document, track: &Track, zh: bool) -> Option<Value> {
    let project = doc.project.as_ref().filter(|_| doc.error.is_none())?;
    let key = scope(doc, project);
    let mut command = None;
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), key.with("open"), false);
    let reveal = key.with("reveal");
    if let Some(id) = ui.data(|d| d.get_temp::<String>(reveal))
        && project.parameter_macros.iter().any(|m| m.id == id)
    {
        state.set_open(true);
        ui.data_mut(|d| d.remove::<String>(reveal));
    }
    state
        .show_header(ui, |ui| {
            ui.strong(tr(zh, "Parameter macros"));
            command = add(ui, doc, project, zh);
        })
        .body(|ui| {
            let controls = &project.parameter_macros;
            let selected = ui.data(|d| d.get_temp::<String>(key));
            let Some(mut control) = controls
                .iter()
                .find(|m| Some(&m.id) == selected.as_ref())
                .or_else(|| controls.first())
            else {
                ui.weak(tr(zh, "Add a macro to control several parameters."));
                return;
            };
            widgets::dropdown(
                ui,
                ComboBox::from_id_salt("macro")
                    .selected_text(&control.name)
                    .width(ui.available_width()),
                |ui| {
                    for item in controls {
                        if ui
                            .selectable_label(control.id == item.id, &item.name)
                            .on_hover_text(item.address())
                            .clicked()
                        {
                            control = item;
                            ui.data_mut(|d| d.insert_temp(key, item.id.clone()));
                        }
                    }
                },
            );
            let edit = ui
                .push_id((doc.revision, &control.id), |ui| {
                    editor(ui, doc, project, track, control, zh)
                })
                .inner;
            if edit.is_some() {
                command = edit;
            }
        });
    command
}

#[cfg(test)]
mod tests;

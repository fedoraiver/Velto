use crate::{
    plugins::placement::{self, Index, Target, Version},
    theme::Theme,
    tr,
    widgets::{Control, UiPath},
};
use egui::{CollapsingHeader, PointerButton, Popup, Response, TextEdit, Ui};
use serde_json::{Value, json};
use std::collections::HashMap;
use velto_protocol::{Document, Status, plugins::PluginRole};

#[cfg(test)]
mod tests;

pub(super) fn draw(
    ui: &mut Ui,
    doc: &Document,
    status: &Status,
    zh: bool,
    theme: &Theme,
    online: bool,
) -> Option<Value> {
    CollapsingHeader::new(tr(zh, "Plug-ins"))
        .id_salt("browser_plugins")
        .show(ui, |ui| {
            let index = placement::index(ui.ctx()).unwrap_or_default();
            draw_catalog(ui, doc, status, zh, theme, online, &index)
        })
        .body_returned
        .flatten()
}

fn draw_catalog(
    ui: &mut Ui,
    doc: &Document,
    status: &Status,
    zh: bool,
    theme: &Theme,
    online: bool,
    index: &Index,
) -> Option<Value> {
    let catalog = &index.catalog;
    let valid_project = doc.project.as_ref().filter(|_| doc.error.is_none());
    let ready = online && valid_project.is_some();
    let refresh = ui
        .add_enabled(ready, Control::new(theme, &tr(zh, "Refresh list")))
        .clicked();
    let mut request = refresh.then(|| json!({"op":"list_plugins"}));
    if !online {
        ui.weak(tr(zh, "Waiting for engine"));
    } else if valid_project.is_none() {
        ui.weak(tr(zh, "Fix project errors to use the plug-in catalog."));
    }
    if let Some(error) = &catalog.error {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            crate::plugins::folder_error(error),
        );
    }
    if catalog.busy {
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            ui.weak(tr(zh, "Updating the plug-in catalog…"));
        });
    }
    if !catalog.discovered && !catalog.busy {
        ui.weak(tr(zh, "Use Settings → Plug-ins to discover processors."));
    }

    let query_id = ui.id().with("plugin_search");
    let mut query = ui.data_mut(|data| data.get_temp::<String>(query_id).unwrap_or_default());
    if ui
        .add(
            TextEdit::singleline(&mut query)
                .desired_width(ui.available_width())
                .hint_text(tr(zh, "Find name, path or class ID")),
        )
        .changed()
    {
        ui.data_mut(|data| data.insert_temp(query_id, query.clone()));
    }
    let filter = query.trim().to_lowercase();
    let selected_track = status.track.as_deref().and_then(|id| {
        valid_project.and_then(|project| project.tracks.iter().find(|track| track.id == id))
    });
    let can_place = ready && catalog.discovered && !catalog.busy && catalog.error.is_none();
    let class_rows = index.rows(ui, &filter);
    let mut labels = HashMap::new();
    for version in &class_rows {
        let key = (
            version.class.role,
            &version.class.name,
            version.module.format,
        );
        *labels.entry(key).or_insert(0) += 1;
    }
    let mut found = false;
    for (role, heading) in [
        (PluginRole::Instrument, "Instruments"),
        (PluginRole::Effect, "Effects"),
        (PluginRole::Unknown, "Unknown plug-in type"),
    ] {
        let mut rows = class_rows
            .iter()
            .filter(|row| row.class.role == role)
            .peekable();
        if rows.peek().is_none() {
            continue;
        }
        found = true;
        ui.strong(tr(zh, heading));
        for version in rows {
            let (module, class) = (version.module, version.class);
            let draggable = role != PluginRole::Unknown;
            let enabled =
                can_place && version.problem.is_none() && (draggable || selected_track.is_some());
            let duplicate_label = labels[&(role, &class.name, module.format)] > 1;
            let row = version.show(ui, zh, |ui| {
                row(ui, theme, version, doc, zh, enabled, duplicate_label)
            });
            version.show_guidance(ui, zh);
            let Some(project) = valid_project.filter(|_| enabled) else {
                continue;
            };
            let payload = || version.payload(doc.revision, &project.id);
            if draggable && row.drag_started_by(PointerButton::Primary) {
                if let Some(payload) = payload() {
                    row.dnd_set_drag_payload(payload);
                }
                continue;
            }
            if let Some(track) = selected_track {
                let place = crate::mouse::hit(
                    &row,
                    crate::mouse::Target::PluginCatalog,
                    (
                        &track.id,
                        module.format,
                        &module.id,
                        &class.cid,
                        &module.fingerprint,
                    ),
                    json!({"track":track.id,"module_id":module.id,"class_id":class.cid}),
                );
                let target = match role {
                    PluginRole::Unknown => unknown_target(&row, &track.id, zh, place),
                    PluginRole::Instrument => place.then_some(Target::Instrument),
                    PluginRole::Effect => place.then_some(Target::Effect(None)),
                };
                if let Some(target) = target
                    && let Some(payload) = payload()
                    && let Some(command) = placement::place(ui, doc, track, target, payload, zh)
                {
                    request = Some(command);
                }
            }
        }
    }
    if !found && catalog.discovered && !catalog.busy {
        ui.weak(tr(zh, "No matching plug-ins"));
    }
    index.failures(ui, &filter, zh);
    request
}

fn row(
    ui: &mut Ui,
    theme: &Theme,
    version: &Version<'_>,
    doc: &Document,
    zh: bool,
    enabled: bool,
    duplicate_label: bool,
) -> Response {
    let (module, class) = (version.module, version.class);
    let draggable = class.role != PluginRole::Unknown;
    let format = module.format.key().to_ascii_uppercase();
    let mut label = format!("{} · {format}", class.name);
    if duplicate_label {
        label.push_str(&format!(" · {} · {}", class.vendor, class.cid));
    }
    let title = version
        .reason(zh)
        .map(|reason| format!("! {label} · {reason}"));
    let id = ui.id().with((
        &doc.file,
        doc.project.as_ref().map(|project| &project.id),
        doc.revision,
        module.format,
        &module.id,
        &module.fingerprint,
        &class.cid,
    ));
    let control = Control::new(theme, title.as_deref().unwrap_or(&label))
        .id(id)
        .row(false);
    let response = ui.add_enabled(
        enabled,
        if draggable {
            control.draggable()
        } else {
            control
        },
    );
    let hint = || {
        format!(
            "{}\n{}\n{}\n{}\n{}",
            title.as_deref().unwrap_or(&label),
            class.vendor,
            class.cid,
            UiPath::new(&module.path),
            version.details(zh)
        )
    };
    if enabled {
        response.on_hover_ui(|ui| {
            ui.label(hint());
            ui.weak(tr(
                zh,
                if draggable {
                    "Drag to a compatible slot or use the Add plug-in to selected track gesture."
                } else {
                    "Choose an instrument or effect slot when adding this plug-in."
                },
            ));
        })
    } else {
        response.on_disabled_hover_text(hint())
    }
}

fn unknown_target(
    row: &Response,
    track_id: &str,
    zh: bool,
    place: bool,
) -> Option<Target<'static>> {
    let id = row.id.with(("unknown_plugin_target", track_id));
    Popup::from_response(row)
        .id(id)
        .open_memory(place.then_some(egui::SetOpenCommand::Bool(true)))
        .show(|ui| {
            if ui.button(tr(zh, "Place as instrument")).clicked() {
                Some(Target::Instrument)
            } else if ui.button(tr(zh, "Append as effect")).clicked() {
                Some(Target::Effect(None))
            } else {
                None
            }
        })
        .and_then(|popup| popup.inner)
}

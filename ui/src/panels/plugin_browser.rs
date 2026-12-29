use crate::{
    plugins::placement::{self, Payload, Target},
    theme::Theme,
    tr,
    widgets::Control,
};
use egui::{CollapsingHeader, PointerButton, Popup, Response, TextEdit, Ui};
use serde_json::{Value, json};
use velto_protocol::{
    Document, Status,
    plugins::{PluginCatalog, PluginClass, PluginModule, PluginRole},
};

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
            let catalog = placement::catalog(ui.ctx());
            draw_catalog(ui, doc, status, zh, theme, online, &catalog)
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
    catalog: &PluginCatalog,
) -> Option<Value> {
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
        ui.colored_label(ui.visuals().warn_fg_color, error);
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
    let matches = |value: &str| filter.is_empty() || value.to_lowercase().contains(&filter);
    let selected_track = status.track.as_deref().and_then(|id| {
        valid_project.and_then(|project| project.tracks.iter().find(|track| track.id == id))
    });
    let can_place = ready && catalog.discovered && !catalog.busy && catalog.error.is_none();
    let class_rows = catalog.modules.iter().flat_map(|module| {
        let path_matches = matches(&module.path);
        module
            .classes
            .iter()
            .filter(move |class| {
                path_matches
                    || matches(&class.name)
                    || matches(&class.vendor)
                    || matches(&class.cid)
            })
            .map(move |class| (module, class))
    });
    let mut found = false;
    for (role, heading) in [
        (PluginRole::Instrument, "Instruments"),
        (PluginRole::Effect, "Effects"),
        (PluginRole::Unknown, "Unknown plug-in type"),
    ] {
        let mut rows = class_rows
            .clone()
            .filter(|(_, class)| class.role == role)
            .peekable();
        if rows.peek().is_none() {
            continue;
        }
        found = true;
        ui.strong(tr(zh, heading));
        for (module, class) in rows {
            let placeable = valid_project
                .filter(|_| can_place)
                .zip(valid_fingerprint(module, class));
            let draggable = role != PluginRole::Unknown;
            let enabled = placeable.is_some() && (draggable || selected_track.is_some());
            let row = row(ui, theme, module, class, doc, zh, enabled, draggable);
            let Some((project, fingerprint)) = placeable else {
                continue;
            };
            let payload = || Payload {
                format: module.format,
                class_id: class.cid.clone(),
                fingerprint: fingerprint.to_owned(),
                revision: doc.revision,
                project_id: project.id.clone(),
            };
            if draggable && row.drag_started_by(PointerButton::Primary) {
                row.dnd_set_drag_payload(payload());
                continue;
            }
            if let Some(track) = selected_track {
                let place = crate::mouse::hit(
                    &row,
                    crate::mouse::Target::PluginCatalog,
                    (&track.id, &class.cid, fingerprint),
                    json!({"track":track.id,"module_id":module.id,"class_id":class.cid}),
                );
                let target = match role {
                    PluginRole::Unknown => unknown_target(ui, &row, &track.id, zh, place),
                    PluginRole::Instrument => place.then_some(Target::Instrument),
                    PluginRole::Effect => place.then_some(Target::Effect(None)),
                };
                if let Some(target) = target
                    && let Some(command) = placement::place(ui, doc, track, target, payload(), zh)
                {
                    request = Some(command);
                }
            }
        }
    }
    if !found && catalog.discovered && !catalog.busy {
        ui.weak(tr(zh, "No matching plug-ins"));
    }
    request
}

fn valid_fingerprint<'a>(module: &'a PluginModule, class: &PluginClass) -> Option<&'a str> {
    module.fingerprint.as_deref().filter(|fingerprint| {
        module.error.is_none()
            && module.format.valid_id(&class.cid)
            && fingerprint.len() == 64
            && fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn row(
    ui: &mut Ui,
    theme: &Theme,
    module: &PluginModule,
    class: &PluginClass,
    doc: &Document,
    zh: bool,
    enabled: bool,
    draggable: bool,
) -> Response {
    let format = module.format.key().to_ascii_uppercase();
    let label = format!("{} · {format}", class.name);
    let id = ui.id().with((
        &doc.file,
        doc.project.as_ref().map(|project| &project.id),
        doc.revision,
        module.format,
        &module.id,
        &module.fingerprint,
        &class.cid,
    ));
    let control = Control::new(theme, &label).id(id).row(false);
    let hint = format!(
        "{label}\n{}\n{}\n{}\n{}",
        class.vendor,
        class.cid,
        module.path,
        tr(
            zh,
            if draggable {
                "Drag to a compatible slot or use the Add plug-in to selected track gesture."
            } else {
                "Choose an instrument or effect slot when adding this plug-in."
            }
        )
    );
    let response = ui.add_enabled(
        enabled,
        if draggable {
            control.draggable()
        } else {
            control
        },
    );
    if enabled {
        response.on_hover_text(hint)
    } else {
        response.on_disabled_hover_text(module.error.as_deref().unwrap_or(&module.path))
    }
}

fn unknown_target(
    ui: &Ui,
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

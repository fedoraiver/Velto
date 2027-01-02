use super::*;
use crate::widgets::{Control, dropdown};
use egui::{Button, CollapsingHeader, ComboBox, ScrollArea};
use serde_json::json;

#[cfg(test)]
mod tests;

fn label(format: PluginFormat) -> &'static str {
    match format {
        PluginFormat::Auv2 => "AUv2",
        PluginFormat::Auv3 => "AUv3",
        PluginFormat::Clap => "CLAP",
        PluginFormat::Vst2 => "VST2",
        PluginFormat::Vst3 => "VST3",
    }
}

pub(crate) fn format_priority(ui: &mut Ui, desktop: &mut crate::Desktop, zh: bool) {
    let current = format_order(desktop);
    let count = if PluginFormat::Auv2.can_add() { 5 } else { 3 };
    ui.horizontal_wrapped(|ui| {
        let name = ui.label(tr(zh, "Format priority"));
        let mut selected = current;
        for (rank, format) in current.into_iter().take(count).enumerate() {
            let combo = ComboBox::from_id_salt(("plugin-format-order", rank))
                .width(88.)
                .selected_text(format!("{} · {}", rank + 1, label(format)));
            dropdown(ui, combo, |ui| {
                for (from, candidate) in current.into_iter().take(count).enumerate() {
                    if ui
                        .selectable_label(format == candidate, label(candidate))
                        .clicked()
                    {
                        if from < rank {
                            selected[from..=rank].rotate_left(1);
                        } else {
                            selected[rank..=from].rotate_right(1);
                        }
                        ui.close();
                    }
                }
            })
            .labelled_by(name.id);
        }
        let reset = ui
            .add(Control::new(&desktop.theme, &tr(zh, "Reset order")))
            .clicked();
        if reset || selected != current {
            let order = if reset { PRIORITY } else { selected };
            desktop
                .extra
                .insert("plugin_format_order".into(), json!(order[..count]));
        }
    });
    ui.weak(tr(
        zh,
        "New devices use the first available format. Existing devices keep their format.",
    ));
}

pub(in crate::plugins) fn settings(
    ui: &mut Ui,
    desktop: &mut crate::Desktop,
    catalog: &PluginCatalog,
    zh: bool,
) {
    format_priority(ui, desktop, zh);
    CollapsingHeader::new(tr(zh, "Group plug-in formats"))
        .id_salt("plugin-products")
        .show(ui, |ui| {
            ui.label(tr(zh, "Link only matching product versions. This changes new choices only. Existing devices keep their original format."));
            let current = desktop.extra.get("plugin_products");
            if current.is_some_and(|value| !value.is_array()) {
                ui.weak(tr(zh, "Invalid plug-in format mappings."));
                if ui.button(tr(zh, "Clear mappings")).clicked() {
                    desktop.extra.remove("plugin_products");
                }
                return;
            }
            let mut remove = None;
            let mut add = None;
            ScrollArea::vertical().max_height(220.).show(ui, |ui| {
                for (i, row) in current.and_then(Value::as_array).into_iter().flatten().enumerate() {
                    if ui.push_id(("saved", i, row.to_string()), |ui| saved(ui, row, zh)).inner {
                        remove = Some(i);
                    }
                }
                if !catalog.discovered || catalog.busy || catalog.error.is_some() {
                    ui.weak(tr(zh, "Use Settings → Plug-ins to discover processors."));
                    return;
                }
                let claimed = mappings(current).flat_map(|m| m.ids).collect();
                let suggestions = suggestions(catalog, &claimed);
                if suggestions.is_empty() {
                    ui.weak(tr(zh, "No other matching plug-in formats."));
                }
                for ((name, vendor, role), entries) in suggestions {
                    let role_label = tr(zh, if role == PluginRole::Instrument { "Instrument" } else { "Effect" });
                    let ids = CollapsingHeader::new(format!("{name} · {vendor} · {role_label}"))
                        .id_salt((name, vendor, role))
                        .show(ui, |ui| select_ids(ui, catalog, entries, zh))
                        .body_returned.flatten();
                    if let Some(ids) = ids {
                        add = Some(Mapping {name: name.to_owned(), vendor: vendor.to_owned(), role, ids});
                    }
                }
            });
            if let Some(i) = remove {
                if let Some(rows) = desktop.extra.get_mut("plugin_products").and_then(Value::as_array_mut) {
                    rows.remove(i);
                }
            } else if let Some(mapping) = add {
                let rows = desktop.extra.entry("plugin_products".into()).or_insert_with(|| json!([]));
                if let Some(rows) = rows.as_array_mut() {
                    rows.push(json!(mapping));
                }
            }
        });
}

fn saved(ui: &mut Ui, row: &Value, zh: bool) -> bool {
    if let Some(mapping) = serde_json::from_value::<Mapping>(row.clone())
        .ok()
        .filter(Mapping::valid)
    {
        ui.strong(format!("{} · {}", mapping.name, mapping.vendor));
        for format in PRIORITY.into_iter().filter(|format| format.can_add()) {
            if let Some(cid) = mapping.ids.get(&format) {
                ui.label(format!("{} · {cid}", label(format)));
            }
        }
    } else {
        ui.weak(tr(zh, "Invalid plug-in format mappings."));
    }
    let remove = ui.small_button(tr(zh, "Remove mapping")).clicked();
    ui.separator();
    remove
}

type Suggestion<'a> = ((&'a str, &'a str, PluginRole), Vec<Position>);

// Matching metadata only narrows the choices in this editor. It never
// creates an association without explicit ID selection.
fn suggestions<'a>(catalog: &'a PluginCatalog, claimed: &HashSet<Key>) -> Vec<Suggestion<'a>> {
    let mut sets = HashMap::new();
    for ((format, cid), pos) in unique_ids(catalog) {
        let Some((i, j)) = pos else { continue };
        let class = &catalog.modules[i].classes[j];
        if !format.valid_id(&cid)
            || class.role == PluginRole::Unknown
            || class.vendor.trim().is_empty()
            || class.name.trim().is_empty()
            || claimed.contains(&(format, cid))
        {
            continue;
        }
        let key = (class.name.as_str(), class.vendor.as_str(), class.role);
        sets.entry(key).or_insert_with(Vec::new).push((i, j));
    }
    let mut sets: Vec<_> = sets
        .into_iter()
        .filter(|(_, entries)| {
            let first = catalog.modules[entries[0].0].format;
            entries
                .iter()
                .any(|&(i, _)| catalog.modules[i].format != first)
        })
        .collect();
    sets.sort_by_key(|&((name, vendor, role), _)| (name, vendor, role == PluginRole::Instrument));
    sets
}

fn select_ids(
    ui: &mut Ui,
    catalog: &PluginCatalog,
    mut entries: Vec<Position>,
    zh: bool,
) -> Option<HashMap<PluginFormat, String>> {
    entries.sort_unstable();
    let mut selected = HashMap::new();
    let mut conflict = false;
    for (i, j) in entries {
        let module = &catalog.modules[i];
        let class = &module.classes[j];
        let format = module.format;
        let id = ui.id().with((format, &class.cid, &module.fingerprint));
        let mut on = ui
            .data(|data| data.get_temp::<bool>(id))
            .unwrap_or_default();
        let label = format!("{} · {}", label(format), class.cid);
        if ui
            .push_id(id, |ui| ui.checkbox(&mut on, label))
            .inner
            .on_hover_text(crate::widgets::display_path(&module.path))
            .changed()
        {
            ui.data_mut(|data| data.insert_temp(id, on));
        }
        if on && selected.insert(format, class.cid.clone()).is_some() {
            conflict = true;
        }
    }
    if conflict {
        ui.weak(tr(zh, "Select only one class per format."));
    }
    ui.add_enabled(
        !conflict && selected.len() >= 2,
        Button::new(tr(zh, "Link selected formats")),
    )
    .clicked()
    .then_some(selected)
}

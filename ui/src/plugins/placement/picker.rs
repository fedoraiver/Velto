use super::*;
use egui::{Button, Popup, RichText, ScrollArea, TextEdit, vec2};

pub(crate) fn slot(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    target: Target<'_>,
    zh: bool,
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let t = |key| tr(zh, key);
    let title = match target {
        Target::Instrument => "Instrument",
        Target::Effect(None) => "Add effect",
        Target::Effect(Some(_)) => "Effect",
    };
    let Some(index) = index(ui.ctx()).filter(|_| doc.error.is_none()) else {
        ui.add_enabled(false, Button::new(t(title)).small().truncate())
            .on_disabled_hover_text(t("Connect to the engine and fix any project errors first."));
        return None;
    };
    let part = matches!(target, Target::Instrument)
        .then(|| {
            project
                .instrument_parts
                .iter()
                .find(|p| p.track == track.id)
        })
        .flatten();
    let device = if let Some(part) = part {
        project
            .plugin_devices()
            .find(|(_, _, _, d)| d.instance_id == part.instance)
            .map(|row| row.3)
    } else {
        current(&index, track, target)
    };
    let label = if let Some(part) = part {
        format!("{} · {}", t("Shared instrument"), part.name)
    } else if let Some(d) = device {
        let class = index.device(d);
        let name = class.map_or(d.instance_id.as_str(), |c| c.name.as_str());
        if class.is_none_or(|c| matches!(c.role, PluginRole::Unknown)) {
            format!("? {name}")
        } else {
            name.to_owned()
        }
    } else {
        t(title)
    };
    let key = (
        "plugin-slot",
        &doc.file,
        &project.id,
        doc.revision,
        &track.id,
        target,
    );
    let response = ui
        .push_id(key, |ui| {
            let height = ui
                .available_height()
                .min(ui.spacing().interact_size.y)
                .max(14.);
            let size = vec2(ui.available_width().clamp(1., 240.), height);
            ui.spacing_mut().button_padding = vec2(3., 1.);
            ui.add(
                Button::new(RichText::new(&label).small())
                    .small()
                    .min_size(size)
                    .truncate()
                    .right_text("▾"),
            )
        })
        .inner;
    let mut hint = format!("{} · {}", track.name, t(title));
    if let Some(d) = device {
        hint.push_str(&format!(
            "\n{label}\n{} · {}\n{}",
            d.format.key().to_ascii_uppercase(),
            d.instance_id,
            d.class_id
        ));
        if matches!(index.role(d), PluginRole::Unknown) {
            hint.push_str(&format!("\n{}", t("Unknown plug-in type")));
        }
        if open_editor(&response, doc, track, &d.instance_id) {
            Popup::close_id(ui.ctx(), Popup::default_response_id(&response));
            return None;
        }
    }
    let response = response.on_hover_text(hint);
    if !response.enabled() {
        return None;
    }
    if let Some(payload) = response.dnd_hover_payload::<Payload>() {
        let color = if check(&index, doc, &track.id, target, &payload).is_ok() {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().warn_fg_color
        };
        ui.painter()
            .rect_stroke(response.rect, 3, (2., color), egui::StrokeKind::Inside);
        if let Some(payload) = response.dnd_release_payload::<Payload>() {
            return place(ui, doc, track, target, (*payload).clone(), zh);
        }
    }
    let screen = ui.ctx().content_rect();
    let width = (screen.width() - 32.).clamp(150., 320.);
    // A constrained popup can slide back over its button and take the second click.
    let above = response.rect.top() - screen.top();
    let below = screen.bottom() - response.rect.bottom();
    let margin = egui::Frame::popup(ui.style()).total_margin().sum().y;
    let room = (above.max(below) - margin).max(0.);
    let mut popup = Popup::from_toggle_button_response(&response).width(width);
    if above > below {
        popup = popup.align(egui::RectAlign::TOP_START);
    }
    popup
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(width);
            ScrollArea::vertical()
                // The area starts with its previous size. Use the room at the anchor
                // so a short frame cannot clip a larger list on the next frame.
                .min_scrolled_height(room)
                .max_height(room)
                .show(ui, |ui| {
                    // Keep the filter visible while the list scrolls whenever it fits.
                    ui.set_max_height(room);
                    ui.strong(format!("{} · {}", track.name, t(title)));
                    if part.is_some() || device.is_some_and(|d| shared(project, &d.instance_id)) {
                        ui.label(t(SHARED));
                        return None;
                    }
                    if ui.small_button(t("Refresh list")).clicked() {
                        return Some(json!({"op":"list_plugins"}));
                    }
                    if let Some(error) = &index.catalog.error {
                        ui.colored_label(ui.visuals().warn_fg_color, error);
                        return None;
                    }
                    if index.catalog.busy {
                        ui.spinner();
                        return None;
                    }
                    if !index.catalog.discovered || index.classes.is_empty() {
                        ui.label(t("Use Settings → Plug-ins to discover processors."));
                        return None;
                    }
                    let payload = choose(ui, &index, target, doc.revision, &project.id, zh)?;
                    ui.close();
                    place(ui, doc, track, target, payload, zh)
                })
                .inner
        })
        .and_then(|r| r.inner)
}

fn choose(
    ui: &mut Ui,
    index: &Index,
    target: Target<'_>,
    revision: u64,
    project_id: &str,
    zh: bool,
) -> Option<Payload> {
    let id = ui.id().with("filter");
    let mut query = ui
        .data_mut(|d| d.remove_temp::<String>(id))
        .unwrap_or_default();
    ui.add(
        TextEdit::singleline(&mut query)
            .hint_text(tr(zh, "Find name, path or class ID"))
            .desired_width(ui.available_width()),
    );
    let needle = query.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(id, query));
    let mut rows = Vec::new();
    let mut eligible = 0;
    for module in &index.catalog.modules {
        let Some(hash) = &module.fingerprint else {
            continue;
        };
        if module.error.is_some() {
            continue;
        }
        let all = needle.is_empty() || module.path.to_lowercase().contains(&needle);
        for class in &module.classes {
            if !accepts(target, &class.role)
                || index.find(module.format, &class.cid, hash).is_none()
            {
                continue;
            }
            eligible += 1;
            if all
                || [&class.name, &class.vendor, &class.cid]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&needle))
            {
                rows.push((module, class, hash));
            }
        }
    }
    let height = ui.spacing().interact_size.y;
    let gap = ui.spacing().item_spacing.y;
    let list_height = ((height + gap) * eligible.max(1) as f32 - gap)
        .min(ui.available_height().clamp(height, 240.));
    let mut choice = None;
    ScrollArea::vertical()
        .min_scrolled_height(list_height)
        .max_height(list_height)
        .auto_shrink([true, false])
        .show_rows(ui, height, rows.len().max(1), |ui, range| {
            if rows.is_empty() {
                ui.weak(tr(zh, "No matching plug-ins"));
                return;
            }
            for &(module, class, hash) in &rows[range] {
                let format = module.format.key().to_ascii_uppercase();
                let role = if matches!(class.role, PluginRole::Unknown) {
                    format!(" · {}", tr(zh, "Unknown plug-in type"))
                } else {
                    String::new()
                };
                let label = format!("{format}{role} · {} · {}", class.name, class.vendor);
                let clicked = ui
                    .push_id((module.format, &class.cid, hash), |ui| {
                        ui.add_sized(
                            [ui.available_width(), height],
                            Button::new(label).truncate(),
                        )
                        .on_hover_text(format!("{}\n{}\n{}", class.name, class.cid, module.path))
                        .clicked()
                    })
                    .inner;
                if clicked {
                    choice = Some(Payload {
                        format: module.format,
                        class_id: class.cid.clone(),
                        fingerprint: hash.clone(),
                        revision,
                        project_id: project_id.to_owned(),
                    });
                }
            }
        });
    choice
}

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
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            crate::plugins::folder_error(error),
                        );
                        return None;
                    }
                    if index.catalog.busy {
                        ui.spinner();
                        return None;
                    }
                    if !index.catalog.discovered || index.catalog.modules.is_empty() {
                        ui.label(t("Use Settings → Plug-ins to discover processors."));
                        return None;
                    }
                    let (_, payload) = choose(ui, doc, track, &[target], false, zh)?;
                    ui.close();
                    place(ui, doc, track, target, payload, zh)
                })
                .inner
        })
        .and_then(|r| r.inner)
}

pub(in crate::plugins) fn choose<'a>(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    targets: &[Target<'a>],
    inspector: bool,
    zh: bool,
) -> Option<(Target<'a>, Payload)> {
    let index = index(ui.ctx())?;
    let project = doc.project.as_ref()?;
    let catalog = &index.catalog;
    if !catalog.discovered || catalog.busy || catalog.error.is_some() {
        return None;
    }
    if inspector {
        ui.set_width((ui.ctx().content_rect().width() - 32.).clamp(150., 320.));
    }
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
    for version in index.rows(ui, &needle) {
        for &target in targets {
            if accepts(target, &version.class.role) {
                rows.push((target, version));
            }
        }
    }
    // Size the popup from the unfiltered inventory so typing cannot shrink
    // its viewport permanently when the anchor is close to the screen edge.
    let eligible = catalog
        .modules
        .iter()
        .flat_map(|m| &m.classes)
        .map(|class| targets.iter().filter(|&&t| accepts(t, &class.role)).count())
        .sum::<usize>();
    let height = ui.spacing().interact_size.y;
    let gap = ui.spacing().item_spacing.y;
    let limit = if inspector { 170. } else { 240. };
    let list_height = ((height + gap) * eligible.max(1) as f32 - gap)
        .min(ui.available_height().clamp(height, limit));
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
            for &(target, version) in &rows[range] {
                let (module, class) = (version.module, version.class);
                let format = module.format.key().to_ascii_uppercase();
                let mut label = format!("{format} · {} · {}", class.name, class.vendor);
                if class.role == PluginRole::Unknown {
                    let role = if inspector {
                        match target {
                            Target::Instrument => "Use as instrument",
                            Target::Effect(_) => "Use as effect",
                        }
                    } else {
                        "Unknown plug-in type"
                    };
                    label.push_str(&format!(" · {}", tr(zh, role)));
                }
                let hint = format!(
                    "{label}\n{}\n{}\n{}",
                    class.cid,
                    crate::widgets::UiPath::new(&module.path),
                    version.details(zh)
                );
                if let Some(reason) = version.reason(zh) {
                    label = format!("! {label} · {reason}");
                }
                let key = (
                    &doc.file,
                    &project.id,
                    doc.revision,
                    &track.id,
                    target,
                    module.format,
                    &module.id,
                    &class.cid,
                    &module.fingerprint,
                );
                let clicked = ui
                    .push_id(key, |ui| {
                        version.show(ui, zh, |ui| {
                            let button = Button::new(label)
                                .min_size(vec2(ui.available_width(), height))
                                .truncate();
                            ui.add_enabled(version.problem.is_none(), button)
                                .on_hover_text(&hint)
                                .on_disabled_hover_text(hint)
                                .clicked()
                        })
                    })
                    .inner;
                if clicked && let Some(payload) = version.payload(doc.revision, &project.id) {
                    choice = Some((target, payload));
                }
            }
        });
    index.failures(ui, &needle, zh);
    choice
}

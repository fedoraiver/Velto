use super::*;
use crate::actions::Binding;
use egui::{ComboBox, DragValue, TextEdit, Ui};
use velto_protocol::keyboard;

pub(crate) fn editor(ui: &mut Ui, desktop: &mut Desktop, zh: bool) {
    ui.collapsing(tr(zh, "Zoom and pan gestures"), |ui| {
        let t = |s: &str| tr(zh, s);
        ui.label(t(
            "These gestures apply across presets. Set zoom shortcuts in Keyboard & Layers.",
        ));
        ui.label(t(
            "Higher priority wins. Later rows win ties. Use panel and mouseTarget in conditions.",
        ));
        ui.weak("panel == piano && mouseTarget == content");
        ui.collapsing(t("Effective gestures"), |ui| preview(ui, zh));

        // Keep incomplete conditions out of autosave. A settings reload from
        // another window invalidates a draft based on a different list.
        let id = ui.id().with("zoom_draft");
        let saved = &mut desktop.zoom_bindings;
        let mut rows = ui
            .data_mut(|data| data.remove_temp::<(Keymap, Keymap)>(id))
            .filter(|(base, _)| base == saved)
            .map_or_else(|| saved.clone(), |(_, draft)| draft);
        ui.horizontal_wrapped(|ui| {
            ui.menu_button(t("Add gesture"), |ui| {
                for mut row in zoom::defaults() {
                    let label = format!(
                        "{}   {}",
                        gesture_name(zoom::parse(&row.key).unwrap(), zh),
                        title(&row, zh)
                    );
                    if ui.button(label).clicked() {
                        row.id = keyboard::next_id(&rows);
                        rows.push(row);
                        ui.close();
                    }
                }
            });
            if ui.button(t("Clear gestures")).clicked() {
                rows.clear();
            }
            if ui.button(t("Reset gestures")).clicked() {
                rows = zoom::defaults();
            }
        });
        let mut remove = None;
        for (index, row) in rows.iter_mut().enumerate() {
            ui.push_id(row.id.clone(), |ui| {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut row.enabled, "")
                        .on_hover_text(t("Enabled"));
                    gesture(ui, row, zh);
                    if ui.small_button(t("Remove")).clicked() {
                        remove = Some(index);
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let input = zoom::parse(&row.key).unwrap().input;
                    ComboBox::from_id_salt("command")
                        .selected_text(title(row, zh))
                        .show_ui(ui, |ui| {
                            for &(op, id, name) in zoom::COMMANDS {
                                if op.accepts(input) {
                                    ui.selectable_value(&mut row.command, id.into(), t(name))
                                        .on_hover_text(id);
                                }
                            }
                        })
                        .response
                        .on_hover_text(&row.command);
                    ui.label(t("Priority"));
                    ui.add(DragValue::new(&mut row.priority));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("when");
                    ui.add(TextEdit::singleline(&mut row.when).desired_width(280.));
                });
            });
        }
        if let Some(index) = remove {
            rows.remove(index);
        }
        if rows != *saved {
            if let Err(error) = zoom::validate(&mut rows) {
                ui.colored_label(ui.visuals().warn_fg_color, error);
                if !ui.button(t("Discard changes")).clicked() {
                    ui.data_mut(|data| data.insert_temp(id, (saved.clone(), rows)));
                }
            } else {
                *saved = rows;
            }
        }
    });
}

fn title(row: &Binding, zh: bool) -> String {
    let entry = zoom::COMMANDS.iter().find(|c| c.1 == row.command).unwrap();
    tr(zh, entry.2)
}

fn gesture(ui: &mut Ui, row: &mut Binding, zh: bool) {
    let original = zoom::parse(&row.key).unwrap();
    let mut g = original;
    let current = zoom::INPUTS.iter().find(|i| i.0 == g.input).unwrap();
    ComboBox::from_id_salt("input")
        .selected_text(tr(zh, current.2))
        .show_ui(ui, |ui| {
            for &(input, _, label) in zoom::INPUTS {
                ui.selectable_value(&mut g.input, input, tr(zh, label));
            }
        })
        .response
        .on_hover_text(&row.key);
    let m = &mut g.modifiers;
    ui.checkbox(&mut m.ctrl, "Ctrl");
    ui.checkbox(&mut m.alt, "Alt");
    ui.checkbox(&mut m.shift, "Shift");
    if g != original {
        let input = zoom::INPUTS.iter().find(|i| i.0 == g.input).unwrap().1;
        row.key = format!(
            "{}{}{}{}",
            if g.modifiers.ctrl { "ctrl+" } else { "" },
            if g.modifiers.alt { "alt+" } else { "" },
            if g.modifiers.shift { "shift+" } else { "" },
            input
        );
        let mut allowed = zoom::COMMANDS.iter().filter(|c| c.0.accepts(g.input));
        if !allowed.clone().any(|c| c.1 == row.command) {
            row.command = allowed.next().unwrap().1.into();
        }
    }
}

fn preview(ui: &mut Ui, zh: bool) {
    let panels = [
        ("arrangement", "Arrangement", Kind::Axes),
        ("piano", "Piano roll", Kind::Axes),
        ("curves", "Curves", Kind::Axes),
        ("steps", "Steps", Kind::Axes),
        ("mixer", "Mixer", Kind::Uniform),
        ("network", "Routing", Kind::Uniform),
        ("source", "Source", Kind::Font),
    ];
    let id = ui.id().with("zoom_preview");
    let mut index = ui.data(|data| data.get_temp::<usize>(id)).unwrap_or(0);
    ComboBox::from_id_salt("panel")
        .selected_text(tr(zh, panels[index].1))
        .show_ui(ui, |ui| {
            for (i, &(panel, title, _)) in panels.iter().enumerate() {
                ui.selectable_value(&mut index, i, tr(zh, title))
                    .on_hover_text(panel);
            }
        });
    ui.data_mut(|data| data.insert_temp(id, index));
    let (panel, _, kind) = panels[index];
    let mut show = |hover| {
        let text = hint(ui.ctx(), panel, kind, hover, zh);
        let label = match (kind, hover) {
            (_, None) => "Panel content",
            (Kind::Uniform, _) => "Uniform zoom control",
            (_, Some(Axis::Horizontal)) => "Horizontal scrollbar",
            (_, Some(Axis::Vertical)) => "Vertical scrollbar",
        };
        ui.strong(format!("{} · {}", tr(zh, label), target(kind, hover)));
        if text.is_empty() {
            ui.weak(tr(zh, "No active gestures"));
        } else {
            ui.label(text);
        }
    };
    show(None);
    if kind != Kind::Font {
        show(Some(Axis::Horizontal));
    }
    if kind == Kind::Axes {
        show(Some(Axis::Vertical));
    }
}

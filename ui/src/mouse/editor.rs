use super::*;
use crate::{actions::Keymap, tr};
use egui::{ComboBox, DragValue, TextEdit, Ui};
use velto_protocol::{conditions, keyboard};

pub(crate) fn editor(ui: &mut Ui, bindings: &mut Keymap, ext: &Extensions, zh: bool) {
    let t = |key: &str| tr(zh, key);
    ui.separator();
    ui.strong(t("Mouse actions"));
    ui.label(t("Use left, double_left, right or double_right with optional ctrl+, alt+ and shift+. The highest priority wins for each target, button and modifier combination. Later rows win ties."));
    ui.horizontal_wrapped(|ui| {
        ui.menu_button(t("Add binding"), |ui| {
            let defaults = mouse::defaults();
            for &(target, _, command, label) in mouse::CATALOG {
                if ui.button(t(label)).clicked() {
                    let mut row = defaults
                        .iter()
                        .find(|b| b.command == command)
                        .cloned()
                        .unwrap_or_else(|| Binding {
                            key: String::new(),
                            command: command.to_owned(),
                            when: format!("mouseTarget == {}", target.id()),
                            ..Default::default()
                        });
                    row.id = keyboard::next_id(bindings);
                    bindings.push(row);
                    ui.close();
                }
            }
        });
        if ui.button(t("Clear mouse bindings")).clicked() {
            bindings.clear();
        }
        if ui.button(t("Reset mouse bindings")).clicked() {
            *bindings = mouse::defaults();
        }
    });
    let commands = mouse::CATALOG
        .iter()
        .filter(|row| mouse::local(row.2).is_some())
        .map(|&(_, _, id, name)| (id.to_owned(), t(name)))
        .chain(ext.commands(zh))
        .collect::<Vec<_>>();
    let mut remove = None;
    for (index, b) in bindings.iter_mut().enumerate() {
        ui.push_id(&b.id, |ui| {
            ui.separator();
            let name = commands
                .iter()
                .find(|(id, _)| id == &b.command)
                .map(|(_, name)| name.clone());
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut b.enabled, "").on_hover_text(t("Enabled"));
                ui.add(
                    TextEdit::singleline(&mut b.key)
                        .desired_width(114.)
                        .hint_text("key"),
                );
                ComboBox::from_id_salt("command")
                    .width(178.)
                    .selected_text(name.as_deref().unwrap_or(&b.command))
                    .show_ui(ui, |ui| {
                        for (id, title) in &commands {
                            if ui
                                .selectable_value(&mut b.command, id.clone(), title)
                                .on_hover_text(id)
                                .changed()
                            {
                                b.args = Value::Null;
                            }
                        }
                    })
                    .response
                    .on_hover_text(&b.command);
                if ui.small_button(t("Remove")).clicked() {
                    remove = Some(index);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("when").on_hover_text(conditions::KEYS.join(", "));
                ui.add(TextEdit::singleline(&mut b.when).desired_width(242.));
                ui.label(t("Priority"));
                ui.add(DragValue::new(&mut b.priority));
            });
            if mouse::parse(&b.key).is_none() {
                ui.colored_label(ui.visuals().warn_fg_color, t("Invalid mouse gesture"));
            } else if name.is_none() {
                ui.colored_label(ui.visuals().warn_fg_color, t("Command unavailable"));
            } else if let Err(error) = conditions::validate(&b.when) {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
        });
    }
    if let Some(i) = remove {
        bindings.remove(i);
    }
}

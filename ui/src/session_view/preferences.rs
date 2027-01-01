use super::{Direction, Placement, Preferences, Theme, View, tr};
use crate::widgets::{Control, hint};
use egui::{Label, Popup, PopupCloseBehavior, ScrollArea, Ui};

fn direction_label(direction: Direction) -> &'static str {
    match direction {
        Direction::Rows => "One track per row",
        Direction::Columns => "One track per column",
    }
}

fn placement_label(placement: Placement) -> &'static str {
    match placement {
        Placement::SideBySide => "Side by side, aligned heights",
        Placement::Stacked => "Stacked, aligned widths",
        Placement::Other => "Other layouts",
    }
}

impl View {
    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        saved: &mut Preferences,
        zh: bool,
        theme: &Theme,
    ) {
        let label = tr(zh, "Direction");
        let mode = if saved.fixed.is_some() {
            "Fixed direction"
        } else {
            placement_label(self.placement)
        };
        let direction = tr(zh, direction_label(saved.direction(self.placement)));
        let summary = format!("{} · {direction}", tr(zh, mode));
        ui.add_space(4.);
        let button = hint(ui.add(Control::new(theme, &label)), &summary);
        if ui.available_width() > 24. {
            let text = if saved.fixed.is_some() {
                format!("{direction} · {}", tr(zh, mode))
            } else {
                direction
            };
            hint(ui.add(Label::new(text).truncate()), summary);
        }
        if !button.enabled() {
            return;
        }
        if button.clicked() {
            self.draft = Some(*saved);
        }
        let popup = Popup::menu(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                let draft = self.draft.get_or_insert(*saved);
                let width = (ui.ctx().viewport_rect().width() - 36.).clamp(120., 340.);
                ui.set_width(width);
                let height = (ui.ctx().viewport_rect().height() - 48.).max(80.);
                ScrollArea::vertical().max_height(height).show(ui, |ui| {
                    editor(ui, draft, saved, zh);
                });
            });
        if popup.is_none() {
            self.draft = None;
        }
    }
}

fn editor(ui: &mut Ui, draft: &mut Preferences, saved: &mut Preferences, zh: bool) {
    let t = |label| tr(zh, label);
    ui.strong(t("Session View direction"));
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut draft.fixed, None, t("Automatic"));
        ui.selectable_value(&mut draft.fixed, Some(Direction::Rows), t("Fix rows"));
        ui.selectable_value(&mut draft.fixed, Some(Direction::Columns), t("Fix columns"));
    });
    ui.separator();
    for (placement, choice) in [
        (Placement::SideBySide, &mut draft.side_by_side),
        (Placement::Stacked, &mut draft.stacked),
        (Placement::Other, &mut draft.other),
    ] {
        ui.label(t(placement_label(placement)));
        ui.horizontal_wrapped(|ui| {
            for direction in [Direction::Rows, Direction::Columns] {
                ui.selectable_value(choice, direction, t(direction_label(direction)));
            }
        });
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        if ui.button(t("Restore defaults")).clicked() {
            *draft = Preferences::default();
        }
        if ui.button(t("Cancel")).clicked() {
            ui.close();
        }
        if ui.button(t("Apply")).clicked() {
            *saved = *draft;
            ui.close();
            ui.ctx().request_repaint();
        }
    });
}

use super::super::{NOTIFICATION_SECONDS, notification_duration};
use crate::{tr, widgets};
use egui::*;
use std::ops::RangeInclusive;

// Reserve room for the control first. Descriptions may wrap independently
// without pushing the control beyond the right edge of the settings pane.
fn pair<R>(
    ui: &mut Ui,
    label: &str,
    help: &str,
    width: f32,
    input: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let available = ui.available_width();
    let text = |ui: &mut Ui| {
        ui.add(
            Label::new(RichText::new(label).strong())
                .selectable(false)
                .wrap(),
        );
        if !help.is_empty() {
            ui.add(
                Label::new(RichText::new(help).weak().small())
                    .selectable(false)
                    .wrap(),
            );
        }
    };
    if available < width + 90. {
        return ui.vertical(|ui| {
            text(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), input)
                .inner
        });
    }
    ui.horizontal(|ui| {
        let space = available - width - ui.spacing().item_spacing.x;
        ui.allocate_ui_with_layout(vec2(space, 0.), Layout::top_down(Align::Min), |ui| {
            ui.set_width(space);
            text(ui);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), input)
            .inner
    })
}

pub(in crate::preferences) fn switch(ui: &mut Ui, value: &mut bool, label: &str, help: &str) {
    let height = ui.spacing().interact_size.y.clamp(17., 24.);
    let size = vec2(height * 1.85, height);
    let row = pair(ui, label, help, size.x, |ui| ui.allocate_space(size));
    let (id, rect) = row.inner;
    let mut response = ui.interact(row.response.rect, id, Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::Checkbox, response.enabled(), *value, label)
    });
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    let style = ui.style();
    let v = style.interact(&response);
    let progress = ui
        .ctx()
        .animate_bool_with_time(id, *value, style.animation_time);
    let fill = v
        .bg_fill
        .lerp_to_gamma(ui.visuals().selection.bg_fill, progress);
    let border = if response.has_focus() {
        ui.visuals().text_cursor.stroke
    } else {
        v.bg_stroke
    };
    let radius = height * 0.5;
    ui.painter()
        .rect(rect, radius, fill, border, StrokeKind::Inside);
    let x = egui::lerp(rect.left() + radius..=rect.right() - radius, progress);
    ui.painter()
        .circle_filled(pos2(x, rect.center().y), radius - 3., v.fg_stroke.color);
    response.on_hover_cursor(CursorIcon::PointingHand);
}

pub(in crate::preferences) fn number<T: emath::Numeric>(
    ui: &mut Ui,
    value: &mut T,
    label: &str,
    help: &str,
    range: RangeInclusive<T>,
) {
    stepped(ui, value, label, help, range, false);
}

pub(super) fn duration(ui: &mut Ui, value: &mut f32, label: &str, help: &str) {
    let before = *value;
    stepped(ui, value, label, help, NOTIFICATION_SECONDS, true);
    if *value != before {
        *value = notification_duration(*value);
    }
}

fn stepped<T: emath::Numeric>(
    ui: &mut Ui,
    value: &mut T,
    label: &str,
    help: &str,
    range: RangeInclusive<T>,
    tenths: bool,
) {
    pair(ui, label, help, 138., |ui| {
        let step = if T::INTEGRAL { 1. } else { 0.1 };
        let plus = ui
            .add_enabled(*value < *range.end(), Button::new("+"))
            .clicked();
        let field = DragValue::new(value)
            .range(range.clone())
            .clamp_existing_to_range(false)
            .speed(step);
        ui.add(if tenths {
            field.fixed_decimals(1)
        } else {
            field
        });
        let minus = ui
            .add_enabled(*value > *range.start(), Button::new("−"))
            .clicked();
        if plus || minus {
            let next = value.to_f64() + if plus { step } else { -step };
            *value = T::from_f64(next.clamp(range.start().to_f64(), range.end().to_f64()));
        }
    });
}

pub(super) fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    value: &mut T,
    label: &str,
    choices: &[(T, &str)],
    zh: bool,
) {
    let name = choices.iter().find(|(id, _)| id == value).unwrap().1;
    pair(ui, label, "", 150., |ui| {
        widgets::dropdown(
            ui,
            ComboBox::from_id_salt("choice").selected_text(tr(zh, name)),
            |ui| {
                for &(id, option) in choices {
                    ui.selectable_value(value, id, tr(zh, option));
                }
            },
        );
    });
}

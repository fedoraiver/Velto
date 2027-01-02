//! Widgets stage values locally. A gesture yields at most one engine edit.
mod controls;
mod inputs;
mod modal;
mod path;
#[cfg(test)]
mod tests;

pub use controls::{Control, Icon, divider, hint, menu, scroll};
pub use inputs::{dropdown, number, pointer_cancelled, text_field};
pub(crate) use modal::{modal, modal_title};
pub(crate) use path::{UiPath, display_path, path_field, path_list_field};

/// Call after the widget has accepted the click and resolved custom bindings.
pub(crate) fn context_menu(response: &egui::Response) -> egui::Popup<'_> {
    let popup = egui::Popup::context_menu(response);
    if response.secondary_clicked() {
        // When reusing the popup ID, egui can also count the opening click
        // as a dismissal. Keep normal click handling on subsequent frames.
        popup.close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
    } else {
        popup
    }
}

/// Allocate a square close button in the current layout. The owner decides
/// what to close (and whether to prompt) on `clicked()`.
#[cfg(test)]
pub(crate) fn close_button(ui: &mut egui::Ui) -> egui::Response {
    let side = ui.spacing().interact_size.y.max(22.);
    let (id, rect) = ui.allocate_space(egui::Vec2::splat(side));
    controls::close(ui, id, rect, "Close window")
}

/// Reserve the same rectangle as the neighboring window buttons.
pub(crate) fn close_button_at(ui: &mut egui::Ui, rect: egui::Rect) -> egui::Response {
    let id = ui.advance_cursor_after_rect(rect);
    controls::close(ui, id, rect, "Close window")
}

/// Match the heading and the two button slots of a collapsed window.
pub(crate) fn compact_title_width(ctx: &egui::Context, title: &str, side: f32, gap: f32) -> f32 {
    let style = ctx.global_style();
    let font = egui::TextStyle::Heading.resolve(&style);
    let text = ctx.fonts_mut(|f| f.layout_no_wrap(title.to_owned(), font, egui::Color32::WHITE));
    text.size().x.ceil().max(side) + 2. * (side + gap)
}

/// Paint up to the inside of the frame, leaving the border and body intact.
pub(crate) fn paint_title_bar(ui: &egui::Ui, row: egui::Rect, frame: egui::Frame, folded: bool) {
    let mut corners = frame.corner_radius;
    let mut margin = frame.inner_margin;
    if !folded {
        corners.sw = 0;
        corners.se = 0;
        margin.bottom = 0;
    }
    ui.painter().rect_filled(
        row + margin,
        corners,
        ui.visuals().widgets.open.weak_bg_fill,
    );
}

pub(crate) fn title_label(ui: &mut egui::Ui, rect: egui::Rect, title: &str) {
    let mut label = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(
        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
    ));
    label.shrink_clip_rect(rect);
    label.add(
        egui::Label::new(egui::RichText::new(title).heading())
            .selectable(false)
            .sense(egui::Sense::hover())
            .truncate(),
    );
}

/// Keep fold clicks distinct from drag handles, including a release just
/// outside the button. Callers own the state and the expanded geometry.
pub(crate) fn fold_button(
    ui: &mut egui::Ui,
    id: egui::Id,
    rect: egui::Rect,
    closed: &mut bool,
) -> f32 {
    let response = ui.interact(rect, id, egui::Sense::click_and_drag());
    let focused = ui.input(|i| i.focused);
    if response.clicked()
        && focused
        && (!response.clicked_by(egui::PointerButton::Primary) || response.contains_pointer())
        && response
            .interact_pointer_pos()
            .is_none_or(|p| response.interact_rect.contains(p))
    {
        *closed = !*closed;
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            response.enabled(),
            if *closed {
                "Expand window"
            } else {
                "Collapse window"
            },
        )
    });
    let openness =
        ui.ctx()
            .animate_bool_with_time(id.with("open"), !*closed, ui.style().animation_time);
    if focused
        && response.enabled()
        && (response.hovered() || response.is_pointer_button_down_on() || response.has_focus())
    {
        let visuals = ui.style().interact(&response);
        ui.painter()
            .rect_filled(rect, visuals.corner_radius, visuals.bg_fill);
    }
    let mut icon = response;
    icon.rect = egui::Rect::from_center_size(
        rect.center(),
        egui::Vec2::splat(ui.spacing().icon_width.min(rect.height())),
    );
    egui::collapsing_header::paint_default_icon(ui, openness, &icon);
    openness
}

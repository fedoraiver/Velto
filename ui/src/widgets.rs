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

/// Allocate a square close button in the current layout. The owner decides
/// what to close (and whether to prompt) on `clicked()`.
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

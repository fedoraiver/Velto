use egui::{
    Align2, Area, Context, CursorIcon, Id, Label, Modal, Order, PointerButton, Pos2, Sense, Ui,
    UiKind,
};

/// Keep egui's modal layer and full-viewport backdrop. Only the title may move
/// the area, so neither the backdrop nor a drag inside the form can move it.
pub(crate) fn modal(ctx: &Context, id: Id) -> Modal {
    let previous = ctx.memory(|m| m.area_rect(id));
    let stable = ctx
        .data(|d| d.get_temp::<Fold>(id.with("modal-fold-state")))
        .filter(|s| s.pass + 1 >= ctx.cumulative_pass_nr())
        .is_some();
    let mut area = Area::new(id)
        .kind(UiKind::Modal)
        .order(Order::Foreground)
        .sense(Sense::hover())
        .movable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center());

    // Anchor a measured dialog at its title so a changing body height
    // never moves the controls out from under the pointer.
    if stable && let Some(rect) = previous {
        area = area
            .pivot(Align2::CENTER_TOP)
            .current_pos(rect.center_top());
    }

    // Position the contents and hit targets together before laying out the form.
    // Measure from the press to avoid accumulating rounding errors at high DPI.
    let title = id.with("modal-title");
    let handle = ctx.read_response(title);
    if handle.as_ref().is_some_and(|r| r.dragged()) && ctx.input(super::pointer_cancelled) {
        ctx.stop_dragging();
        ctx.data_mut(|d| d.remove::<Pos2>(title));
    } else if let Some(handle) = handle
        && handle.dragged_by(PointerButton::Primary)
        && let Some(delta) = handle.total_drag_delta()
        && let Some(rect) = ctx.memory(|m| m.area_rect(id))
    {
        let start = ctx.data_mut(|d| *d.get_temp_mut_or::<Pos2>(title, rect.center_top()));
        area = area.current_pos(start + delta);
    } else {
        ctx.data_mut(|d| d.remove::<Pos2>(title));
    }
    Modal::new(id).area(area)
}

#[derive(Clone, Copy, Default)]
struct Fold {
    closed: bool,
    pass: u64,
    height: f32,
}

/// Return false while the dialog body must not acquire input. The real modal
/// area and its backdrop stay active even when only the title is visible.
pub(crate) fn modal_title(ui: &mut Ui, title: Label) -> bool {
    let layer = ui.layer_id().id;
    let key = layer.with("modal-fold-state");
    let pass = ui.ctx().cumulative_pass_nr();
    let mut state = ui
        .data(|d| d.get_temp::<Fold>(key))
        .filter(|s| s.pass + 1 >= pass)
        .unwrap_or_default();
    state.pass = pass;
    let side = ui
        .spacing()
        .interact_size
        .y
        .max(24.)
        .min(ui.available_width() / 3.)
        .max(1.);
    let (_, row) = ui.allocate_space(egui::vec2(ui.available_width(), side));
    let left = egui::Rect::from_min_size(row.min, egui::Vec2::splat(side));
    let right = egui::Rect::from_min_size(row.right_top() - egui::vec2(side, 0.), left.size());
    let rect = egui::Rect::from_min_max(left.right_top(), right.left_bottom());
    let id = layer.with("modal-title");
    let handle = ui.interact(rect, id, Sense::CLICK | Sense::DRAG);
    let mut label = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    label.shrink_clip_rect(rect);
    label.add(title.selectable(false).sense(Sense::hover()).truncate());
    if handle.dragged_by(PointerButton::Primary) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else {
        handle.on_hover_cursor(CursorIcon::Grab);
    }
    if super::controls::close(ui, layer.with("modal-close"), right, "Close window").clicked() {
        ui.close();
        return false;
    }
    let openness = super::fold_button(ui, layer.with("modal-fold"), left, &mut state.closed);
    if openness == 1. && !state.closed {
        if let Some(rect) = ui.ctx().memory(|m| m.area_rect(layer)) {
            state.height =
                (rect.height() - side - 2. * ui.style().spacing.window_margin.top as f32).max(0.);
        }
    } else {
        ui.set_min_height(side + state.height * openness);
    }
    ui.data_mut(|d| d.insert_temp(key, state));
    !state.closed && openness >= 1.
}

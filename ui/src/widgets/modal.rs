use egui::{
    Align2, Area, Context, CursorIcon, Id, Label, Modal, Order, PointerButton, Pos2, Sense, Ui,
    UiKind,
};

/// Keep egui's modal layer and full-viewport backdrop. Only the title may move
/// the area, so neither the backdrop nor a drag inside the form can move it.
pub(crate) fn modal(ctx: &Context, id: Id) -> Modal {
    let mut area = Area::new(id)
        .kind(UiKind::Modal)
        .order(Order::Foreground)
        .sense(Sense::hover())
        .movable(false)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center());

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
        let start = ctx.data_mut(|d| *d.get_temp_mut_or::<Pos2>(title, rect.center()));
        area = area.current_pos(start + delta);
    } else {
        ctx.data_mut(|d| d.remove::<Pos2>(title));
    }
    Modal::new(id).area(area)
}

/// Include blank space after the title, leaving earlier controls in the row alone.
pub(crate) fn modal_title(ui: &mut Ui, title: Label) {
    let mut rect = ui.add(title.selectable(false)).rect;
    rect.max.x = ui.max_rect().right();
    ui.expand_to_include_rect(rect);
    let id = ui.layer_id().id.with("modal-title");
    let handle = ui.interact(rect, id, Sense::CLICK | Sense::DRAG);
    if handle.dragged_by(PointerButton::Primary) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else {
        handle.on_hover_cursor(CursorIcon::Grab);
    }
}

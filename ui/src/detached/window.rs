use egui::*;

/// Leave `Window::open` unset so egui never creates a second close target.
/// A collapsed window is still open. Its body and return value are absent.
pub(crate) fn show_window<R>(
    ctx: &Context,
    window: Window<'_>,
    frame: Frame,
    open: &mut bool,
    contents: impl FnOnce(&mut Ui) -> R,
) -> Option<InnerResponse<Option<R>>> {
    if !*open {
        return None;
    }

    // Reserve space before egui truncates the title. Keep the corner and
    // the top edge available to the native resize handles.
    let style = ctx.global_style();
    let corner = style.interaction.resize_grab_radius_corner;
    let edge = style.interaction.resize_grab_radius_side;
    let width = style.spacing.interact_size.y.max(24.);
    // A panel may use tighter content padding. Its title still uses the
    // same margins and button height as Settings.
    let mut title = frame.inner_margin(style.spacing.window_margin);
    title.inner_margin.right = (corner + width + style.spacing.item_spacing.x).ceil() as i8;
    let mut opacity = 1.;
    let shown = window
        .drag_area(WindowDrag::TitleBar)
        .collapsible(true)
        .frame(frame)
        .title_frame(title)
        .show(ctx, |ui| {
            opacity = if ui.is_visible() { ui.opacity() } else { 0. };
            contents(ui)
        })?;
    let window = &shown.response;
    if window.should_close() {
        *open = false;
    }

    // Use the final rect even for a collapsed or scrolling window. Staying
    // on this layer lets menus and other windows cover the button normally.
    let heading = ctx.fonts_mut(|f| f.row_height(&TextStyle::Heading.resolve(&style)));
    let height = heading + title.inner_margin.sum().y;
    let inner = (window.rect - frame.outer_margin).shrink(frame.stroke.width);
    let slot = Rect::from_min_size(
        inner.right_top() + vec2(-corner - width, edge),
        vec2(width, height - 2. * edge),
    )
    .intersect(inner);
    if opacity > 0. && slot.is_positive() {
        let mut ui = Ui::new(
            ctx.clone(),
            window.id.with("title-close"),
            UiBuilder::new()
                .layer_id(window.layer_id)
                .accessibility_parent(window.id)
                .max_rect(slot),
        );
        ui.set_opacity(opacity);
        if !window.enabled() {
            ui.disable();
        }
        let close = crate::widgets::close_button_at(&mut ui, slot);
        // A popup can cover a captured press before its release. Keyboard
        // activation does not depend on the pointer's layer.
        if close.clicked()
            && (!close.clicked_by(PointerButton::Primary) || close.contains_pointer())
        {
            *open = false;
        }
    }
    Some(shown)
}

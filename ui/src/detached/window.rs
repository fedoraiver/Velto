use egui::*;

/// Show a titled egui window with Velto's close control. Leave `Window::open`
/// unset so egui never creates a second close target.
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
    let mut title = frame;
    title.inner_margin.right = (corner + width + style.spacing.item_spacing.x).ceil() as i8;
    let mut opacity = 1.;
    let shown = window.frame(frame).title_frame(title).show(ctx, |ui| {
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
                .max_rect(slot)
                .layout(Layout::centered_and_justified(Direction::LeftToRight)),
        );
        ui.set_opacity(opacity);
        if !window.enabled() {
            ui.disable();
        }
        // A press dragged off the button must not move the title bar beneath it.
        if crate::widgets::close_button(&mut ui)
            .interact(Sense::drag())
            .clicked()
        {
            *open = false;
        }
    }
    Some(shown)
}

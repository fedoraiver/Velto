use super::*;
use egui::{Label, RichText, Sense};

#[derive(Default)]
pub(super) enum Action {
    #[default]
    None,
    Close,
    Toggle,
    Select(String),
}

pub(super) fn tabs(ui: &mut Ui, tabs: &[&Opened], active: &Opened, focused: bool) -> Action {
    let mut action = Action::None;
    egui::ScrollArea::horizontal()
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for &tab in tabs {
                    let selected = tab.instance == active.instance;
                    let response = ui
                        .selectable_label(selected, tab.title.as_str())
                        .on_hover_text(format!("{}\n{}", tab.title, tab.instance));
                    if !selected && response.clicked() {
                        action = Action::Select(tab.instance.clone());
                    }
                    if selected && focused {
                        response.scroll_to_me(None);
                    }
                }
            });
        });
    action
}

fn zoom_menu(ui: &mut Ui, p: &mut Placement) {
    for percent in ZOOM {
        if ui
            .selectable_value(&mut p.zoom, percent, format!("{percent}%"))
            .clicked()
        {
            ui.close();
        }
    }
}

fn fold_button(ui: &mut Ui, w: &Opened, zh: bool, size: Vec2) -> bool {
    let label = tr(
        zh,
        if w.fold.collapsed {
            "Expand wrapper"
        } else {
            "Collapse wrapper"
        },
    );
    let (_, rect) = ui.allocate_space(size);
    let id = Id::new(("wrapper-fold", &w.instance));
    let response = ui
        .interact(rect, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(&label);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, response.enabled(), &label)
    });
    let cancelled = ui.input(crate::widgets::pointer_cancelled);
    if response.dragged() && cancelled {
        ui.ctx().stop_dragging();
    }
    if let Some(state) = crate::theme::pointer_state(&response) {
        let widgets = &ui.visuals().widgets;
        let style = if state == crate::theme::State::Pressed {
            &widgets.active
        } else {
            &widgets.hovered
        };
        ui.painter()
            .rect_filled(rect, style.corner_radius, style.bg_fill);
    }
    if response.has_focus() && response.enabled() {
        ui.painter().rect_stroke(
            rect,
            ui.visuals().widgets.inactive.corner_radius,
            ui.visuals().text_cursor.stroke,
            egui::StrokeKind::Inside,
        );
    }
    let mut icon = response.clone();
    let side = ui.spacing().icon_width.min(size.x);
    icon.rect = Rect::from_center_size(rect.center(), Vec2::splat(side));
    egui::collapsing_header::paint_default_icon(ui, 1. - w.fold.fraction, &icon);
    response.clicked()
        && !cancelled
        && (!response.clicked_by(egui::PointerButton::Primary)
            || response
                .interact_pointer_pos()
                .is_some_and(|pos| response.interact_rect.contains(pos)))
}

fn button_size(ui: &Ui) -> Vec2 {
    Vec2::splat(ui.spacing().interact_size.y.max(24.))
}

const TITLE_GAP: f32 = 4.;

fn floating_inset(ui: &Ui) -> f32 {
    let margin = window_frame(ui.ctx()).total_margin().sum().x / 2.;
    (ui.style().interaction.resize_grab_radius_corner - margin).max(4.)
}

pub(super) fn folded_size(ui: &Ui, title: &str) -> Vec2 {
    let label = egui::WidgetText::from(title).heading().into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        f32::INFINITY,
        egui::FontSelection::Default,
    );
    // Leave a drag target between the two buttons even for a one-letter name.
    let button = button_size(ui).x;
    let width = label.size().x.ceil().max(button) + 2. * (floating_inset(ui) + button + TITLE_GAP);
    vec2(width, header_height(ui)) + window_frame(ui.ctx()).total_margin().sum()
}

fn title_menus(ui: &mut Ui, p: &mut Placement, zh: bool, preview: Option<u16>, width: f32) {
    let show_zoom = width >= 150. || preview.is_some();
    let menu = if width < 260. {
        "…".into()
    } else {
        tr(zh, "Layout")
    };
    ui.menu_button(menu, |ui| {
        for (dock, label) in [
            (None, "Float in workspace"),
            (Some(Dock::Left), "Dock to window left"),
            (Some(Dock::Right), "Dock to window right"),
            (Some(Dock::Bottom), "Dock to window bottom"),
        ] {
            if ui
                .selectable_value(&mut p.dock, dock, tr(zh, label))
                .clicked()
            {
                ui.close();
            }
        }
        if p.dock.is_none() {
            ui.separator();
            if ui
                .checkbox(&mut p.pinned, tr(zh, "Always on top"))
                .changed()
            {
                ui.ctx().request_repaint();
            }
        }
        if !show_zoom {
            ui.menu_button(tr(zh, "Zoom"), |ui| zoom_menu(ui, p));
        }
    })
    .response
    .on_hover_text(tr(zh, "Layout"));
    if show_zoom {
        ui.menu_button(format!("{}%", preview.unwrap_or(p.zoom)), |ui| {
            zoom_menu(ui, p)
        })
        .response
        .on_hover_text(tr(zh, "Zoom"));
    }
}

fn title_bar(
    ui: &mut Ui,
    w: &Opened,
    p: &mut Placement,
    zh: bool,
    preview: Option<u16>,
    group: &[&Opened],
) -> Action {
    let folded = p.dock.is_none() && w.fold.hides_body();
    let width = ui.available_width();
    let mut size = button_size(ui);
    ui.spacing_mut().item_spacing.x = TITLE_GAP;
    if folded {
        // On very narrow workspaces keep the two buttons and drag area separate.
        size.x = size.x.min(width / 3.);
    }
    let slot = Rect::from_center_size(
        ui.available_rect_before_wrap().right_center() - vec2(size.x / 2., 0.),
        size,
    );
    let close = crate::widgets::close_button_at(ui, slot)
        .on_hover_text(tr(zh, "Close wrapper"))
        .clicked();
    if !folded {
        title_menus(ui, p, zh, preview, width);
    }
    let mut action = if close { Action::Close } else { Action::None };
    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
        if fold_button(ui, w, zh, size) {
            action = Action::Toggle;
        }
        if w.fold.hides_body() && group.len() > 1 {
            if let Action::Select(id) = tabs(ui, group, w, false) {
                action = Action::Select(id);
            }
            return;
        }
        if !folded && p.pinned && p.dock.is_none() {
            ui.colored_label(ui.visuals().selection.stroke.color, "◆")
                .on_hover_text(tr(zh, "Always on top"));
        }
        let title = RichText::new(&w.title);
        let title = if folded {
            ui.shrink_clip_rect(ui.available_rect_before_wrap());
            title.heading()
        } else {
            title.strong()
        };
        ui.add(Label::new(title).selectable(false).truncate())
            .on_hover_text(format!("{}\n{}", w.title, w.instance));
    });
    action
}

pub(super) fn header_height(ui: &Ui) -> f32 {
    ui.spacing().interact_size.y.max(22.) + 6.
}

pub(super) const BODY_GAP: f32 = 4.;

pub(super) fn opening(ui: &mut Ui, title: &str) {
    let rect = ui.available_rect_before_wrap();
    ui.shrink_clip_rect(rect);
    ui.painter().text(
        rect.center_top() + vec2(0., header_height(ui) / 2.),
        egui::Align2::CENTER_CENTER,
        title,
        egui::TextStyle::Button.resolve(ui.style()),
        ui.visuals().text_color(),
    );
    ui.put(
        Rect::from_center_size(rect.center(), Vec2::splat(20.)),
        egui::Spinner::new(),
    );
}

pub(super) fn contents(
    ui: &mut Ui,
    w: &Opened,
    p: &mut Placement,
    zh: bool,
    preview: Option<u16>,
    group: &[&Opened],
    body: &mut impl FnMut(&mut Ui, &str, f32),
) -> Action {
    let rect = ui.available_rect_before_wrap();
    if !rect.is_positive() {
        return Action::None;
    }
    let mut header = rect;
    header.max.y = (rect.top() + header_height(ui)).min(rect.bottom());
    ui.painter()
        .rect_filled(header, 3, ui.visuals().faint_bg_color);
    let inset = if p.dock.is_none() {
        floating_inset(ui).min(header.width() / 4.)
    } else {
        4.
    };
    let mut bar = ui.new_child(
        UiBuilder::new()
            .id_salt(("wrapper-title", &w.instance))
            .max_rect(header.shrink2(vec2(inset, 0.)))
            .layout(egui::Layout::right_to_left(Align::Center)),
    );
    bar.shrink_clip_rect(header);
    let action = title_bar(&mut bar, w, p, zh, preview, group);
    if !matches!(action, Action::None) || w.fold.hides_body() {
        return action;
    }
    let mut content = rect;
    content.min.y = header.bottom() + BODY_GAP;
    if content.is_positive() {
        // Let the window drag on its title only. The body catches drags on
        // empty space before its own controls register more specific targets.
        let id = Id::new(("wrapper-body", &w.instance));
        ui.interact(content, id.with("background"), Sense::drag());
        let mut child = ui.new_child(
            UiBuilder::new()
                .id(id)
                .max_rect(content)
                .layout(egui::Layout::top_down(Align::Min)),
        );
        child.shrink_clip_rect(content);
        body(&mut child, &w.instance, f32::from(p.zoom) / 100.);
    }
    Action::None
}

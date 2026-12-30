use super::*;
use egui::{Label, RichText, Sense};

pub(super) fn tabs<'a>(
    ui: &mut Ui,
    tabs: &[&'a Opened],
    selected: &mut String,
    focus: Option<&str>,
) -> &'a Opened {
    let target = tabs
        .iter()
        .copied()
        .find(|w| Some(w.instance.as_str()) == focus);
    let mut active = target
        .or_else(|| tabs.iter().copied().find(|w| w.instance == *selected))
        .unwrap_or(tabs[0]);
    if tabs.len() > 1 {
        egui::ScrollArea::horizontal()
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for &tab in tabs {
                        let clicked = ui
                            .selectable_label(tab.instance == active.instance, tab.title.as_str())
                            .on_hover_text(format!("{}\n{}", tab.title, tab.instance));
                        if clicked.clicked() {
                            active = tab;
                        }
                        if target.is_some() && tab.instance == active.instance {
                            clicked.scroll_to_me(None);
                        }
                    }
                });
            });
    }
    selected.clone_from(&active.instance);
    active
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

fn title_bar(ui: &mut Ui, w: &Opened, p: &mut Placement, zh: bool, preview: Option<u16>) -> bool {
    let compact = ui.available_width() < 260.;
    let show_zoom = ui.available_width() >= 150. || preview.is_some();
    let menu = if compact {
        "…".into()
    } else {
        tr(zh, "Layout")
    };
    ui.spacing_mut().item_spacing.x = 4.;
    let close = crate::widgets::close_button(ui)
        .on_hover_text(tr(zh, "Close wrapper"))
        .clicked();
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
    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
        if p.pinned && p.dock.is_none() {
            ui.colored_label(ui.visuals().selection.stroke.color, "◆")
                .on_hover_text(tr(zh, "Always on top"));
        }
        ui.add(
            Label::new(RichText::new(&w.title).strong())
                .selectable(false)
                .truncate(),
        )
        .on_hover_text(format!("{}\n{}", w.title, w.instance));
    });
    close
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
    body: &mut impl FnMut(&mut Ui, &str, f32),
) -> bool {
    let rect = ui.available_rect_before_wrap();
    if !rect.is_positive() {
        return false;
    }
    let mut header = rect;
    header.max.y = (rect.top() + header_height(ui)).min(rect.bottom());
    ui.painter()
        .rect_filled(header, 3, ui.visuals().faint_bg_color);
    let mut bar = ui.new_child(
        UiBuilder::new()
            .id_salt(("wrapper-title", &w.instance))
            .max_rect(header.shrink2(vec2(4., 0.)))
            .layout(egui::Layout::right_to_left(Align::Center)),
    );
    bar.shrink_clip_rect(header);
    if title_bar(&mut bar, w, p, zh, preview) {
        return true;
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
    false
}

//! The root title bar shares one layout between paint, egui input and native hit testing.
mod close;
mod geometry;
mod preferences;
#[cfg(test)]
mod tests;

use crate::{
    Document, Studio,
    actions::Action,
    build_info, icon, layout,
    theme::{Component, State, TextRole, Theme, pointer_state},
    tr,
    widgets::{self, Control},
    window_frame,
};
use egui::*;
use geometry::Geometry;
pub use preferences::Preferences;

/// Keep the root discoverable before the first project snapshot arrives.
pub(crate) const INITIAL_TITLE: &str = "Velto · GUI";

fn sync_window_title(ui: &Ui, title: &str) {
    if ui.input(|i| i.viewport().title.as_deref() != Some(title)) {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Title(title.to_owned()));
    }
}

pub(super) fn confirming_close(ctx: &Context) -> bool {
    close::pending(ctx)
}

#[derive(Clone, Copy)]
pub(crate) struct HitRegions {
    pub(crate) maximize: Rect,
    pub(crate) drag: Rect,
    layer: LayerId,
}

fn hit_id() -> Id {
    Id::new("main_titlebar_regions")
}

/// Read this after drawing the root viewport, including dialogs and popups.
pub(crate) fn hit_regions(ctx: &Context) -> Option<HitRegions> {
    let regions = ctx.data(|data| data.get_temp::<HitRegions>(hit_id()))?;
    let r = regions.maximize;
    if !r.is_positive()
        || confirming_close(ctx)
        || Popup::is_any_open(ctx)
        || ctx.memory(|m| m.top_modal_layer().is_some())
        || [
            r.center(),
            r.left_center(),
            r.right_center(),
            r.center_top(),
            r.center_bottom(),
        ]
        .into_iter()
        .any(|p| {
            ctx.layer_id_at(p)
                .is_some_and(|layer| layer != regions.layer)
        })
    {
        return None;
    }
    Some(regions)
}

#[derive(Clone, Copy)]
pub(super) struct Caption<'a> {
    name: &'a str,
    path: &'a str,
    dirty: bool,
}

impl<'a> Caption<'a> {
    pub(super) fn new(doc: &'a Document, path: &'a str, dirty: bool) -> Self {
        let name = doc
            .project
            .as_ref()
            .map(|p| p.title.as_str())
            .filter(|name| !name.trim().is_empty())
            .or_else(|| path.rsplit(['/', '\\']).next().filter(|s| !s.is_empty()))
            .unwrap_or("Velto");
        Self { name, path, dirty }
    }

    fn window_title(self) -> String {
        // Desktop discovery uses the same prefix for clean and dirty projects.
        let mark = if self.dirty { " *" } else { "" };
        let name = self.name.replace(char::is_control, " ");
        format!("Velto · {name}{mark}")
    }

    fn paint(self, ui: &Ui, g: &Geometry, theme: &Theme, zh: bool, response: Response) {
        sync_window_title(ui, &self.window_title());
        let mut tip = format!("{}\n{}", self.name, self.path);
        if self.dirty {
            tip.push_str(&format!("\n{}", tr(zh, "Unsaved")));
        }
        response.on_hover_text(tip);
        let marker = if self.dirty { 12. } else { 0. };
        let inset = 8.;
        let width = (g.drag.width() - marker - 2. * inset).max(0.);
        let mut job = text::LayoutJob::simple_singleline(
            self.name.into(),
            theme.font_id(TextRole::Parameter),
            theme.text,
        );
        job.wrap = text::TextWrapping::truncate_at_width(width);
        let painter = ui.painter_at(g.drag);
        let galley = painter.layout_job(job);
        let rect = g.caption(
            ui.max_rect().center().x,
            galley.size().x + marker + 2. * inset,
        );
        let origin = rect.left_center() + vec2(inset, -galley.size().y * 0.5);
        painter.galley(origin, galley, theme.text);
        if self.dirty {
            painter.circle_filled(
                rect.right_center() - vec2(inset + 3., 0.),
                3.,
                theme.warning,
            );
        }
    }
}

pub(super) struct Bar {
    pub(super) theme: Theme,
    pub(super) menus: Rect,
    pub(super) compact: bool,
    pub(super) settings: bool,
}

impl Studio {
    pub(super) fn waiting_header(&self, ui: &mut Ui) {
        sync_window_title(ui, INITIAL_TITLE);
        let height = self.desktop.titlebar.height(&self.desktop.theme);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let mut bar = layout::child(
            ui,
            rect,
            Id::new("header"),
            Layout::left_to_right(Align::Center),
        );
        self.titlebar(&mut bar, None);
    }

    pub(super) fn titlebar(&self, ui: &mut Ui, caption: Option<Caption<'_>>) -> Bar {
        let controls = window_frame::active(ui.ctx());
        self.draw_titlebar(ui, caption, controls)
    }

    fn draw_titlebar(&self, ui: &mut Ui, caption: Option<Caption<'_>>, controls: bool) -> Bar {
        let prefs = &self.desktop.titlebar;
        let theme = prefs.theme(self.desktop.theme.base);
        let zh = self.settings.zh;
        let warning = build_info::warning(self.engine_build.as_ref());
        let menus = caption.map(|_| Geometry::menu_width(ui, &theme, zh, self.has_script_menu()));
        let g = Geometry::new(ui, &theme, prefs, zh, controls, menus, warning);
        ui.painter().rect_filled(ui.max_rect(), 0., theme.panel);
        ui.painter().hline(
            ui.max_rect().x_range(),
            ui.max_rect().bottom() - 0.5,
            (theme.stroke, theme.line),
        );

        let logo = Control::new(&theme, "")
            .quiet()
            .name(&tr(zh, "Version details"))
            .at(ui, ui.id().with("brand"), g.logo);
        let size = g.logo.height().min(24.) - 2.;
        let image = Rect::from_center_size(
            g.logo.left_center() + vec2((g.logo.height().min(32.) + 4.) * 0.5, 0.),
            Vec2::splat(size),
        );
        let mut logo_ui = layout::child(
            ui,
            image,
            Id::new("icon"),
            Layout::left_to_right(Align::Center),
        );
        icon::image(&mut logo_ui, size);
        if g.wordmark {
            ui.painter_at(g.logo).text(
                g.logo.right_center() - vec2(6., 0.),
                Align2::RIGHT_CENTER,
                "Velto",
                theme.font_id(TextRole::Title),
                foreground(&theme, theme.text, pointer_state(&logo)),
            );
        }
        ui.painter().circle_filled(
            image.right_bottom() - vec2(1., 1.),
            3.,
            if self.offline.is_some() || caption.is_none() {
                theme.warning
            } else {
                theme.success
            },
        );
        let mut details = logo.on_hover_text(tr(zh, "Version details"));
        if let Some(key) = warning {
            let mut alert = theme;
            alert.components.controls.text = Some(theme.warning);
            let label = tr(zh, key);
            let badge = Control::new(&alert, &g.warning_label)
                .quiet()
                .name(&label)
                .at(ui, ui.id().with("warning"), g.warning)
                .on_hover_text(label);
            details = details.union(badge);
        }
        Popup::from_toggle_button_response(&details)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| build_info::details(ui, zh, self.engine_build.as_ref()));

        let regions = HitRegions {
            maximize: g.maximize,
            drag: g.drag,
            layer: ui.layer_id(),
        };
        ui.data_mut(|data| data.insert_temp(hit_id(), regions));
        let drag = ui.interact(
            regions.drag,
            ui.id().with("caption"),
            if controls {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            },
        );
        if let Some(caption) = caption {
            caption.paint(ui, &g, &theme, zh, drag.clone());
        }
        if controls {
            window_buttons(ui, &theme, &g, zh, &drag);
        }
        let settings = if caption.is_some() {
            let label = tr(zh, Action::Settings.name());
            let button = Control::new(&theme, if g.settings_icon { "" } else { &label })
                .name(&label)
                .quiet()
                .at(ui, ui.id().with("settings"), g.settings);
            if g.settings_icon {
                let painter = ui.painter_at(g.settings);
                let ink = foreground(
                    &theme,
                    theme.component(Component::Controls).text,
                    pointer_state(&button),
                );
                for (x, y) in [(-2., -4.), (3., 0.), (0., 4.)] {
                    let c = g.settings.center() + vec2(0., y);
                    painter.hline(c.x - 6. ..=c.x + 6., c.y, (1., ink));
                    painter.circle_filled(c + vec2(x, 0.), 1.7, ink);
                }
            }
            widgets::hint(
                button,
                self.extensions.hints.tooltip(Action::Settings.id(), label),
            )
            .clicked()
        } else {
            false
        };
        Bar {
            theme,
            menus: g.menus,
            compact: g.compact,
            settings,
        }
    }
}

fn foreground(theme: &Theme, ink: Color32, state: Option<State>) -> Color32 {
    state.map_or(ink, |state| theme.interaction_text(theme.color(state), ink))
}

fn window_buttons(ui: &mut Ui, theme: &Theme, g: &Geometry, zh: bool, drag: &Response) {
    let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
    let button = |rect: Rect, key: &str| {
        let label = tr(zh, key);
        let response = Control::new(theme, "")
            .quiet()
            .name(&label)
            .at(ui, ui.id().with(key), rect);
        response.on_hover_text(label)
    };
    let minimize = button(g.minimize, "Minimize");
    let maximize = button(g.maximize, if maximized { "Restore" } else { "Maximize" });
    let style = theme.component(Component::Controls);
    let mut hover = pointer_state(&maximize);
    if hover.is_none() && window_frame::maximize_hovered(ui.ctx()) && !maximize.has_focus() {
        hover = Some(State::Hover);
        ui.painter()
            .rect_filled(g.maximize, style.radius, theme.color(State::Hover));
    }
    let ink = foreground(theme, style.text, pointer_state(&minimize));
    let c = g.minimize.center();
    ui.painter().hline(c.x - 5. ..=c.x + 5., c.y, (1.3, ink));
    let stroke = Stroke::new(1.3, foreground(theme, style.text, hover));
    let c = g.maximize.center();
    if maximized {
        let back = Rect::from_center_size(c + vec2(1.5, -1.5), Vec2::splat(8.));
        ui.painter().add(Shape::line(
            vec![
                back.left_top() + vec2(0., 2.),
                back.left_top(),
                back.right_top(),
                back.right_bottom(),
                back.right_bottom() - vec2(2., 0.),
            ],
            stroke,
        ));
        ui.painter().rect_stroke(
            back.translate(vec2(-3., 3.)),
            0.,
            stroke,
            StrokeKind::Middle,
        );
    } else {
        ui.painter().rect_stroke(
            Rect::from_center_size(c, Vec2::splat(10.)),
            0.,
            stroke,
            StrokeKind::Middle,
        );
    }
    let mut close_ui = layout::child(
        ui,
        g.close,
        Id::new("close"),
        Layout::left_to_right(Align::Center),
    );
    close_ui.visuals_mut().override_text_color = Some(style.text);
    let close = widgets::close_button_at(&mut close_ui, g.close).on_hover_text(tr(zh, "Close"));
    let cmd = if close.clicked() {
        Some(ViewportCommand::Close)
    } else if minimize.clicked() {
        Some(ViewportCommand::Minimized(true))
    } else if maximize.clicked() || drag.double_clicked_by(PointerButton::Primary) {
        Some(ViewportCommand::Maximized(!maximized))
    } else if drag.drag_started_by(PointerButton::Primary)
        && ui.input(|i| i.pointer.press_origin().is_some_and(|p| g.drag.contains(p)))
        && !Popup::is_any_open(ui.ctx())
    {
        Some(ViewportCommand::StartDrag)
    } else {
        None
    };
    if let Some(cmd) = cmd {
        ui.ctx().send_viewport_cmd(cmd);
    }
}

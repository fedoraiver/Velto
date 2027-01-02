//! Painted controls keep egui in charge of hit testing, focus and activation.
use crate::theme::{Component, State, TextRole, Theme, close_colors, pointer_state};
use egui::*;

#[derive(Clone, Copy)]
pub enum Icon {
    Play,
    Pause,
    Stop,
    Silence,
    More,
    Grip,
    Close,
    Detach,
}

impl Icon {
    fn paint(self, p: &Painter, rect: Rect, size: f32, ink: Color32) {
        let c = rect.center();
        let scale = size.min(rect.width() - 2.).min(rect.height() - 2.).max(1.) / 14.;
        let at = |x, y| c + vec2(x, y) * scale;
        let stroke = Stroke::new((1.5 * scale).max(1.), ink);
        let line = |a, b| p.line_segment([a, b], stroke);
        match self {
            Self::Play => {
                p.add(Shape::convex_polygon(
                    vec![at(-4., -6.), at(6., 0.), at(-4., 6.)],
                    ink,
                    Stroke::NONE,
                ));
            }
            Self::Pause => {
                for x in [-3., 3.] {
                    p.rect_filled(
                        Rect::from_center_size(at(x, 0.), vec2(3., 11.) * scale),
                        1,
                        ink,
                    );
                }
            }
            Self::Stop => {
                p.rect_filled(Rect::from_center_size(c, Vec2::splat(10. * scale)), 1, ink);
            }
            Self::Silence => {
                p.rect_filled(Rect::from_min_max(at(-7., -2.5), at(-3., 2.5)), 0, ink);
                p.add(Shape::convex_polygon(
                    vec![at(-4., -2.5), at(0., -6.), at(0., 6.), at(-4., 2.5)],
                    ink,
                    Stroke::NONE,
                ));
                line(at(2., -2.5), at(7., 2.5));
                line(at(2., 2.5), at(7., -2.5));
            }
            Self::More | Self::Grip => {
                for d in [-5., 0., 5.] {
                    let pos = if matches!(self, Self::Grip) {
                        at(0., d)
                    } else {
                        at(d, 0.)
                    };
                    p.circle_filled(pos, 1.35 * scale, ink);
                }
            }
            Self::Close => {
                line(at(-4., -4.), at(4., 4.));
                line(at(-4., 4.), at(4., -4.));
            }
            Self::Detach => {
                line(at(-5., 5.), at(5., -5.));
                line(at(-2., -5.), at(5., -5.));
                line(at(5., -5.), at(5., 2.));
            }
        }
    }
}

pub(super) fn close(ui: &Ui, id: Id, rect: Rect, name: &str) -> Response {
    // Capture drags too so a press that leaves the button cannot move the
    // title bar underneath it. Cancel only this button's own capture.
    let mut r = ui.interact(rect, id, Sense::click_and_drag());
    if r.dragged() && ui.input(super::pointer_cancelled) {
        ui.ctx().stop_dragging();
    }
    // A short release just outside the button can still count as an egui
    // click. Keep keyboard and accessibility activation independent of it.
    if r.clicked() && !ui.input(|i| i.focused) {
        r.flags
            .remove(egui::response::Flags::CLICKED | egui::response::Flags::FAKE_PRIMARY_CLICKED);
    } else if r.clicked_by(PointerButton::Primary)
        && (!r.contains_pointer()
            || !r
                .interact_pointer_pos()
                .is_some_and(|pos| r.interact_rect.contains(pos)))
    {
        r.flags.remove(egui::response::Flags::CLICKED);
    }
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, r.enabled(), name));
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let (fill, ink) = close_colors(pointer_state(&r), v.text_color());
        let focus = if r.enabled() && r.has_focus() {
            v.text_cursor.stroke
        } else {
            Stroke::NONE
        };
        let p = ui.painter_at(rect);
        p.rect(
            rect,
            v.widgets.inactive.corner_radius,
            fill,
            focus,
            StrokeKind::Inside,
        );
        Icon::Close.paint(&p, rect, ui.spacing().icon_width, ink);
    }
    r.on_hover_cursor(CursorIcon::PointingHand)
}

pub struct Control<'a> {
    theme: &'a Theme,
    label: &'a str,
    name: &'a str,
    icon: Option<Icon>,
    selected: Option<bool>,
    tab: bool,
    quiet: bool,
    row: bool,
    draggable: bool,
    id: Option<Id>,
}

impl<'a> Control<'a> {
    pub fn new(theme: &'a Theme, label: &'a str) -> Self {
        Self {
            theme,
            label,
            name: label,
            icon: None,
            selected: None,
            tab: false,
            quiet: false,
            row: false,
            draggable: false,
            id: None,
        }
    }

    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }

    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    pub fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }

    pub fn tab(mut self, selected: bool) -> Self {
        self.tab = true;
        self.selected(selected).quiet().draggable()
    }

    pub fn draggable(mut self) -> Self {
        self.draggable = true;
        self
    }

    /// A full-width, left-aligned choice in a browser or navigation list.
    pub fn row(mut self, selected: bool) -> Self {
        self.row = true;
        self.selected(selected).quiet()
    }

    pub fn size(&self, ui: &Ui) -> Vec2 {
        let t = self.theme;
        let pad = t.padding + 1.;
        let height = ui.spacing().interact_size.y.max(24.);
        if self.row {
            return vec2(ui.available_width().max(1.), height);
        }
        if self.icon.is_some() {
            return Vec2::splat(height.max(t.font_id(TextRole::Icon).size + 8.));
        }
        let text = ui.painter().layout_no_wrap(
            self.label.into(),
            t.font_id(TextRole::Parameter),
            Color32::WHITE,
        );
        vec2(
            (text.size().x + 2. * pad).ceil().max(24.),
            height.max(text.size().y + 6.),
        )
    }

    /// Also used inside pinned headers, with the exact same rect for input and paint.
    pub fn at(self, ui: &Ui, id: Id, rect: Rect) -> Response {
        if matches!(self.icon, Some(Icon::Close)) {
            return close(ui, id, rect, self.name);
        }
        let sense = if self.draggable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let r = ui.interact(rect, id, sense);
        r.widget_info(|| match self.selected {
            Some(on) => WidgetInfo::selected(
                if self.tab || self.row {
                    WidgetType::SelectableLabel
                } else {
                    WidgetType::Checkbox
                },
                r.enabled(),
                on,
                self.name,
            ),
            None => WidgetInfo::labeled(WidgetType::Button, r.enabled(), self.name),
        });
        if r.gained_focus() {
            r.scroll_to_me(None);
        }
        if ui.is_rect_visible(rect) {
            let t = self.theme;
            let style = t.component(if self.tab {
                Component::Tabs
            } else {
                Component::Controls
            });
            let selected = self.selected == Some(true);
            let pointer = pointer_state(&r);
            let fill = if selected {
                t.color(State::Selected)
            } else if let Some(state) = pointer {
                t.color(state)
            } else if self.quiet {
                Color32::TRANSPARENT
            } else {
                style.fill
            };
            let stroke = if r.enabled() && r.has_focus() {
                Stroke::new(style.stroke.width.max(1.5), t.color(State::Focus))
            } else if let Some(state) = pointer {
                let edge = if selected {
                    t.color(state).lerp_to_gamma(t.accent, 0.65)
                } else {
                    t.accent
                };
                Stroke::new(style.stroke.width.max(1.), edge)
            } else if self.quiet {
                Stroke::NONE
            } else {
                style.stroke
            };
            let painter = ui.painter_at(rect);
            painter.rect(rect, style.radius, fill, stroke, StrokeKind::Inside);
            if selected && !self.row {
                let y = rect.bottom() - stroke.width - 1.5;
                painter.hline(rect.shrink(4.).x_range(), y, (2., t.accent));
            }
            let ink = if pointer.is_some() || selected {
                t.interaction_text(fill, style.text)
            } else if self.tab {
                t.muted
            } else {
                style.text
            };
            if let Some(icon) = self.icon {
                icon.paint(&painter, rect, t.font_id(TextRole::Icon).size, ink);
            } else {
                let mut font = t.font_id(TextRole::Parameter);
                font.size = font.size.min((rect.height() - 4.).max(9.));
                if self.row || self.tab {
                    let pad = if self.row {
                        t.padding
                    } else {
                        t.padding.min(2.)
                    };
                    let mut job = text::LayoutJob::simple_singleline(self.label.into(), font, ink);
                    job.wrap =
                        text::TextWrapping::truncate_at_width((rect.width() - pad * 2.).max(1.));
                    let galley = painter.layout_job(job);
                    let pos = if self.row {
                        rect.left_center() + vec2(pad, -galley.size().y * 0.5)
                    } else {
                        if galley.elided {
                            hint(r.clone(), self.label);
                        }
                        rect.center() - galley.size() * 0.5
                    };
                    painter.galley(pos, galley, ink);
                } else {
                    painter.text(rect.center(), Align2::CENTER_CENTER, self.label, font, ink);
                }
            }
        }
        if self.draggable && r.dragged_by(PointerButton::Primary) {
            ui.set_cursor_icon(CursorIcon::Grabbing);
            return r;
        }
        r.on_hover_cursor(if self.draggable {
            CursorIcon::Grab
        } else {
            CursorIcon::PointingHand
        })
    }
}

impl Widget for Control<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let (auto, rect) = ui.allocate_space(self.size(ui));
        let id = self.id.unwrap_or(auto);
        self.at(ui, id, rect)
    }
}

pub fn hint(response: Response, label: impl Into<String>) -> Response {
    let label = label.into();
    if label.is_empty() {
        response
    } else if response.enabled() {
        response.on_hover_text(label)
    } else {
        response.on_disabled_hover_text(label)
    }
}

pub fn menu(ui: &mut Ui, button: Control<'_>, contents: impl FnOnce(&mut Ui)) -> Response {
    if egui::containers::menu::is_in_menu(ui) {
        return ui.menu_button(button.label, contents).response;
    }
    let response = ui.add(button);
    Popup::menu(&response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(contents);
    response
}

pub fn scroll(id: Id, horizontal: bool) -> ScrollArea {
    let area = if horizontal {
        ScrollArea::horizontal()
    } else {
        ScrollArea::vertical()
    };
    area.id_salt(id).auto_shrink([false, true])
}

pub fn divider(ui: &mut Ui, theme: &Theme) {
    let (r, _) = ui.allocate_exact_size(
        vec2(1., ui.spacing().interact_size.y * 0.75),
        Sense::hover(),
    );
    ui.painter()
        .vline(r.center().x, r.y_range(), (theme.stroke, theme.line));
}

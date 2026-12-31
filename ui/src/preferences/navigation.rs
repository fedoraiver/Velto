//! The window, the page and the results each own their scroll position.
//! A search destination reuses the live page and its pending editor state.
mod reset;
mod sections;
mod sidebar;
#[cfg(test)]
mod tests;

use super::*;
use crate::widgets;
use catalog::Item;
use egui::collapsing_header::CollapsingState;

const GROUPS: &[(&str, &[usize])] = &[
    ("Interface", &[0, 1, 3]),
    ("Sound and devices", &[AUDIO_DEVICES, MIDI_PORTS, 7]),
    ("Interaction", &[KEYBOARD, 5]),
    ("Projects and collaboration", &[HISTORY_SETTINGS, 11, 9, 10]),
];

fn top_page(page: usize) -> usize {
    if page == MOUSE { KEYBOARD } else { page }
}

pub(super) fn group_name(page: usize) -> &'static str {
    GROUPS
        .iter()
        .find(|(_, pages)| pages.contains(&top_page(page)))
        .expect("Settings group")
        .0
}

fn page_name(page: usize) -> &'static str {
    PAGES
        .iter()
        .find(|(id, _)| *id == top_page(page))
        .expect("Settings page")
        .1
}

#[derive(Default)]
pub(super) struct State {
    query: String,
    modified: bool,
    focus: bool,
    composing: bool,
    filter: Option<usize>,
    results_top: bool,
    destination: Option<Destination>,
    reset: Option<reset::Scope>,
}

#[derive(Clone, Copy)]
struct Destination {
    target: &'static str,
    action: bool,
    started: Option<f64>,
}

impl State {
    fn active(&self) -> bool {
        self.modified || !self.query.trim().is_empty()
    }

    fn results(&self) -> bool {
        self.active() && self.destination.is_none()
    }

    fn filter(&mut self, page: Option<usize>) {
        self.filter = page;
        self.results_top = true;
        self.destination = None;
    }

    fn accepts(&self, item: &Item) -> bool {
        self.filter.is_none_or(|page| page == top_page(item.page))
    }
}

fn expand(ctx: &Context, id: Id) {
    let mut state = CollapsingState::load_with_default_open(ctx, id, true);
    state.set_open(true);
    state.store(ctx);
}

fn search_id() -> Id {
    Id::new(("preferences", "search"))
}

fn search_uncovered(ctx: &Context) -> bool {
    !Popup::is_any_open(ctx)
        && !ctx.any_popup_open()
        && ctx.memory(|m| m.top_modal_layer().is_none())
}

impl Preferences {
    pub(crate) fn focus_search(&mut self) {
        if self.navigation.reset.is_some() {
            return;
        }
        self.open = true;
        self.navigation.focus = true;
        self.navigation.destination = None;
    }

    pub(super) fn expand_for_search(&self, ctx: &Context) {
        if self.navigation.focus && search_uncovered(ctx) {
            let window = Id::new("preferences");
            expand(ctx, window.with("collapsing"));
            ctx.move_to_top(LayerId::new(Order::Middle, window));
            crate::floating::Target::Settings.activate(ctx);
        }
    }

    // egui relinquishes focus before dispatch for a cancelled single-line
    // edit. Only the search field can pass that cancellation to its filter.
    pub(crate) fn search_can_clear(&self, previous: Id) -> bool {
        self.open
            && previous == search_id()
            && !self.navigation.composing
            && self.navigation.reset.is_none()
            && (!self.navigation.query.is_empty() || self.navigation.modified)
    }

    pub(crate) fn clear_search(&mut self) -> bool {
        let nav = &mut self.navigation;
        if !self.open || nav.reset.is_some() || (nav.query.is_empty() && !nav.modified) {
            return false;
        }
        nav.query.clear();
        nav.composing = false;
        nav.modified = false;
        nav.filter(None);
        true
    }

    fn change_page(&mut self, page: usize) {
        if self.page != page {
            self.keyboard.cancel();
            self.learn.cancel();
            self.page = page;
        }
    }

    fn reveal(&mut self, item: &Item) {
        self.change_page(item.page);
        if item.page == 1 {
            self.appearance.select_section(item.target);
        } else if item.page == 10 {
            self.collaboration.select_section(&item.id);
        }
        if item.page == KEYBOARD {
            self.keyboard
                .reveal_setting(&item.id, item.layer.as_deref());
        }
        self.navigation.destination = Some(Destination {
            target: match item.id.as_str() {
                "package.links" => "Package media links",
                "jobs" => "Jobs and logs",
                "session.access" | "session.follow" => "Participants in this session",
                "audio.monitor" => "Monitor through track",
                "note_drag" | "clip_drag" => "Dragging notes and clips",
                "keys" => "All bindings",
                _ => item.target,
            },
            action: item.id == "keys" || item.id.starts_with("action:"),
            started: None,
        });
    }

    fn search(&mut self, ui: &mut Ui, extensions: &Extensions, compact: bool) {
        let zh = self.zh;
        let nav = &mut self.navigation;
        let mut clear = false;
        let mut changed = false;
        let mut focused = false;
        let inline = compact && ui.available_width() >= 350.;
        let toggle = |ui: &mut Ui, modified: &mut bool| {
            ui.checkbox(modified, tr(zh, "Only modified")).changed()
        };
        ui.horizontal(|ui| {
            let hint = tr(zh, "Search settings");
            let toggle_width = if inline {
                let label = ui.painter().layout_no_wrap(
                    tr(zh, "Only modified"),
                    TextStyle::Button.resolve(ui.style()),
                    ui.visuals().text_color(),
                );
                label.size().x
                    + ui.spacing().icon_width
                    + ui.spacing().icon_spacing
                    + ui.spacing().item_spacing.x
                    + 2. * ui.spacing().button_padding.x
            } else {
                0.
            };
            let field_id = search_id();
            let clear_width = ui.spacing().interact_size.y.max(24.);
            let margin = Margin {
                left: 23,
                right: 4,
                top: 5,
                bottom: 5,
            };
            let reserved =
                toggle_width + clear_width + ui.spacing().item_spacing.x + margin.sum().x;
            let width = (ui.available_width() - reserved).max(32.);
            // Inspect the composition before the native editor consumes it.
            if ui.memory(|m| m.has_focus(field_id)) {
                ui.input(|i| {
                    for event in &i.events {
                        match event {
                            Event::Ime(ImeEvent::Preedit { text, .. }) => {
                                nav.composing = !text.is_empty();
                            }
                            Event::Ime(_) => nav.composing = false,
                            _ => {}
                        }
                    }
                });
            }
            let input = widgets::text_field(
                ui,
                TextEdit::singleline(&mut nav.query)
                    .id(field_id)
                    .hint_text(&hint)
                    .desired_width(width)
                    .margin(margin),
            );
            // A printable shortcut can also emit a Text event. Give the field
            // focus after it has processed this pass, so it won't type the key.
            if nav.focus && !ui.is_sizing_pass() && search_uncovered(ui.ctx()) {
                input.request_focus();
                nav.focus = false;
                focused = true;
            }
            let brush = ui.painter_at(input.rect);
            let glass = input.rect.left_center() + vec2(10., -1.);
            let ink = Stroke::new(1.3, ui.visuals().weak_text_color());
            brush.circle_stroke(glass, 4., ink);
            brush.line_segment([glass + vec2(3., 3.), glass + vec2(6., 6.)], ink);
            focused |= input.gained_focus() || input.clicked();
            changed = input.changed();
            if !input.has_focus() {
                nav.composing = false;
            }
            input.on_hover_text(extensions.hints.tooltip(Action::SearchSettings.id(), hint));
            if !nav.query.is_empty() {
                clear = ui
                    .add_sized(vec2(clear_width, clear_width), Button::new("×").small())
                    .on_hover_text(tr(zh, "Clear search"))
                    .clicked();
            } else if inline {
                ui.add_space(clear_width + ui.spacing().item_spacing.x);
            }
            if inline {
                changed |= toggle(ui, &mut nav.modified);
            }
        });
        if !inline {
            changed |= toggle(ui, &mut nav.modified);
        }
        if focused || changed {
            self.keyboard.cancel();
            self.learn.cancel();
            nav.destination = None;
        }
        if clear {
            nav.query.clear();
            nav.focus = true;
        }
        if changed || clear {
            nav.filter(None);
        }
    }

    pub(super) fn contents(
        &mut self,
        ui: &mut Ui,
        d: &mut Desktop,
        extensions: &mut Extensions,
        state: &velto_protocol::Status,
        document: Option<&velto_protocol::Document>,
        connected: bool,
    ) -> Option<Value> {
        let area = ui.available_rect_before_wrap();
        // Children can have wide grids. Clip each pane independently so a
        // change of page cannot move the title, search field or sidebar.
        ui.set_min_size(area.size());
        let compact = area.width() < 680.;
        let mut left = area;
        let mut right = area;
        if !compact {
            left.set_width((d.theme.font * 15.).clamp(204., 252.));
            right.min.x = left.right() + 12.;
            ui.painter()
                .vline(left.right(), left.y_range(), ui.visuals().window_stroke);
            left.max.x -= 8.;
        }
        let mut nav = pane(ui, "settings-navigation", left);
        self.search(&mut nav, extensions, compact);
        let hits = if self.navigation.active() {
            catalog::results(
                d,
                &self.navigation.query,
                self.navigation.modified,
                self.zh,
                catalog::Sources {
                    extensions,
                    backups: &self.backups,
                    status: state,
                },
            )
        } else {
            Vec::new()
        };
        if !compact {
            nav.separator();
            ScrollArea::vertical()
                .id_salt("categories")
                .min_scrolled_height(0.)
                .auto_shrink([false, false])
                .show(&mut nav, |ui| {
                    self.categories(ui, &d.theme, &hits, false);
                });
        } else {
            right.min.y = nav.cursor().top();
        }

        let margin = ((right.width() - 880.) / 2.).max(0.);
        let mut body = pane(ui, "settings-body", right.shrink2(vec2(margin, 0.)));
        self.breadcrumb(&mut body, d, &hits, compact);
        body.separator();
        // Opening search must not initialize the last page's live editor.
        if !self.navigation.active()
            && (self.navigation.focus || ui.memory(|m| m.has_focus(search_id())))
        {
            body.weak(tr(self.zh, "Search by name, keyword or shortcut."));
            return None;
        }
        let results = self.navigation.results();
        if results {
            // A sidebar filter can leave the destination without using Back.
            self.keyboard.cancel();
            self.learn.cancel();
        }
        let mut scroll = ScrollArea::both()
            .id_salt(("settings-content", (!results).then_some(self.page)))
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
            .min_scrolled_width(0.)
            .animated(d.theme.interface_animations);
        if results && std::mem::take(&mut self.navigation.results_top) {
            scroll = scroll.scroll_offset(Vec2::ZERO);
        }
        scroll
            .show(&mut body, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = ui.spacing().item_spacing.y.max(5.);
                if results {
                    self.search_results(ui, d, &hits);
                    None
                } else {
                    ui.push_id(("page", self.page), |ui| {
                        self.page_contents(ui, d, extensions, state, document, connected)
                    })
                    .inner
                }
            })
            .inner
    }

    fn breadcrumb(&mut self, ui: &mut Ui, d: &Desktop, hits: &[Item], compact: bool) {
        let zh = self.zh;
        let t = |s| tr(zh, s);
        let back = self.navigation.destination.is_some();
        let page = if self.navigation.results() {
            self.navigation.filter
        } else {
            Some(self.page)
        };
        let title = if let Some(page) = page {
            if compact {
                t(page_name(page))
            } else {
                format!("{}  /  {}", t(group_name(page)), t(page_name(page)))
            }
        } else {
            format!("{}  ({})", t("Search results"), hits.len())
        };
        ui.horizontal(|ui| {
            if back
                && ui
                    .button(if compact {
                        "←".to_owned()
                    } else {
                        t("Back to results")
                    })
                    .on_hover_text(t("Back to results"))
                    .clicked()
            {
                self.keyboard.cancel();
                self.learn.cancel();
                self.navigation.destination = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.reset_menu(ui, d, page);
                if compact {
                    let combo = ComboBox::from_id_salt("categories")
                        .selected_text(&title)
                        .width(ui.available_width().max(1.))
                        .truncate();
                    widgets::dropdown(ui, combo, |ui| {
                        self.categories(ui, &d.theme, hits, true);
                    })
                    .on_hover_text(title);
                } else {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(Label::new(RichText::new(title).strong()).truncate());
                    });
                }
            });
        });
    }

    fn search_results(&mut self, ui: &mut Ui, d: &mut Desktop, hits: &[Item]) {
        let zh = self.zh;
        let t = |s| tr(zh, s);
        let matches = hits
            .iter()
            .filter(|item| self.navigation.accepts(item))
            .count();
        if self.navigation.filter.is_some() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{}  ({matches})", t("Search results")));
                if ui.link(t("All results")).clicked() {
                    self.navigation.filter(None);
                }
            });
        }
        if matches == 0 {
            ui.strong(t("No matching settings"));
            ui.weak(t("Try another name or clear the filters."));
            if ui.button(t("Clear filters")).clicked() {
                self.clear_search();
            }
            return;
        }
        // Finish the full list on a click. Shortening it mid-frame would
        // clamp the saved offset before the user returned from a page.
        let mut selected = None;
        for item in hits {
            if self.navigation.accepts(item)
                && ui
                    .push_id(&item.id, |ui| {
                        sections::card(ui, None, |ui| catalog::row(ui, d, item, self.zh))
                    })
                    .inner
            {
                selected = Some(item);
            }
        }
        if let Some(item) = selected {
            self.reveal(item);
        }
    }
}

fn pane(ui: &mut Ui, id: &'static str, rect: Rect) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
    child.shrink_clip_rect(rect);
    child
}

use super::*;

impl Preferences {
    pub(super) fn categories(
        &mut self,
        ui: &mut Ui,
        theme: &theme::Theme,
        hits: &[Item],
        popup: bool,
    ) {
        let zh = self.zh;
        let active = self.navigation.active();
        let results = self.navigation.results();
        ui.spacing_mut().item_spacing.y = 2.;
        if popup {
            ui.set_min_width(194.);
        }
        if active
            && ui
                .selectable_label(
                    results && self.navigation.filter.is_none(),
                    format!("{}  ({})", tr(zh, "All results"), hits.len()),
                )
                .clicked()
        {
            self.navigation.filter(None);
            if popup {
                ui.close();
            }
        }
        for &(group, pages) in GROUPS {
            ui.add_space(6.);
            ui.horizontal_wrapped(|ui| {
                let label = tr(zh, group);
                ui.add(Label::new(RichText::new(label).weak().small().strong()).wrap());
                if active {
                    let count = hits
                        .iter()
                        .filter(|item| pages.contains(&top_page(item.page)))
                        .count();
                    ui.weak(count.to_string());
                }
            });
            for &page in pages {
                let count = active.then(|| {
                    hits.iter()
                        .filter(|item| top_page(item.page) == page)
                        .count()
                });
                let selected = if results {
                    self.navigation.filter == Some(page)
                } else {
                    top_page(self.page) == page
                };
                let title = tr(zh, page_name(page));
                if category(ui, theme, page, &title, selected, count).clicked() {
                    if active {
                        self.navigation.filter(Some(page));
                    } else if !selected {
                        self.change_page(page);
                    }
                    if popup {
                        ui.close();
                    }
                }
            }
        }
    }
}

fn category(
    ui: &mut Ui,
    theme: &theme::Theme,
    page: usize,
    label: &str,
    selected: bool,
    count: Option<usize>,
) -> Response {
    let height = (ui.spacing().interact_size.y + 4.).max(29.);
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), height));
    let id = ui.id().with(("settings-page", page));
    let response = widgets::Control::new(theme, "")
        .name(label)
        .row(selected)
        .at(ui, id, rect);
    if ui.is_rect_visible(rect) {
        let p = ui.painter_at(rect);
        let ink = if selected {
            p.rect_filled(
                Rect::from_center_size(rect.left_center() + vec2(2., 0.), vec2(3., height * 0.55)),
                1,
                theme.accent,
            );
            theme.interaction_text(theme.color(theme::State::Selected), theme.text)
        } else if response.hovered() {
            theme.interaction_text(theme.color(theme::State::Hover), theme.text)
        } else {
            theme.text
        };
        icon(&p, rect.left_center() + vec2(16., 0.), page, ink);
        let mut width = rect.width() - 38.;
        if let Some(count) = count {
            let count_rect = p.text(
                rect.right_center() - vec2(6., 0.),
                Align2::RIGHT_CENTER,
                count,
                TextStyle::Small.resolve(ui.style()),
                ink,
            );
            width -= count_rect.width() + 4.;
        }
        let mut line = text::LayoutJob::simple_singleline(
            label.to_owned(),
            TextStyle::Button.resolve(ui.style()),
            ink,
        );
        line.wrap = text::TextWrapping::truncate_at_width(width.max(1.));
        let galley = p.layout_job(line);
        let elided = galley.elided;
        p.galley(
            rect.left_center() + vec2(30., -galley.size().y * 0.5),
            galley,
            ink,
        );
        if elided {
            return response.on_hover_text(label);
        }
    }
    response
}

// Small line icons are independent of the installed text and CJK fonts.
fn icon(p: &Painter, center: Pos2, page: usize, ink: Color32) {
    let stroke = Stroke::new(1.3, ink);
    let at = |x, y| center + vec2(x, y);
    let line = |x, y, u, v| {
        p.line_segment([at(x, y), at(u, v)], stroke);
    };
    let box_at = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(at(x, y), vec2(w, h)),
            1,
            stroke,
            StrokeKind::Inside,
        );
    };
    match page {
        0 => {
            for (x, y) in [(-2., -5.), (3., 0.), (-1., 5.)] {
                line(-6., y, 6., y);
                line(x, y - 2., x, y + 2.);
            }
        }
        1 => {
            p.circle_stroke(center, 6., stroke);
            for (x, y) in [(-3., -1.), (0., -3.), (3., -1.), (0., 3.)] {
                p.circle_filled(at(x, y), 1.1, ink);
            }
        }
        3 => {
            box_at(-7., -6., 14., 12.);
            line(-2., -6., -2., 6.);
            line(-2., 0., 6., 0.);
        }
        AUDIO_DEVICES => {
            for (x, h) in [(-6., 2.), (-3., 5.), (0., 7.), (3., 4.), (6., 2.)] {
                line(x, -h, x, h);
            }
        }
        MIDI_PORTS => {
            p.circle_stroke(center, 6.5, stroke);
            for (x, y) in [(-4., 0.), (-2.5, -3.), (0., -4.), (2.5, -3.), (4., 0.)] {
                p.circle_filled(at(x, y), 0.9, ink);
            }
            line(0., 4., 0., 6.);
        }
        7 => {
            box_at(-5., -3., 10., 7.);
            line(-3., -6., -3., -3.);
            line(3., -6., 3., -3.);
            line(0., 3., 0., 7.);
        }
        KEYBOARD => {
            box_at(-7., -5., 14., 10.);
            for x in [-4., 0., 4.] {
                line(x - 0.8, -1.5, x + 0.8, -1.5);
            }
            line(-4., 2., 4., 2.);
        }
        5 => {
            for (x, y) in [(-6., -5.), (1., -7.), (-6., 2.), (1., 2.)] {
                box_at(x, y, 5., 5.);
            }
        }
        HISTORY_SETTINGS => {
            p.circle_stroke(center, 6., stroke);
            line(0., -4., 0., 0.);
            line(0., 0., 3., 2.);
        }
        11 => {
            box_at(-6., -5., 12., 11.);
            line(-5., -2., 5., -2.);
            line(-2., 1., 2., 1.);
        }
        9 => {
            box_at(-7., -6., 11., 9.);
            line(-3., 6., 7., 6.);
            line(7., 6., 7., -3.);
        }
        10 => {
            for x in [-3.5, 3.5] {
                p.circle_stroke(at(x, -3.), 2.3, stroke);
                box_at(x - 3., 1., 6., 5.);
            }
        }
        _ => {}
    }
}

use super::Preferences;
use crate::{
    theme::{TextRole, Theme},
    tr,
    widgets::Control,
};
use egui::{Color32, Rect, Ui, pos2, vec2};

pub(super) struct Geometry {
    pub(super) logo: Rect,
    pub(super) wordmark: bool,
    pub(super) warning: Rect,
    pub(super) warning_label: String,
    pub(super) menus: Rect,
    pub(super) compact: bool,
    pub(super) drag: Rect,
    pub(super) settings: Rect,
    pub(super) settings_icon: bool,
    pub(super) minimize: Rect,
    pub(super) maximize: Rect,
    pub(super) close: Rect,
}

fn take(row: &mut Rect, width: f32, left: bool) -> Rect {
    let width = width.clamp(0., row.width().max(0.));
    let mut slot = *row;
    if left {
        row.min.x += width;
        slot.max.x = row.min.x;
    } else {
        row.max.x -= width;
        slot.min.x = row.max.x;
    }
    slot
}

impl Geometry {
    pub(super) fn menu_width(ui: &Ui, theme: &Theme, zh: bool, scripts: bool) -> f32 {
        ["File", "Edit", "View", "Tools", "Scripts", "Layout"]
            .into_iter()
            .filter(|&key| scripts || key != "Scripts")
            .map(|key| Control::new(theme, &tr(zh, key)).size(ui).x + ui.spacing().item_spacing.x)
            .sum()
    }

    pub(super) fn new(
        ui: &Ui,
        theme: &Theme,
        prefs: &Preferences,
        zh: bool,
        controls: bool,
        menu_width: Option<impl FnOnce() -> f32>,
        warning: Option<&str>,
    ) -> Self {
        // Keep the outer resize strip free, including at the top right corner.
        let mut row = ui.max_rect().shrink2(vec2(4., 4.));
        let button = if controls {
            prefs.button_width().min(row.width() / 7.)
        } else {
            0.
        };
        let close = take(&mut row, button, false);
        let maximize = take(&mut row, button, false);
        let minimize = take(&mut row, button, false);
        let gap = ui.spacing().item_spacing.x;
        let width = |key| Control::new(theme, &tr(zh, key)).size(ui).x;
        let project = menu_width.is_some();
        // A forced compact menu needs neither the script registry nor expanded labels.
        let full = menu_width
            .filter(|_| !prefs.compact_menu)
            .map_or(0., |measure| measure());
        let mut settings_width = if project { width("Settings") + gap } else { 0. };
        let icon = row.height().clamp(24., 32.) + 4.;
        let brand = if prefs.wordmark {
            ui.painter()
                .layout_no_wrap(
                    "Velto".into(),
                    theme.font_id(TextRole::Title),
                    Color32::WHITE,
                )
                .size()
                .x
                .ceil()
                + 10.
        } else {
            0.
        };
        let available = (row.width() - icon - settings_width).max(0.);
        let mut warning_label = warning.map(|key| tr(zh, key)).unwrap_or_default();
        let mut warning_width =
            warning.map_or(0., |_| Control::new(theme, &warning_label).size(ui).x + gap);
        let title = 100.;
        let compact = prefs.compact_menu || full + title + warning_width > available;
        let menu_width = if !project {
            0.
        } else if compact {
            width("Menu") + gap
        } else {
            full
        };
        if warning.is_some() && menu_width + title + warning_width > available {
            warning_label = "!".into();
            warning_width = 26.;
        }
        let wordmark = prefs.wordmark && menu_width + title + warning_width + brand <= available;
        let logo = take(&mut row, icon + if wordmark { brand } else { 0. }, true);
        let warning = take(&mut row, warning_width, true);
        let menus = take(&mut row, menu_width, true);
        let settings_icon = project && row.width() < settings_width + 60.;
        if settings_icon {
            settings_width = 28.;
        }
        let settings = take(&mut row, settings_width, prefs.settings_left);
        Self {
            logo,
            wordmark,
            warning,
            warning_label,
            menus,
            compact,
            drag: row,
            settings,
            settings_icon,
            minimize,
            maximize,
            close,
        }
    }

    pub(super) fn caption(&self, center: f32, width: f32) -> Rect {
        // The two sides seldom have equal widths. Stay centered on the window
        // until either edge would collide, then slide inside the free space.
        let width = width.min(self.drag.width()).max(0.);
        let left = (center - width * 0.5)
            .min(self.drag.right() - width)
            .max(self.drag.left());
        Rect::from_min_size(pos2(left, self.drag.top()), vec2(width, self.drag.height()))
    }
}

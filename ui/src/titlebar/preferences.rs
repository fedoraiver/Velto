use crate::{
    theme::{TextRole, Theme},
    tr,
};
use egui::{Color32, Slider, Ui};
use serde::{Deserialize, Serialize};

const HEIGHT: std::ops::RangeInclusive<u8> = 28..=56;
const BUTTON_WIDTH: std::ops::RangeInclusive<u8> = 28..=52;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    height: u8,
    button_width: u8,
    background: Option<Color32>,
    text: Option<Color32>,
    pub(super) wordmark: bool,
    pub(super) compact_menu: bool,
    pub(super) settings_left: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            height: 32,
            button_width: 36,
            background: None,
            text: None,
            wordmark: true,
            compact_menu: false,
            settings_left: false,
        }
    }
}

impl Preferences {
    pub fn height(&self, theme: &Theme) -> f32 {
        let requested = self.height.clamp(*HEIGHT.start(), *HEIGHT.end());
        f32::from(requested)
            .max(theme.font_id(TextRole::Parameter).size.max(theme.font) + 16.)
            .max(theme.font_id(TextRole::Title).size + 10.)
    }

    pub(super) fn button_width(&self) -> f32 {
        self.button_width
            .clamp(*BUTTON_WIDTH.start(), *BUTTON_WIDTH.end())
            .into()
    }

    pub(super) fn theme(&self, mut theme: Theme) -> Theme {
        if let Some(background) = self.background {
            theme.panel = background;
        }
        if let Some(text) = self.text {
            theme.text = text;
            theme.components.controls.text = Some(text);
        }
        theme
    }

    pub fn ui(&mut self, ui: &mut Ui, zh: bool) {
        let t = |key| tr(zh, key);
        ui.collapsing(t("Title bar"), |ui| {
            ui.add(Slider::new(&mut self.height, HEIGHT).text(t("Height")));
            ui.add(
                Slider::new(&mut self.button_width, BUTTON_WIDTH).text(t("Window button width")),
            );
            ui.checkbox(&mut self.wordmark, t("Show Velto wordmark"));
            ui.checkbox(&mut self.compact_menu, t("Always collapse menus"));
            ui.checkbox(
                &mut self.settings_left,
                t("Place Settings beside the menus"),
            );
            let visuals = ui.visuals();
            for (label, color, base) in [
                ("Background", &mut self.background, visuals.window_fill),
                ("Text", &mut self.text, visuals.text_color()),
            ] {
                ui.horizontal(|ui| {
                    let mut custom = color.is_some();
                    if ui.checkbox(&mut custom, t(label)).changed() {
                        *color = custom.then_some(base);
                    }
                    if let Some(value) = color {
                        ui.color_edit_button_srgba(value);
                    }
                });
            }
            if ui.button(t("Reset title bar")).clicked() {
                *self = Self::default();
            }
        });
    }
}

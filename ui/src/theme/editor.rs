use super::{Appearance, Component, PanelOverride, State, TextRole, Theme, ZOOM_PERCENT};
use crate::{custom_panels::Library, icon, layout::Panel, tr};
use egui::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Section {
    #[default]
    Palette,
    Type,
    Geometry,
    States,
    Components,
    Panels,
    Json,
}

#[derive(Default)]
pub struct Editor {
    section: Section,
    panel: Option<Panel>,
    component: Option<Component>,
    buffer: String,
    error: Option<String>,
}

impl Theme {
    fn palette(&mut self) -> [(&'static str, &mut Color32); 9] {
        [
            ("Background", &mut self.bg),
            ("Panel", &mut self.panel),
            ("Control", &mut self.raised),
            ("Divider", &mut self.line),
            ("Text", &mut self.text),
            ("Secondary", &mut self.muted),
            ("Accent", &mut self.accent),
            ("Meter", &mut self.success),
            ("Warning", &mut self.warning),
        ]
    }

    // Presets only replace the palette. Keep custom sizes, zoom and explicit overrides.
    fn presets(&mut self, ui: &mut Ui, zh: bool) {
        let graphite = Theme::default().palette().map(|(_, color)| *color);
        let paper = [
            [237, 240, 243],
            [250, 251, 252],
            [225, 230, 236],
            [180, 189, 199],
            [28, 37, 47],
            [78, 92, 106],
            [15, 84, 146],
            [20, 114, 80],
            [155, 74, 16],
        ]
        .map(|[r, g, b]| Color32::from_rgb(r, g, b));
        let contrast = [
            [4, 6, 9],
            [15, 18, 23],
            [35, 39, 46],
            [133, 142, 153],
            [255, 255, 255],
            [203, 211, 221],
            [100, 220, 255],
            [118, 255, 179],
            [255, 204, 89],
        ]
        .map(|[r, g, b]| Color32::from_rgb(r, g, b));
        ui.horizontal_wrapped(|ui| {
            for (name, palette) in [
                ("Graphite", graphite),
                ("Paper", paper),
                ("High contrast", contrast),
            ] {
                let selected = self.palette().map(|(_, c)| *c) == palette;
                if ui.selectable_label(selected, tr(zh, name)).clicked() {
                    for ((_, color), value) in self.palette().into_iter().zip(palette) {
                        *color = value;
                    }
                }
            }
        });
    }
}

impl Editor {
    pub fn draw(&mut self, ui: &mut Ui, appearance: &mut Appearance, library: &Library, zh: bool) {
        let t = |s| tr(zh, s);
        let panel = self
            .panel
            .filter(|p| library.contains(*p))
            .unwrap_or(Panel::Mixer);
        let width = ui.available_width();
        ui.spacing_mut().slider_width = (width * 0.32).clamp(65., 160.);
        appearance.base.presets(ui, zh);
        let preview = if self.section == Section::Panels {
            appearance.for_panel(panel)
        } else {
            appearance.base
        };
        let title = if self.section == Section::Panels {
            panel.title(zh, library)
        } else {
            t("Mixer")
        };
        preview_strip(ui, &preview, zh, title);
        ui.horizontal_wrapped(|ui| {
            for (id, name) in [
                (Section::Palette, "Palette"),
                (Section::Type, "Type"),
                (Section::Geometry, "Sizing"),
                (Section::States, "States"),
                (Section::Components, "Components"),
                (Section::Panels, "Panels"),
                (Section::Json, "JSON"),
            ] {
                ui.selectable_value(&mut self.section, id, t(name));
            }
        });
        ui.separator();
        let v = &mut appearance.base;
        match self.section {
            Section::Palette => {
                ui.add(
                    Slider::new(&mut v.zoom_percent, ZOOM_PERCENT)
                        .suffix("%")
                        .text(t("Interface zoom")),
                );
                ui.checkbox(&mut v.reduced_motion, t("Reduce motion"));
                let columns = if width >= v.font * 24. { 2 } else { 1 };
                Grid::new("palette")
                    .num_columns(2 * columns)
                    .show(ui, |ui| {
                        for (i, (key, color)) in v.palette().into_iter().enumerate() {
                            ui.color_edit_button_srgba(color);
                            ui.label(t(key));
                            if (i + 1) % columns == 0 {
                                ui.end_row();
                            }
                        }
                    });
            }
            Section::Type => {
                ui.add(Slider::new(&mut v.font, 10.0..=20.).text(t("Font size")));
                ui.checkbox(
                    &mut v.typography.proportional_values,
                    t("Proportional numbers"),
                );
                inherit_hint(ui, zh);
                for role in TextRole::CUSTOM {
                    let size = v.font_id(role).size;
                    number(
                        ui,
                        t(role.label()),
                        v.typography.size_mut(role),
                        size,
                        9.0..=24.,
                    );
                }
            }
            Section::Geometry => {
                ui.add(Slider::new(&mut v.padding, 2.0..=12.).text(t("Spacing")));
                ui.add(Slider::new(&mut v.radius, 0..=12).text(t("Corner radius")));
                ui.add(Slider::new(&mut v.stroke, 0.0..=3.).text(t("Stroke")));
                ui.add(Slider::new(&mut v.shadow, 0..=32).text(t("Shadow blur")));
                ui.separator();
                ui.add(Slider::new(&mut v.row, 38.0..=152.).text(t("Track height")));
                ui.add(Slider::new(&mut v.piano_row, 10.0..=30.).text(t("Piano row height")));
                ui.checkbox(&mut v.velocity_lane, t("Velocity lane"));
                ui.add(Slider::new(&mut v.strip, 92.0..=190.).text(t("Mixer width")));
                ui.add(Slider::new(&mut v.fader, 12.0..=40.).text(t("Fader width")));
            }
            Section::States => {
                inherit_hint(ui, zh);
                let parent = *v;
                for (key, value, state) in [
                    ("Hover", &mut v.semantic.hover, State::Hover),
                    ("Pressed", &mut v.semantic.pressed, State::Pressed),
                    ("Selected", &mut v.semantic.selected, State::Selected),
                    ("Focus", &mut v.semantic.focus, State::Focus),
                    ("Error", &mut v.semantic.error, State::Error),
                ] {
                    color(ui, t(key), value, parent.color(state));
                }
                ui.add(Slider::new(&mut v.disabled_alpha, 0.2..=0.9).text(t("Disabled opacity")));
            }
            Section::Components => {
                let component = self.component.get_or_insert(Component::Controls);
                ui.horizontal_wrapped(|ui| {
                    for (id, name) in [
                        (Component::Controls, "Controls"),
                        (Component::Tabs, "Tabs"),
                        (Component::Timecode, "Timecode"),
                    ] {
                        ui.selectable_value(component, id, t(name));
                    }
                });
                inherit_hint(ui, zh);
                let parent = v.component(*component);
                let patch = v.components.get_mut(*component);
                color(ui, t("Fill"), &mut patch.fill, parent.fill);
                color(ui, t("Text"), &mut patch.text, parent.text);
                number(
                    ui,
                    t("Corner radius"),
                    &mut patch.radius,
                    parent.radius,
                    0..=12,
                );
                number(
                    ui,
                    t("Stroke"),
                    &mut patch.stroke,
                    parent.stroke.width,
                    0.0..=3.,
                );
                if ui.button(t("Reset component")).clicked() {
                    *patch = Default::default();
                }
            }
            Section::Panels => {
                let current = self.panel.get_or_insert(panel);
                *current = panel;
                ComboBox::from_id_salt("theme-panel")
                    .selected_text(current.title(zh, library))
                    .width((width - 16.).min(230.))
                    .truncate()
                    .show_ui(ui, |ui| {
                        for p in library.all() {
                            ui.selectable_value(current, p, p.title(zh, library))
                                .on_hover_text(p.id());
                        }
                    });
                inherit_hint(ui, zh);
                let id = current.id();
                let mut patch = appearance
                    .panel_overrides
                    .get(&id)
                    .copied()
                    .unwrap_or_default();
                color(ui, t("Background"), &mut patch.bg, v.bg);
                color(ui, t("Panel"), &mut patch.panel, v.panel);
                color(ui, t("Text"), &mut patch.text, v.text);
                color(ui, t("Accent"), &mut patch.accent, v.accent);
                number(ui, t("Spacing"), &mut patch.padding, v.padding, 2.0..=12.);
                number(ui, t("Corner radius"), &mut patch.radius, v.radius, 0..=12);
                if ui.button(t("Reset panel style")).clicked() || patch == PanelOverride::default()
                {
                    appearance.panel_overrides.remove(&id);
                } else {
                    appearance.panel_overrides.insert(id, patch);
                }
            }
            Section::Json => self.json(ui, appearance, zh),
        }
        ui.separator();
        if ui.button(t("Reset theme")).clicked() {
            *appearance = Appearance::default();
            self.error = None;
        }
    }

    fn json(&mut self, ui: &mut Ui, appearance: &mut Appearance, zh: bool) {
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr(zh, "Copy theme JSON")).clicked() {
                self.buffer = serde_json::to_string_pretty(appearance).expect("Serializable theme");
                ui.ctx().copy_text(self.buffer.clone());
                self.error = None;
            }
            if ui.button(tr(zh, "Apply JSON")).clicked() {
                match Appearance::from_json(&self.buffer) {
                    Ok(theme) => {
                        *appearance = theme;
                        self.error = None;
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        });
        if let Some(message) = &self.error {
            ui.colored_label(appearance.color(State::Error), message);
        }
        ScrollArea::vertical()
            .id_salt("theme-json")
            .max_height(150.)
            .show(ui, |ui| {
                ui.add(
                    TextEdit::multiline(&mut self.buffer)
                        .code_editor()
                        .desired_rows(5)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr(zh, "Paste theme JSON")),
                );
            });
    }
}

fn preview_strip(ui: &mut Ui, theme: &Theme, zh: bool, title: String) {
    ui.scope(|ui| {
        theme.apply_style(ui.style_mut());
        let tab = theme.component(Component::Tabs);
        Frame::new()
            .inner_margin(8)
            .fill(theme.bg)
            .corner_radius(theme.radius)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    icon::image(ui, theme.font_id(TextRole::Icon).size * 1.6);
                    ui.heading("Velto");
                    Frame::new()
                        .inner_margin(Margin::symmetric(6, 2))
                        .corner_radius(tab.radius)
                        .fill(tab.fill)
                        .stroke(tab.stroke)
                        .show(ui, |ui| {
                            ui.add(Label::new(RichText::new(title).color(tab.text)).truncate());
                        });
                    theme.timecode(ui, "012.03.48");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(tr(zh, "Level")).font(theme.font_id(TextRole::Parameter)),
                    );
                    ui.label(
                        RichText::new("−6.0")
                            .font(theme.font_id(TextRole::Value))
                            .color(theme.accent),
                    );
                    ui.weak(RichText::new("dB").font(theme.font_id(TextRole::Unit)));
                    let _ = ui.button(tr(zh, "Mute"));
                    let _ = ui.selectable_label(true, tr(zh, "Solo"));
                    ui.add_enabled(false, Button::new(tr(zh, "Off")));
                });
            });
    });
}

fn inherit_hint(ui: &mut Ui, zh: bool) {
    ui.weak(tr(
        zh,
        "Check a property to override it. Uncheck to inherit.",
    ));
}

fn toggle<T: Copy>(ui: &mut Ui, label: String, value: &mut Option<T>, parent: T) {
    let mut enabled = value.is_some();
    if ui.checkbox(&mut enabled, label).changed() {
        *value = enabled.then_some(parent);
    }
}

fn color(ui: &mut Ui, label: String, value: &mut Option<Color32>, parent: Color32) {
    ui.horizontal_wrapped(|ui| {
        let mut swatch = value.unwrap_or(parent);
        if ui.color_edit_button_srgba(&mut swatch).changed() {
            *value = Some(swatch);
        }
        toggle(ui, label, value, parent);
    });
}

fn number<T: emath::Numeric>(
    ui: &mut Ui,
    label: String,
    value: &mut Option<T>,
    parent: T,
    range: std::ops::RangeInclusive<T>,
) {
    ui.horizontal_wrapped(|ui| {
        let mut n = value.unwrap_or(parent);
        if ui.add(Slider::new(&mut n, range)).changed() {
            *value = Some(n);
        }
        toggle(ui, label, value, parent);
    });
}

use super::{Component, Theme, Typography};
use egui::*;

/// Keep egui's Latin, monospace and symbol fonts. Both families need CJK
/// fallback, including code editors and numeric controls with translated units.
pub fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    if let Some(bytes) = [
        "C:/Windows/Fonts/msyh.ttc",
        "C:/Windows/Fonts/simhei.ttf",
        "/System/Library/Fonts/PingFang.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    ]
    .iter()
    .find_map(|path| std::fs::read(path).ok())
    {
        fonts
            .font_data
            .insert("CJK".into(), FontData::from_owned(bytes).into());
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(family).or_default().push("CJK".into());
        }
        ctx.set_fonts(fonts);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRole {
    Title,
    Body,
    Parameter,
    Value,
    Unit,
    Timecode,
    Icon,
}

impl TextRole {
    pub const CUSTOM: [Self; 6] = [
        Self::Title,
        Self::Parameter,
        Self::Value,
        Self::Unit,
        Self::Timecode,
        Self::Icon,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Body => "Body",
            Self::Parameter => "Parameter",
            Self::Value => "Value",
            Self::Unit => "Unit",
            Self::Timecode => "Timecode",
            Self::Icon => "Icon",
        }
    }
}

impl Typography {
    pub(super) fn size_mut(&mut self, role: TextRole) -> &mut Option<f32> {
        match role {
            TextRole::Title => &mut self.title,
            TextRole::Parameter => &mut self.parameter,
            TextRole::Value => &mut self.value,
            TextRole::Unit => &mut self.unit,
            TextRole::Timecode => &mut self.timecode,
            TextRole::Icon => &mut self.icon,
            TextRole::Body => unreachable!("Body size is the base font size"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Hover,
    Pressed,
    Selected,
    Focus,
    Error,
}

impl Theme {
    pub fn timecode(&self, ui: &mut Ui, value: impl Into<String>) {
        let style = self.component(Component::Timecode);
        let frame = Frame::new()
            .fill(style.fill)
            .inner_margin(Margin::symmetric(8, 3))
            .corner_radius(style.radius)
            .stroke(style.stroke);
        let text = ui.painter().layout_job(text::LayoutJob::simple_singleline(
            value.into(),
            self.font_id(TextRole::Timecode),
            style.text,
        ));
        // Let the parent center the whole frame without passing the row height to its contents.
        let size = text.size() + frame.total_margin().sum();
        ui.allocate_ui_with_layout(size, Layout::top_down(Align::Min), |ui| {
            frame.show(ui, |ui| {
                ui.add(Label::new(text));
            });
        });
    }

    pub fn font_id(&self, role: TextRole) -> FontId {
        let p = self.typography;
        let size = match role {
            TextRole::Title => p.title.unwrap_or(self.font + 4.),
            TextRole::Body => self.font,
            TextRole::Parameter => p.parameter.unwrap_or(self.font),
            TextRole::Value => p.value.unwrap_or(self.font),
            TextRole::Unit => p.unit.unwrap_or((self.font - 2.).max(9.)),
            TextRole::Timecode => p.timecode.unwrap_or(self.font + 3.),
            TextRole::Icon => p.icon.unwrap_or(self.font + 1.),
        };
        if role == TextRole::Timecode || (role == TextRole::Value && !p.proportional_values) {
            FontId::monospace(size)
        } else {
            FontId::proportional(size)
        }
    }

    pub fn color(&self, state: State) -> Color32 {
        let s = self.semantic;
        match state {
            State::Hover => s.hover.unwrap_or_else(|| {
                self.component(Component::Controls)
                    .fill
                    .lerp_to_gamma(self.accent, if self.dark() { 0.34 } else { 0.22 })
            }),
            State::Pressed => s
                .pressed
                .unwrap_or_else(|| self.color(State::Hover).lerp_to_gamma(Color32::BLACK, 0.18)),
            State::Selected => s
                .selected
                .unwrap_or_else(|| self.panel.lerp_to_gamma(self.accent, 0.22)),
            State::Focus => s.focus.unwrap_or(self.accent),
            State::Error => s
                .error
                .unwrap_or_else(|| self.warning.lerp_to_gamma(Color32::RED, 0.38)),
        }
    }

    pub fn apply(&self, ctx: &Context) {
        ctx.add_plugin(super::hover::ClearLostPointer);
        ctx.add_plugin(super::window_title::TitleButtons);
        // Unbound keys must not fall through to egui's global zoom shortcuts.
        ctx.options_mut(|options| options.zoom_with_keyboard = false);
        ctx.set_zoom_factor(f32::from(self.zoom_percent) / 100.);
        ctx.set_theme(if self.dark() {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        ctx.global_style_mut(|style| self.apply_style(style));
    }

    pub(super) fn dark(&self) -> bool {
        self.bg.intensity() < self.text.intensity()
    }

    pub fn apply_style(&self, style: &mut Style) {
        let mut v = if self.dark() {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        let controls = self.component(Component::Controls);
        let focus = Stroke::new(self.stroke.max(1.), self.color(State::Focus));
        v.panel_fill = self.bg;
        v.window_fill = self.panel;
        v.faint_bg_color = self.panel;
        v.extreme_bg_color = self.bg;
        v.code_bg_color = self.bg;
        v.weak_text_color = Some(self.muted);
        v.warn_fg_color = self.warning;
        v.error_fg_color = self.color(State::Error);
        v.disabled_alpha = self.disabled_alpha;
        v.window_stroke = Stroke::new(self.stroke, self.line);
        v.selection.bg_fill = self.color(State::Selected);
        v.selection.stroke = Stroke::new(
            self.stroke.max(1.),
            self.interaction_text(v.selection.bg_fill, self.accent),
        );
        v.hyperlink_color = self.accent;
        v.text_cursor.stroke = focus;
        v.text_cursor.blink = self.interface_animations;
        v.window_corner_radius = CornerRadius::same(self.radius);
        v.menu_corner_radius = CornerRadius::same(self.radius);
        v.window_shadow = if self.shadow == 0 {
            epaint::Shadow::NONE
        } else {
            epaint::Shadow {
                offset: [0, (self.shadow / 3) as i8],
                blur: self.shadow,
                spread: 0,
                color: Color32::from_black_alpha(if self.dark() { 96 } else { 46 }),
            }
        };
        v.popup_shadow = v.window_shadow;

        for (w, fill) in [
            (&mut v.widgets.noninteractive, self.panel),
            (&mut v.widgets.inactive, controls.fill),
            (&mut v.widgets.hovered, self.color(State::Hover)),
            (&mut v.widgets.active, self.color(State::Pressed)),
            (&mut v.widgets.open, self.color(State::Selected)),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = controls.stroke;
            w.fg_stroke = Stroke::new(1., controls.text);
            w.corner_radius = CornerRadius::same(controls.radius);
            w.expansion = 0.;
        }
        for w in [
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.fg_stroke.color = self.interaction_text(w.bg_fill, controls.text);
        }
        // egui removes the frame of an idle selectable label *after* deducting
        // its stroke from the padding. Reserve the same space in every state.
        v.widgets.inactive.bg_stroke = Stroke::NONE;
        let width = controls.stroke.width.round().max(1.);
        v.widgets.hovered.bg_stroke = Stroke::new(width, self.accent);
        v.widgets.active.bg_stroke = Stroke::new(width, focus.color);
        v.widgets.noninteractive.fg_stroke.color = self.text;
        v.widgets.noninteractive.bg_stroke = v.window_stroke;
        v.widgets.noninteractive.corner_radius = v.window_corner_radius;
        style.visuals = v;
        style.animation_time = if self.interface_animations { 0.12 } else { 0. };
        style.scroll_animation = if self.interface_animations {
            style::ScrollAnimation::default()
        } else {
            style::ScrollAnimation::none()
        };
        style.spacing.item_spacing = Vec2::splat(self.padding);
        style.spacing.button_padding = vec2(self.padding + 1., 4.);
        style.spacing.icon_width = self.font_id(TextRole::Icon).size;
        style.spacing.icon_width_inner = style.spacing.icon_width * 0.65;
        style.spacing.interact_size.y = self.font.max(self.font_id(TextRole::Parameter).size) + 10.;
        style.text_styles.extend([
            (TextStyle::Heading, self.font_id(TextRole::Title)),
            (TextStyle::Body, self.font_id(TextRole::Body)),
            (TextStyle::Button, self.font_id(TextRole::Parameter)),
            (TextStyle::Small, self.font_id(TextRole::Unit)),
            (TextStyle::Monospace, FontId::monospace(self.font)),
        ]);
        style.drag_value_text_style = TextStyle::Name("value".into());
        style.text_styles.insert(
            style.drag_value_text_style.clone(),
            self.font_id(TextRole::Value),
        );
    }
}

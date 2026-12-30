//! Explicit mute and solo switches own the row tint. Routing only affects clip ink.
use super::{Component, State, TextRole, Theme, hover::contrast, pointer_state};
use egui::*;
use velto_protocol::Track;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackSwitch {
    Mute,
    Solo,
}

impl Theme {
    pub(crate) fn track_selection(&self, track: &Track) -> Stroke {
        let (header, lane) =
            TrackSwitch::active(track).map_or((self.panel, self.bg), |switch| switch.row(self));
        let legibility = |ink| contrast(header, ink).min(contrast(lane, ink));
        let focus = self.color(State::Focus);
        let ink = if legibility(focus) >= 3. {
            focus
        } else if legibility(Color32::BLACK) > legibility(Color32::WHITE) {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        Stroke::new(self.stroke.max(1.5), ink)
    }
}

impl TrackSwitch {
    pub(crate) fn active(track: &Track) -> Option<Self> {
        if track.mute {
            Some(Self::Mute)
        } else if track.solo {
            Some(Self::Solo)
        } else {
            None
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Mute => "M",
            Self::Solo => "S",
        }
    }

    pub(super) fn default_color(self) -> Color32 {
        match self {
            Self::Mute => Color32::from_rgb(0xff, 0x72, 0x7c),
            Self::Solo => Color32::from_rgb(0xff, 0xda, 0x54),
        }
    }

    fn fill(self, theme: &Theme) -> Color32 {
        let patch = match self {
            Self::Mute => theme.semantic.mute,
            Self::Solo => theme.semantic.solo,
        };
        // A translucent override mixes with the factory color on both panels.
        let base = self.default_color();
        patch.map_or(base, |color| base.blend(color))
    }

    pub(crate) fn row(self, theme: &Theme) -> (Color32, Color32) {
        let fill = self.fill(theme);
        if theme.dark() && fill == self.default_color() {
            return match self {
                Self::Mute => (
                    Color32::from_rgb(0x5c, 0x2c, 0x37),
                    Color32::from_rgb(0x39, 0x1e, 0x27),
                ),
                Self::Solo => (
                    Color32::from_rgb(0x61, 0x4b, 0x1e),
                    Color32::from_rgb(0x39, 0x2e, 0x16),
                ),
            };
        }
        (
            theme.panel.lerp_to_gamma(fill, 0.32),
            theme.bg.lerp_to_gamma(fill, 0.15),
        )
    }

    pub(crate) fn paint_on(self, theme: &Theme, ui: &Ui, response: &Response) {
        let rect = response.rect;
        let painter = ui.painter_at(rect);
        let style = theme.component(Component::Controls);
        let fill = self.fill(theme);
        let ink = theme.interaction_text(fill, Color32::from_rgb(0x1c, 0x17, 0x1b));
        let edge = if response.enabled() && response.has_focus() {
            Stroke::new(
                style.stroke.width.max(1.5),
                theme.interaction_text(fill, theme.color(State::Focus)),
            )
        } else {
            match pointer_state(response) {
                Some(State::Pressed) => Stroke::new(2., ink),
                Some(State::Hover) => Stroke::new(1., ink),
                _ if contrast(style.fill, fill) < 3. => Stroke::new(1., ink),
                _ => Stroke::NONE,
            }
        };
        painter.rect(rect, style.radius, fill, edge, StrokeKind::Inside);
        let mut font = theme.font_id(TextRole::Parameter);
        font.size = font.size.min((rect.height() - 4.).max(9.));
        let text = painter.layout_no_wrap(self.label().into(), font, ink);
        // The bundled proportional face has one weight. Thicken the glyph
        // by one physical pixel without changing layout or hit testing.
        let offset = vec2(0.5 / ui.ctx().pixels_per_point(), 0.);
        let pos = rect.center() - text.size() * 0.5;
        painter.galley(pos - offset, text.clone(), ink);
        painter.galley(pos + offset, text, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{layout::Panel, preferences::Desktop, theme::Appearance};
    use serde_json::json;

    #[test]
    fn mute_solo_colors_survive_desktop_reload_and_reset_independently() {
        let desktop = Desktop::load(json!({"theme": {"semantic": {
            "mute": [16, 63, 133, 255], "solo": [184, 255, 207, 255]
        }}}))
        .unwrap();
        let saved = serde_json::to_value(&desktop).unwrap();
        assert_eq!(
            saved["theme"]["semantic"]["mute"],
            json!([16, 63, 133, 255])
        );
        assert_eq!(
            saved["theme"]["semantic"]["solo"],
            json!([184, 255, 207, 255])
        );
        let restored = Desktop::load(saved).unwrap();
        let mut theme = restored.theme.for_panel(Panel::Arrangement);
        let mixer = restored.theme.for_panel(Panel::Mixer);
        for (switch, expected) in [
            (TrackSwitch::Mute, Color32::from_rgb(16, 63, 133)),
            (TrackSwitch::Solo, Color32::from_rgb(184, 255, 207)),
        ] {
            assert_eq!(switch.fill(&theme), expected);
            assert_eq!(switch.fill(&mixer), expected);
            let (head, lane) = switch.row(&theme);
            assert_eq!(head, theme.panel.lerp_to_gamma(expected, 0.32));
            assert_eq!(lane, theme.bg.lerp_to_gamma(expected, 0.15));
        }
        theme.semantic.mute = None;
        assert_eq!(
            TrackSwitch::Mute.row(&theme),
            TrackSwitch::Mute.row(&Theme::default())
        );
        assert_eq!(TrackSwitch::Solo.row(&theme), TrackSwitch::Solo.row(&mixer));
        assert!(Appearance::from_json(r#"{"semantic":{"solo":"gold"}}"#).is_err());
        assert!(Appearance::from_json(r#"{"semantic":{"mute":[1,2,3]}}"#).is_err());
    }

    #[test]
    fn mute_solo_outline_keeps_contrast_in_light_and_dark_themes() {
        let (doc, _) = crate::arrangement::tests::document();
        let mut track = doc.project.unwrap().tracks.remove(0);
        let light = Theme {
            bg: Color32::from_gray(237),
            panel: Color32::from_gray(250),
            text: Color32::from_gray(28),
            ..Theme::default()
        };
        for mut theme in [Theme::default(), light] {
            for switch in [TrackSwitch::Mute, TrackSwitch::Solo] {
                track.mute = switch == TrackSwitch::Mute;
                track.solo = switch == TrackSwitch::Solo;
                let (header, lane) = switch.row(&theme);
                assert_eq!(header.g() < 128, theme.dark());
                assert_eq!(lane.g() < 128, theme.dark());
                theme.semantic.focus = Some(header);
                theme.stroke = 0.;
                let outline = theme.track_selection(&track);
                assert!(outline.width >= 1.5);
                assert!(contrast(header, outline.color) >= 3.);
                assert!(contrast(lane, outline.color) >= 3.);
            }
        }
    }
}

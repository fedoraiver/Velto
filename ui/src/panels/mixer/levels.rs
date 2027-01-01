//! Historical readings are separate from the fader's live stereo peak hold.
use super::{Mixer, State, Theme, Track, tr};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::levels::{Level, Levels, RMS_WINDOW_MS};

fn db(amplitude: f32) -> String {
    if amplitude > 0. && amplitude.is_finite() {
        let sign = if amplitude > 1. { "+" } else { "" };
        format!("{sign}{:.1}", 20. * amplitude.log10())
    } else {
        "−∞".into()
    }
}

fn rows(level: Level) -> [(&'static str, String, bool); 3] {
    let [left, right] = level.rms;
    let flag = if level.true_peak_incomplete { "*" } else { "" };
    [
        ("RMS", format!("{} dBFS", db(left.max(right))), false),
        (
            "SP",
            format!("{} dBFS", db(level.sample_peak)),
            level.sample_peak > 1.,
        ),
        (
            "TP",
            format!("{} dBTP{flag}", db(level.true_peak)),
            level.true_peak > 1.,
        ),
    ]
}

fn details(level: Level, zh: bool) -> String {
    let [l, r] = level.rms.map(db);
    let mut text = format!(
        "RMS · {RMS_WINDOW_MS} ms   L {l}   R {r} dBFS\nSP · {}   {} dBFS\nTP · {}   {} dBTP\n{}   {}\n{}",
        tr(zh, "Sample peak since reset"),
        db(level.sample_peak),
        tr(zh, "True peak since reset"),
        db(level.true_peak),
        tr(zh, "Frames above 0 dBFS on either channel"),
        level.clipped_frames,
        tr(
            zh,
            "Reset this channel's peaks and clip count. RMS and peak hold stay live."
        ),
    );
    if level.true_peak_incomplete {
        text.push('\n');
        text.push_str(&tr(
            zh,
            "* True peak is incomplete. Some frames could not be analyzed.",
        ));
    }
    text
}

fn row_height(ui: &Ui) -> f32 {
    ui.text_style_height(&TextStyle::Small) * 1.15
}

pub(super) fn height(ui: &Ui) -> f32 {
    3. * row_height(ui) + ui.spacing().interact_size.y + 2. * ui.spacing().item_spacing.y
}

pub(super) struct Readout<'a> {
    levels: &'a Levels,
    project: &'a str,
    track: Option<&'a str>,
    theme: &'a Theme,
    zh: bool,
}

impl Mixer<'_> {
    pub(super) fn level_readout<'a>(&'a self, track: Option<&'a Track>) -> Readout<'a> {
        Readout {
            levels: &self.status.levels,
            project: &self.project.id,
            track: track.map(|t| t.id.as_str()),
            theme: self.controls.theme,
            zh: self.controls.zh,
        }
    }
}

impl Readout<'_> {
    fn reading(&self) -> Level {
        if self.levels.project != self.project {
            return Level::default();
        }
        match self.track {
            Some(id) => self.levels.tracks.get(id).copied().unwrap_or_default(),
            None => self.levels.master,
        }
    }

    fn reset_levels(&self) -> Value {
        let mut request = json!({"op":"reset_levels", "project":self.project});
        if let Some(id) = self.track {
            request["track"] = json!(id);
        }
        request
    }

    pub(super) fn expanded(&self, ui: &mut Ui) -> Option<Value> {
        let zh = self.zh;
        let theme = self.theme;
        let width = ui.available_width();
        let line = row_height(ui);
        let (bounds, response) =
            ui.allocate_exact_size(vec2(width, 3. * line), Sense::focusable_noninteractive());
        let level = self.reading();
        if ui.is_rect_visible(bounds) {
            let painter = ui.painter_at(bounds);
            let font = TextStyle::Small.resolve(ui.style());
            for (i, (label, value, overload)) in rows(level).into_iter().enumerate() {
                let y = bounds.top() + (i as f32 + 0.5) * line;
                let ink = if overload {
                    theme.color(State::Error)
                } else {
                    theme.text
                };
                painter.text(
                    pos2(bounds.left(), y),
                    Align2::LEFT_CENTER,
                    label,
                    font.clone(),
                    theme.muted,
                );
                painter.text(
                    pos2(bounds.right(), y),
                    Align2::RIGHT_CENTER,
                    value,
                    font.clone(),
                    ink,
                );
            }
            response.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Label, response.enabled(), &details(level, zh))
            });
            response.on_hover_ui(|ui| {
                ui.label(details(level, zh));
            });
        }
        let label = format!(
            "{} {}   ↺ {}",
            tr(zh, "Clips"),
            level.clipped_frames,
            tr(zh, "Reset")
        );
        let mut text = RichText::new(label).small();
        if level.clipped_frames != 0 {
            text = text.color(theme.color(State::Error));
        }
        let size = vec2(width, ui.spacing().interact_size.y);
        let response = ui.add_sized(size, Button::new(text).truncate());
        response
            .on_hover_ui(|ui| {
                ui.label(details(level, zh));
            })
            .clicked()
            .then(|| self.reset_levels())
    }

    pub(super) fn compact(&self, ui: &mut Ui, row: Rect, scale: f32) -> (Rect, Option<Value>) {
        let level = self.reading();
        let label = if level.clipped_frames != 0 {
            format!("! {}", level.clipped_frames)
        } else if level.true_peak > 1. {
            "TP!".into()
        } else if level.true_peak_incomplete {
            "TP*".into()
        } else {
            return (row, None);
        };
        let badge = row.with_min_x(row.right() - (44. * scale).min(row.width() * 0.45));
        let ink = if level.clipped_frames == 0 && level.true_peak <= 1. {
            self.theme.warning
        } else {
            self.theme.color(State::Error)
        };
        let response = ui
            .interact(badge, ui.id().with("clip-count"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                response.enabled(),
                &details(level, self.zh),
            )
        });
        ui.painter_at(badge).text(
            badge.center(),
            Align2::CENTER_CENTER,
            label,
            TextStyle::Small.resolve(ui.style()),
            ink,
        );
        (
            row.with_max_x(badge.left() - 2. * scale),
            response
                .on_hover_ui(|ui| {
                    ui.label(details(level, self.zh));
                })
                .clicked()
                .then(|| self.reset_levels()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixer_levels_headless_readout_resets_one_strip_and_preserves_units() {
        let mut levels = Levels {
            project: "demo".into(),
            ..Default::default()
        };
        let value = Level {
            rms: [0.125, 0.25],
            sample_peak: 0.5,
            true_peak: 1.25,
            true_peak_incomplete: true,
            clipped_frames: 0,
        };
        levels.tracks.insert("bus".into(), value);
        levels.master.clipped_frames = 9;
        let theme = Theme::default();
        for (track, folded, label) in [
            (Some("bus"), false, "Clips 0   ↺ Reset"),
            (Some("bus"), true, "TP!"),
            (None, true, "! 9"),
        ] {
            let view = Readout {
                levels: &levels,
                project: "demo",
                track,
                theme: &theme,
                zh: false,
            };
            let ctx = Context::default();
            let frame = |events| {
                let mut command = None;
                let mut output = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(240., 130.))),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        command = if folded {
                            let (row, _) = ui.allocate_exact_size(vec2(180., 18.), Sense::hover());
                            view.compact(ui, row, 1.).1
                        } else {
                            view.expanded(ui)
                        };
                    },
                );
                output.textures_delta.clear();
                (output, command)
            };
            let (output, _) = frame(vec![]);
            let find = |label| {
                output.shapes.iter().find_map(|item| match &item.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.rect.center().to_vec2())
                    }
                    _ => None,
                })
            };
            if !folded {
                for unit in ["-12.0 dBFS", "-6.0 dBFS", "+1.9 dBTP*"] {
                    assert!(find(unit).is_some(), "Missing {unit}");
                }
            }
            let pos = find(label).unwrap_or_else(|| panic!("Missing {label}"));
            let click = |pressed| {
                frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    },
                ])
                .1
            };
            assert_eq!(click(true), None);
            let expected = if track.is_some() {
                json!({"op":"reset_levels","project":"demo","track":"bus"})
            } else {
                json!({"op":"reset_levels","project":"demo"})
            };
            assert_eq!(click(false), Some(expected));
        }
        let stale = Readout {
            levels: &levels,
            project: "different",
            track: Some("bus"),
            theme: &theme,
            zh: true,
        };
        assert_eq!(stale.reading(), Level::default());
        assert_ne!(details(value, true), details(value, false));
    }
}

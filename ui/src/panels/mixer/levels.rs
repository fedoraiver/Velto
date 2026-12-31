//! Historical readings are separate from the fader's live stereo peak hold.
use super::{Mixer, State, Track, tr};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::levels::{Level, RMS_WINDOW_MS};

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

impl Mixer<'_> {
    fn reading(&self, track: Option<&Track>) -> Level {
        let levels = &self.status.levels;
        if levels.project != self.project.id {
            return Level::default();
        }
        match track {
            Some(track) => levels.tracks.get(&track.id).copied().unwrap_or_default(),
            None => levels.master,
        }
    }

    fn reset_levels(&self, track: Option<&Track>) -> Value {
        let mut request = json!({"op":"reset_levels", "project":self.project.id});
        if let Some(track) = track {
            request["track"] = json!(track.id);
        }
        request
    }

    pub(super) fn level_readout(&self, ui: &mut Ui, track: Option<&Track>) -> Option<Value> {
        let zh = self.controls.zh;
        let theme = self.controls.theme;
        let width = ui.available_width();
        let line = row_height(ui);
        let (bounds, response) =
            ui.allocate_exact_size(vec2(width, 3. * line), Sense::focusable_noninteractive());
        let level = self.reading(track);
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
            .then(|| self.reset_levels(track))
    }

    pub(super) fn compact_levels(
        &self,
        ui: &mut Ui,
        track: Option<&Track>,
        row: Rect,
        scale: f32,
    ) -> (Rect, Option<Value>) {
        let level = self.reading(track);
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
            self.controls.theme.warning
        } else {
            self.controls.theme.color(State::Error)
        };
        let response = ui
            .interact(badge, ui.id().with("clip-count"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Button,
                response.enabled(),
                &details(level, self.controls.zh),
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
                    ui.label(details(level, self.controls.zh));
                })
                .clicked()
                .then(|| self.reset_levels(track)),
        )
    }
}

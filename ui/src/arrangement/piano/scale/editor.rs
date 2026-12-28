use super::*;
use crate::tr;
use egui::{ComboBox, Grid, TextEdit, Ui};

fn choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    zh: bool,
    title: &str,
    current: &mut T,
    choices: &[(T, &str)],
) {
    ui.label(tr(zh, title));
    let selected = choices
        .iter()
        .find(|(value, _)| value == current)
        .unwrap()
        .1;
    ComboBox::from_id_salt(title)
        .width(165.)
        .selected_text(tr(zh, selected))
        .show_ui(ui, |ui| {
            for &(value, label) in choices {
                ui.selectable_value(current, value, tr(zh, label));
            }
        });
    ui.end_row();
}

impl PianoScale {
    pub(crate) fn editor(&mut self, ui: &mut Ui, zh: bool) {
        let t = |s| tr(zh, s);
        ui.set_max_width(340.);
        let roots = if self.spelling == Spelling::Flats {
            FLATS
        } else {
            ROOTS
        };
        Grid::new("piano-scale").num_columns(2).show(ui, |ui| {
            ui.label(t("Root"));
            ComboBox::from_id_salt("tonic")
                .selected_text(roots[usize::from(self.root)])
                .show_ui(ui, |ui| {
                    for (i, root) in roots.into_iter().enumerate() {
                        ui.selectable_value(&mut self.root, i as u8, root);
                    }
                });
            ui.end_row();
            let mut modes: Vec<_> = Scale::ALL
                .into_iter()
                .map(|scale| {
                    let label = match scale {
                        Scale::Major => "Major (Ionian)",
                        Scale::NaturalMinor => "Natural minor (Aeolian)",
                        _ => scale.name(),
                    };
                    (Mode::Preset(scale), label)
                })
                .collect();
            modes.push((Mode::Custom, "Custom"));
            choice(ui, zh, "Scale mode", &mut self.mode, &modes);
            choice(
                ui,
                zh,
                "Out of scale",
                &mut self.outside,
                &[
                    (Outside::Normal, "Normal"),
                    (Outside::Dim, "Dim"),
                    (Outside::Fold, "Hide and fold"),
                ],
            );
            choice(
                ui,
                zh,
                "Note names",
                &mut self.labels,
                &[
                    (Labels::All, "All keys"),
                    (Labels::Roots, "Roots only"),
                    (Labels::White, "White keys"),
                    (Labels::Hidden, "Hide"),
                ],
            );
            choice(
                ui,
                zh,
                "Notation",
                &mut self.spelling,
                &[
                    (Spelling::Sharps, "Sharps"),
                    (Spelling::Flats, "Flats"),
                    (Spelling::Numbered, "Numbered"),
                    (Spelling::Custom, "Custom"),
                ],
            );
            choice(
                ui,
                zh,
                "Pitch input",
                &mut self.snap,
                &[(false, "Free pitch"), (true, "Snap to scale")],
            );
        });
        if self.mode == Mode::Custom {
            ui.label(t("Scale tones from the root"));
            Grid::new("intervals").num_columns(6).show(ui, |ui| {
                for (i, enabled) in self.intervals.iter_mut().enumerate() {
                    let name = roots[(usize::from(self.root) + i) % 12];
                    ui.add_enabled_ui(i != 0, |ui| {
                        ui.toggle_value(enabled, name);
                    });
                    if i % 6 == 5 {
                        ui.end_row();
                    }
                }
            });
        }
        if self.spelling == Spelling::Custom {
            ui.label(t("Pitch names before the octave number"));
            Grid::new("names").num_columns(4).show(ui, |ui| {
                for (i, name) in self.names.iter_mut().enumerate() {
                    ui.label(ROOTS[i]);
                    crate::widgets::text_field(
                        ui,
                        TextEdit::singleline(name)
                            .hint_text(ROOTS[i])
                            .desired_width(85.)
                            .char_limit(24),
                    );
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        }
        ui.weak(t("Changing the scale leaves existing notes unchanged."));
    }
}

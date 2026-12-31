use super::*;
use velto_protocol::time_map::Grouping;

#[derive(Clone, PartialEq)]
pub(super) struct MeterDraft {
    n: u32,
    d: u32,
    groups: String,
    accents: String,
}

impl MeterDraft {
    pub(super) fn new((n, d): (u32, u32), grouping: &Grouping) -> Self {
        Self {
            n,
            d,
            groups: Grouping::lengths(&grouping.groups),
            accents: Grouping::lengths(&grouping.accents),
        }
    }

    fn at(p: &Project, beat: f64) -> Self {
        Self::new(p.meter_at(beat), p.grouping_at(beat))
    }

    pub(super) fn value(&self) -> Option<Value> {
        let lengths = |text: &str| {
            if text.trim().is_empty() {
                Some(Vec::new())
            } else {
                Grouping::parse_lengths(text).ok()
            }
        };
        let grouping = Grouping {
            groups: lengths(&self.groups)?,
            accents: lengths(&self.accents)?,
        };
        grouping.validate(self.n).ok()?;
        Some(
            json!({"meter":[self.n, self.d], "groups":grouping.groups, "accents":grouping.accents}),
        )
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, zh: bool) {
        ui.add(DragValue::new(&mut self.n).range(1..=32).speed(0.1))
            .on_hover_text(tr(zh, "Numerator"));
        ui.label("/");
        ComboBox::from_id_salt("denominator")
            .width(48.)
            .selected_text(self.d.to_string())
            .show_ui(ui, |ui| {
                for value in [1, 2, 4, 8, 16] {
                    ui.selectable_value(&mut self.d, value, value.to_string());
                }
            })
            .response
            .on_hover_text(tr(zh, "Denominator"));
        for (label, text) in [("Groups", &mut self.groups), ("Accents", &mut self.accents)] {
            ui.label(tr(zh, label));
            ui.add(TextEdit::singleline(text).desired_width(84.).char_limit(96));
        }
    }
}

pub(super) struct Quick {
    bar: u32,
    initial: bool,
    draft: MeterDraft,
}

impl Quick {
    pub(super) fn dirty(&self, project: &Project) -> bool {
        let beat = if self.initial {
            0.
        } else {
            project.bar_start(self.bar)
        };
        self.draft != MeterDraft::at(project, beat)
    }

    pub(super) fn new(p: &Project, cursor: f64) -> Self {
        // Freeze the target while the playhead or another client moves.
        let bar = p.bar_position(cursor).0.min(p.bars);
        Self {
            bar,
            initial: bar == 1,
            draft: MeterDraft::at(p, p.bar_start(bar)),
        }
    }

    pub(super) fn controls(
        &mut self,
        ui: &mut Ui,
        p: &Project,
        revision: u64,
        zh: bool,
    ) -> Option<Value> {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_value(&mut self.initial, true, tr(zh, "Initial meter"))
                .changed()
            {
                self.draft = MeterDraft::at(p, 0.);
            }
            if self.bar > 1
                && ui
                    .selectable_value(
                        &mut self.initial,
                        false,
                        format!("{} {}", tr(zh, "From bar"), self.bar),
                    )
                    .changed()
            {
                self.draft = MeterDraft::at(p, p.bar_start(self.bar));
            }
        });
        ui.horizontal_wrapped(|ui| self.draft.draw(ui, zh));
        let value = self.draft.value();
        if !ui
            .add_enabled(value.is_some(), Button::new(tr(zh, "Apply time map")))
            .clicked()
        {
            return None;
        }
        let mut value = value?;
        if self.initial {
            return Some(json!({"op":"edit_time_map","revision":revision,"initial_meter":value}));
        }
        if let Some(point) = p.time_map.meters.iter().find(|m| m.bar == self.bar) {
            value["id"] = json!(point.id);
            value["action"] = "update".into();
        } else {
            value["id"] = json!(Editor::fresh_id(
                "meter",
                p.time_map
                    .meters
                    .iter()
                    .map(|m| m.id.as_str())
                    .chain(p.time_map.tempos.iter().map(|t| t.id.as_str()))
            ));
            value["action"] = "add".into();
            value["bar"] = self.bar.into();
        }
        Some(json!({"op":"edit_time_map","revision":revision,"changes":[value]}))
    }

    pub(super) fn valid(&self) -> bool {
        self.draft.value().is_some()
    }
}

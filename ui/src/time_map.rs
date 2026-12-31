//! Transport's time map draft is bound to the revision visible when it opened.
use crate::{Document, Studio, tr};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{Project, time_map::Curve};
mod meter;
use meter::{MeterDraft, Quick};

#[derive(Clone, PartialEq)]
enum Kind {
    Tempo { beat: f64, bpm: f64, linear: bool },
    Meter(MeterDraft),
}

struct Row {
    id: String,
    bar: u32,
    kind: Kind,
    original: Option<(u32, Kind)>,
    removed: bool,
}

impl Row {
    fn change(&self) -> Option<Value> {
        if self.removed {
            return self
                .original
                .as_ref()
                .map(|_| json!({"action":"delete","id":self.id}));
        }
        if self
            .original
            .as_ref()
            .is_some_and(|(bar, kind)| *bar == self.bar && kind == &self.kind)
        {
            return None;
        }
        let action = if self.original.is_some() {
            "update"
        } else {
            "add"
        };
        let mut change = match &self.kind {
            Kind::Tempo { beat, bpm, linear } => json!({"beat_in_bar":beat,"tempo":bpm,
                "curve": if *linear {"linear"} else {"step"}}),
            Kind::Meter(meter) => meter.value()?,
        };
        change["action"] = action.into();
        change["bar"] = self.bar.into();
        change["id"] = json!(self.id);
        Some(change)
    }

    fn draw(&mut self, ui: &mut Ui, bars: u32, zh: bool) {
        let t = |key| tr(zh, key);
        ui.horizontal(|ui| {
            ui.add_sized([90., 22.], Label::new(&self.id).truncate())
                .on_hover_text(&self.id);
            ui.add_enabled_ui(!self.removed, |ui| {
                ui.label(t("Bar"));
                let range = match self.kind {
                    Kind::Meter(..) => 2..=bars,
                    Kind::Tempo { .. } => 1..=bars + 1,
                };
                ui.add(DragValue::new(&mut self.bar).range(range));
                match &mut self.kind {
                    Kind::Tempo { beat, bpm, linear } => {
                        ui.label(t("Beat in bar"));
                        ui.add(
                            DragValue::new(beat)
                                .range(1. ..=32.999999)
                                .speed(0.125)
                                .max_decimals(6),
                        );
                        ui.add(
                            DragValue::new(bpm)
                                .range(20. ..=400.)
                                .speed(0.25)
                                .suffix(" BPM"),
                        );
                        ui.checkbox(linear, t("Linear ramp"));
                    }
                    Kind::Meter(meter) => meter.draw(ui, zh),
                }
            });
            if ui
                .small_button(t(if self.removed {
                    "Restore point"
                } else {
                    "Remove"
                }))
                .clicked()
            {
                self.removed = !self.removed;
            }
        });
    }
}

pub(super) struct Editor {
    revision: u64,
    initial: MeterDraft,
    quick: Option<Quick>,
    rows: Vec<Row>,
}

impl Editor {
    pub(crate) fn dirty(&self, doc: &Document) -> bool {
        let Some(project) = doc
            .project
            .as_ref()
            .filter(|_| doc.revision == self.revision)
        else {
            return true;
        };
        if let Some(quick) = &self.quick {
            return quick.dirty(project);
        }
        self.initial != MeterDraft::new(project.meter, &project.time_map.initial_grouping)
            || self.rows.iter().any(|row| {
                if row.removed {
                    row.original.is_some()
                } else {
                    row.original
                        .as_ref()
                        .is_none_or(|(bar, kind)| *bar != row.bar || kind != &row.kind)
                }
            })
    }

    pub fn meter(revision: u64, p: &Project, cursor: f64) -> Self {
        Self {
            revision,
            initial: MeterDraft::new(p.meter, &p.time_map.initial_grouping),
            quick: Some(Quick::new(p, cursor)),
            rows: vec![],
        }
    }

    pub fn new(revision: u64, p: &Project) -> Self {
        let mut rows = Vec::new();
        let mut existing = |id: &str, bar: u32, kind: Kind| {
            rows.push(Row {
                id: id.into(),
                bar,
                kind: kind.clone(),
                original: Some((bar, kind)),
                removed: false,
            });
        };
        for m in &p.time_map.meters {
            existing(
                &m.id,
                m.bar,
                Kind::Meter(MeterDraft::new(m.meter, &m.grouping)),
            );
        }
        for point in &p.time_map.tempos {
            let (bar, beat) = p.bar_position(point.beat);
            existing(
                &point.id,
                bar,
                Kind::Tempo {
                    beat,
                    bpm: point.tempo,
                    linear: point.curve == Curve::Linear,
                },
            );
        }
        rows.sort_by_key(|r| r.bar);
        Self {
            revision,
            rows,
            initial: MeterDraft::new(p.meter, &p.time_map.initial_grouping),
            quick: None,
        }
    }

    fn fresh_id<'a>(prefix: &str, ids: impl Iterator<Item = &'a str>) -> String {
        let used = ids.collect::<std::collections::HashSet<_>>();
        (1..)
            .map(|i| format!("{prefix}{i}"))
            .find(|id| !used.contains(id.as_str()))
            .unwrap()
    }

    fn add(&mut self, p: &Project, cursor: f64, meter: bool) {
        let prefix = if meter { "meter" } else { "tempo" };
        let id = Self::fresh_id(prefix, self.rows.iter().map(|r| r.id.as_str()));
        let (mut bar, mut beat) = p.bar_position(cursor);
        let kind = if meter {
            bar = bar.clamp(2, p.bars);
            Kind::Meter(MeterDraft::new((3, 4), &Default::default()))
        } else {
            if cursor == 0. {
                bar = 2;
                beat = 1.;
            }
            Kind::Tempo {
                beat,
                bpm: p.tempo_at(cursor),
                linear: false,
            }
        };
        self.rows.insert(
            0,
            Row {
                id,
                bar,
                kind,
                original: None,
                removed: false,
            },
        );
    }

    fn controls(&mut self, ui: &mut Ui, p: &Project, cursor: f64, zh: bool) -> Option<Value> {
        let t = |key| tr(zh, key);
        ui.small(t(
            "Enter groups like 2+2+3 for 7/8. Leave accents blank to follow groups.",
        ));
        let invalid = t("Each grouping must contain positive lengths adding up to the numerator.");
        if let Some(quick) = &mut self.quick {
            let result = quick.controls(ui, p, self.revision, zh);
            if !quick.valid() {
                ui.colored_label(ui.visuals().error_fg_color, invalid);
            }
            return result;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Initial meter"));
            self.initial.draw(ui, zh);
        });
        ui.horizontal(|ui| {
            if ui.button(t("+ Tempo point")).clicked() {
                self.add(p, cursor, false);
            }
            if ui
                .add_enabled(p.bars > 1, Button::new(t("+ Meter change")))
                .clicked()
            {
                self.add(p, cursor, true);
            }
        });
        ui.small(t("Bars and beats start at 1. A linear ramp starts at the previous tempo point or the initial BPM."));
        ScrollArea::vertical()
            .max_height(320.)
            .show_rows(ui, 26., self.rows.len(), |ui, rows| {
                for row in &mut self.rows[rows] {
                    ui.push_id(row.id.clone(), |ui| row.draw(ui, p.bars, zh));
                }
            });
        ui.separator();
        let valid = self.initial.value().is_some()
            && self
                .rows
                .iter()
                .all(|r| r.removed || !matches!(&r.kind, Kind::Meter(m) if m.value().is_none()));
        if !valid {
            ui.colored_label(ui.visuals().error_fg_color, invalid);
        }
        if ui
            .add_enabled(valid, Button::new(t("Apply time map")))
            .clicked()
        {
            let changes: Vec<_> = self.rows.iter().filter_map(Row::change).collect();
            let mut request =
                json!({"op":"edit_time_map","revision":self.revision,"changes":changes});
            if self.initial != MeterDraft::new(p.meter, &p.time_map.initial_grouping) {
                request["initial_meter"] = self.initial.value()?;
            }
            return (!changes.is_empty() || request.get("initial_meter").is_some())
                .then_some(request);
        }
        None
    }
}

// The saved curve uses quarter-note distance on the horizontal axis.
fn curve(ui: &mut Ui, p: &Project, cursor: f64, zh: bool) {
    ui.label(format!(
        "{}   {:.2} BPM   ·   {:.3} s / {:.3} s",
        tr(zh, "Saved time map"),
        p.tempo_at(cursor),
        p.seconds_at(cursor),
        p.seconds_at(p.beats())
    ));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 74.), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
    let rect = rect.shrink(6.);
    let (mut low, mut high) = (p.tempo - 10., p.tempo + 10.);
    for point in &p.time_map.tempos {
        low = low.min(point.tempo);
        high = high.max(point.tempo);
    }
    let length = p.quarter_at(p.beats());
    let x = |q: f64| rect.left() + rect.width() * (q / length) as f32;
    let y = |bpm: f64| rect.bottom() - rect.height() * ((bpm - low) / (high - low)) as f32;
    for m in &p.time_map.meters {
        painter.vline(
            x(m.quarter),
            rect.y_range(),
            (1., ui.visuals().weak_text_color()),
        );
    }
    let stroke = Stroke::new(2., ui.visuals().hyperlink_color);
    let mut prev = pos2(rect.left(), y(p.tempo));
    for point in &p.time_map.tempos {
        let next = pos2(x(point.quarter), y(point.tempo));
        if point.curve == Curve::Step {
            let corner = pos2(next.x, prev.y);
            painter.line_segment([prev, corner], stroke);
            prev = corner;
        }
        painter.line_segment([prev, next], stroke);
        painter.circle_filled(next, 3., stroke.color);
        prev = next;
    }
    painter.hline(prev.x..=rect.right(), prev.y, stroke);
    painter.vline(
        x(p.quarter_at(cursor)),
        rect.y_range(),
        (1., ui.visuals().text_color()),
    );
}

impl Studio {
    pub(super) fn time_map_dialog(&mut self, ctx: &Context, doc: &Document) -> Option<Value> {
        let editor = self.time_map.as_mut()?;
        let p = doc.project.as_ref()?;
        let zh = self.settings.zh;
        let mut open = true;
        let mut request = None;
        let quick = editor.quick.is_some();
        crate::floating::Target::TimeMap.show(
            ctx,
            Window::new(tr(zh, if quick { "Time signature" } else { "Time map" }))
                .id(Id::new("time_map"))
                .default_width(if quick { 480. } else { 720. }),
            Frame::window(&ctx.global_style()),
            &mut open,
            |ui| {
                if !quick {
                    curve(ui, p, self.state.beat, zh);
                }
                if let Some(error) = &doc.error {
                    ui.label(error);
                } else if doc.revision != editor.revision {
                    ui.label(tr(zh, "The project changed. Reload to discard this draft."));
                    if ui.button(tr(zh, "Reload time map")).clicked() {
                        *editor = if quick {
                            Editor::meter(doc.revision, p, self.state.beat)
                        } else {
                            Editor::new(doc.revision, p)
                        };
                    }
                } else {
                    request = editor.controls(ui, p, self.state.beat, zh);
                    if self.error {
                        ui.colored_label(self.desktop.theme.warning, &self.notice);
                    }
                }
            },
        );
        if !open {
            self.time_map = None;
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::live_tests::click;

    #[test]
    fn grouped_meter_transport_targets_the_captured_bar_or_header() {
        let ctx = Context::default();
        let (mut doc, mut state) = crate::arrangement::tests::document();
        let p = doc.project.as_mut().unwrap();
        p.push_grouped_meter(
            "odd".into(),
            2,
            (7, 8),
            velto_protocol::time_map::Grouping {
                groups: vec![2, 2, 3],
                accents: vec![3, 2, 2],
            },
        )
        .unwrap();
        state.beat = 6.5;
        let mut studio = Studio {
            doc: Some(Box::new(doc)),
            state,
            ..Default::default()
        };
        assert!(click(&ctx, &mut studio, 0, "7/8").is_none());
        studio.state.beat = 12.;
        let cmd = click(&ctx, &mut studio, 0, "Apply time map").unwrap();
        assert_eq!(
            cmd,
            json!({"op":"edit_time_map","revision":3,"changes":[
            {"id":"odd","action":"update","meter":[7,8],"groups":[2,2,3],"accents":[3,2,2]}]})
        );
        assert!(click(&ctx, &mut studio, 0, "Initial meter").is_none());
        let cmd = click(&ctx, &mut studio, 0, "Apply time map").unwrap();
        assert_eq!(
            cmd["initial_meter"],
            json!({"meter":[4,4],"groups":[],"accents":[]})
        );
        assert!(cmd.get("changes").is_none());
        studio.time_map = None;
        assert!(click(&ctx, &mut studio, 0, "7/8").is_none());
        let cmd = click(&ctx, &mut studio, 0, "Apply time map").unwrap();
        assert_eq!(cmd["changes"][0]["action"], "add");
        assert_eq!(cmd["changes"][0]["bar"], 3);
        assert_eq!(cmd["changes"][0]["groups"], json!([2, 2, 3]));
    }

    #[test]
    fn transport_stages_a_ramp_and_meter_in_one_request() {
        let ctx = Context::default();
        let project = serde_json::from_value(json!({"id":"map_test","id_persisted":true,
            "title":"Map","tempo":100,"meter":[4,4],
            "bars":8,"sections":[],"tracks":[]}))
        .unwrap();
        let mut studio = Studio {
            doc: Some(Box::new(Document {
                file: "local.velto".into(),
                revision: 42,
                project: Some(project),
                source: String::new(),
                error: None,
            })),
            ..Default::default()
        };
        for label in ["Time map", "+ Tempo point", "Linear ramp", "+ Meter change"] {
            assert!(click(&ctx, &mut studio, 0, label).is_none());
        }
        let cmd = click(&ctx, &mut studio, 0, "Apply time map").unwrap();
        assert_eq!(cmd["op"], "edit_time_map");
        assert_eq!(cmd["revision"], 42);
        assert_eq!(cmd["changes"][0]["meter"], json!([3, 4]));
        assert_eq!(cmd["changes"][1]["curve"], "linear");
        assert_ne!(cmd["changes"][0]["id"], cmd["changes"][1]["id"]);
        studio.doc.as_mut().unwrap().revision += 1;
        assert!(click(&ctx, &mut studio, 0, "Reload time map").is_none());
        assert!(studio.time_map.unwrap().rows.is_empty());
    }
}

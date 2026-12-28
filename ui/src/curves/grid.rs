//! All snapping runs in project time and target units, before conversion back to source space.
use super::*;
use q::{Direction, Feel, Grid, Interval, Merge, Modifier, ValueGrid};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Values {
    Step,
    Levels,
    Allowed,
    Bend,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Anchors {
    None,
    Starts,
    Ends,
    Sections,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct GridOptions {
    pub live: [bool; 2],
    // Existing curve grids predate the timeline option and can have custom targets.
    #[serde(default)]
    pub follow_timeline: bool,
    pub post: [bool; 2],
    pub interval: Interval,
    anchors: Anchors,
    swing: f64,
    pub offset: f64,
    direction: Direction,
    threshold: Option<f64>,
    preserve: bool,
    strength: [f64; 2],
    values: Values,
    step: f64,
    levels: u32,
    allowed: String,
    bend_range: f64,
    pub merge: Merge,
}

impl Default for GridOptions {
    fn default() -> Self {
        Self {
            live: [false, false],
            follow_timeline: true,
            post: [true, false],
            interval: Interval::Beats { step: 0.25 },
            anchors: Anchors::None,
            swing: 0.,
            offset: 0.,
            direction: Direction::Nearest,
            threshold: None,
            preserve: false,
            strength: [1., 1.],
            values: Values::Step,
            step: 1.,
            levels: 8,
            allowed: "0, 64, 127".into(),
            bend_range: 2.,
            merge: Merge::Last,
        }
    }
}

impl GridOptions {
    fn time(&self, project: &Project, lane: Lane<'_>, live: bool) -> q::X {
        let grid = match self.anchors {
            Anchors::None => Grid::Regular {
                interval: self.interval,
                feel: Feel::Swing { amount: self.swing },
            },
            Anchors::Sections => Grid::Anchors {
                beats: project
                    .sections
                    .iter()
                    .map(|(bar, _)| project.bar_start(*bar))
                    .collect(),
            },
            edge => {
                let track = Target::parse(&lane.i.target).unwrap().track();
                let beats = project
                    .tracks
                    .iter()
                    .filter(|t| t.id == track)
                    .flat_map(|t| &t.clips)
                    .flat_map(|c| {
                        c.notes.iter().map(move |n| {
                            c.start + n.start + if edge == Anchors::Ends { n.length } else { 0. }
                        })
                    })
                    .take(q::MAX_ANCHORS + 1)
                    .collect();
                Grid::Anchors { beats }
            }
        };
        q::X {
            grid,
            offset: self.offset,
            direction: self.direction,
            threshold: self.threshold,
            strength: self.strength[0],
            preserve_endpoints: !live && self.preserve,
        }
    }

    fn value(&self, lane: Lane<'_>) -> Result<q::Y, String> {
        let map = &lane.i.transform;
        let (min, max) = (map.from.min(map.to), map.from.max(map.to));
        let grid = match self.values {
            Values::Step => ValueGrid::Step {
                min,
                max,
                step: self.step.max(lane.domain.step),
            },
            Values::Levels => ValueGrid::Levels {
                min,
                max,
                count: self.levels,
            },
            Values::Allowed => {
                let values = self
                    .allowed
                    .split(',')
                    .map(|s| {
                        s.trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|v| lane.domain.contains(*v) && (min..=max).contains(v))
                            .ok_or_else(|| {
                                format!("Enter values in {min}..{max} {}.", lane.domain.unit)
                            })
                    })
                    .collect::<Result<_, _>>()?;
                ValueGrid::Allowed { values }
            }
            Values::Bend => {
                if !matches!(
                    Target::parse(&lane.i.target),
                    Some(Target::PitchBend { .. })
                ) {
                    return Err("Choose pitch bend targets for semitone snapping.".into());
                }
                ValueGrid::PitchBend {
                    range_semitones: self.bend_range,
                    step_semitones: self.step,
                }
            }
        };
        Ok(q::Y {
            grid,
            strength: self.strength[1],
        })
    }

    pub fn snap(
        &self,
        project: &Project,
        lane: Lane<'_>,
        mut points: Vec<q::Point>,
        live: bool,
        snap: Option<TimeSnap>,
        reference: Option<f64>,
    ) -> Result<q::Preview, String> {
        let [mut x, y] = if live { self.live } else { self.post };
        let bounds = BeatRange {
            start: lane.i.start,
            end: lane.end(),
        };
        if x && let Some(time) = snap {
            if time.mode == SnapMode::Continuous {
                x = false;
            } else if self.follow_timeline || time.mode == SnapMode::Relative {
                for p in &mut points {
                    if !same(p.x, bounds.start) {
                        p.x = time.at(p.x, reference).clamp(bounds.start, bounds.end);
                    }
                }
                x = false;
            }
        }
        q::Quantize {
            points,
            x: x.then(|| self.time(project, lane, live)),
            y: y.then(|| self.value(lane)).transpose()?,
            merge: self.merge,
        }
        .preview_live(project, bounds, snap)
        .map_err(String::from)
    }

    pub fn controls(&mut self, ui: &mut Ui, zh: bool) {
        let t = |s: &str| tr(zh, s);
        ui.horizontal(|ui| {
            ui.label(t("Live snap"));
            ui.toggle_value(&mut self.live[0], "X");
            ui.toggle_value(&mut self.live[1], "Y");
            ui.separator();
            ui.label(t("Quantize"));
            ui.toggle_value(&mut self.post[0], "X");
            ui.toggle_value(&mut self.post[1], "Y");
        });
        ui.checkbox(&mut self.follow_timeline, t("Follow timeline grid"));
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("X");
            for (name, kind) in [
                ("Beats", Interval::Beats { step: 0.25 }),
                (
                    "Notes",
                    Interval::Note {
                        denominator: 16,
                        modifier: Modifier::Straight,
                    },
                ),
                ("ms", Interval::Milliseconds { step: 125. }),
            ] {
                let current =
                    std::mem::discriminant(&kind) == std::mem::discriminant(&self.interval);
                if ui.selectable_label(current, t(name)).clicked() && !current {
                    self.interval = kind;
                }
            }
            match &mut self.interval {
                Interval::Beats { step } | Interval::Milliseconds { step } => {
                    let speed = if *step > 10. { 1. } else { 0.01 };
                    ui.add(DragValue::new(step).range(0.0001..=1e6).speed(speed));
                }
                Interval::Note { denominator, .. } => {
                    ComboBox::from_id_salt("duration")
                        .width(54.)
                        .selected_text(format!("1/{denominator}"))
                        .show_ui(ui, |ui| {
                            for d in 0..=10 {
                                ui.selectable_value(denominator, 1 << d, format!("1/{}", 1 << d));
                            }
                        });
                }
            }
        });
        if let Interval::Note { modifier, .. } = &mut self.interval {
            ui.horizontal(|ui| {
                for (kind, label) in [
                    (Modifier::Straight, "Straight"),
                    (Modifier::Triplet, "Triplet"),
                    (Modifier::Dotted, "Dotted"),
                ] {
                    ui.selectable_value(modifier, kind, t(label));
                }
            });
        }
        ui.horizontal(|ui| {
            for (anchor, name) in [
                (Anchors::None, "Grid"),
                (Anchors::Starts, "Note starts"),
                (Anchors::Ends, "Note ends"),
                (Anchors::Sections, "Sections"),
            ] {
                ui.selectable_value(&mut self.anchors, anchor, t(name));
            }
        });
        ui.horizontal(|ui| {
            ui.label(t("Offset"));
            ui.add(DragValue::new(&mut self.offset).speed(0.01));
            ui.label(t("Swing"));
            ui.add_enabled(
                self.anchors == Anchors::None,
                DragValue::new(&mut self.swing)
                    .range(-0.99..=0.99)
                    .speed(0.01),
            );
        });
        ui.horizontal(|ui| {
            for (dir, name) in [
                (Direction::Nearest, "Nearest"),
                (Direction::Earlier, "Earlier"),
                (Direction::Later, "Later"),
            ] {
                ui.selectable_value(&mut self.direction, dir, t(name));
            }
        });
        ui.horizontal(|ui| {
            let mut enabled = self.threshold.is_some();
            if ui.checkbox(&mut enabled, t("Threshold")).changed() {
                self.threshold = enabled.then_some(0.1);
            }
            if let Some(max) = self.threshold.as_mut() {
                ui.add(DragValue::new(max).range(0.0..=1e6).speed(0.01));
            }
            ui.checkbox(&mut self.preserve, t("Pin endpoints"));
        });
        ui.add(Slider::new(&mut self.strength[0], 0.0..=1.).text(t("X strength")));
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Y");
            for (v, name) in [
                (Values::Step, "Native step"),
                (Values::Levels, "Levels"),
                (Values::Allowed, "List"),
                (Values::Bend, "Bend"),
            ] {
                ui.selectable_value(&mut self.values, v, t(name));
            }
        });
        ui.horizontal(|ui| match self.values {
            Values::Step | Values::Bend => {
                if self.values == Values::Bend {
                    ui.label(t("Bend range"));
                    ui.add(
                        DragValue::new(&mut self.bend_range)
                            .range(0.01..=96.)
                            .speed(0.1),
                    );
                    ui.label(t("Semitones"));
                }
                ui.add(
                    DragValue::new(&mut self.step)
                        .range(0.0001..=16383.)
                        .speed(0.01),
                );
            }
            Values::Levels => {
                ui.add(DragValue::new(&mut self.levels).range(2..=20000));
            }
            Values::Allowed => {
                ui.add(
                    TextEdit::singleline(&mut self.allowed)
                        .desired_width(225.)
                        .char_limit(2048),
                );
            }
        });
        ui.add(Slider::new(&mut self.strength[1], 0.0..=1.).text(t("Y strength")));
        ui.separator();
        ui.label(t("Same beat"));
        ui.horizontal(|ui| {
            for (m, name) in [
                (Merge::Last, "Last"),
                (Merge::Average, "Average"),
                (Merge::Minimum, "Minimum"),
                (Merge::Maximum, "Maximum"),
            ] {
                ui.selectable_value(&mut self.merge, m, t(name));
            }
        });
    }
}

//! Edit a local draft, then send one command. A batch must pass engine preview first.
use super::edit::{Change, Editor, Preview, Target};
use crate::{arrangement::freeze_names::FreezeNames, theme::Theme, tr};
use egui::*;
use serde_json::Value;
use velto_protocol::{
    Document, Project,
    media::{EnvelopePoint, FadeShape, Region, WarpPoint},
    parameters::Curve,
};

impl Editor {
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        targets: &[Target<'_>],
        zh: bool,
        theme: &Theme,
        sensitivity: f32,
        preparation: &mut super::Preparation,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        let first = *targets.first()?;
        self.focus(doc.revision, targets);
        let text = |key: &str| tr(zh, key);
        let batch = targets.len() > 1;
        let id = if batch {
            targets.len().to_string()
        } else {
            first.clip.id.clone()
        };
        let title = ui
            .strong(format!("{} · {id}", text("Media clip")))
            .on_hover_text(&first.clip.uid);
        if self.reveal.as_deref() == Some(&first.clip.uid) {
            title.scroll_to_me(Some(Align::Min));
            self.reveal = None;
        }
        let key = Id::new((
            "media-apply",
            &doc.file,
            &project.id,
            doc.revision,
            targets.iter().map(|t| &t.clip.uid).collect::<Vec<_>>(),
        ));
        let mut submitted = crate::preview::get::<Change>(ui.ctx(), key);
        let r = first.region;
        let names = FreezeNames::new(project, zh);
        let mut out = None;
        if !batch {
            let source = first.source(project);
            ui.add(
                Label::new(format!(
                    "{}   [{:.4}, {:.4}) s",
                    names.clip(first.track, &r.source),
                    r.offset_seconds,
                    r.offset_seconds + r.duration_seconds
                ))
                .truncate(),
            )
            .on_hover_text(crate::widgets::display_path(
                source.map_or("", |s| s.path.as_str()),
            ));
            if let Some(source) = source
                && let Some(frames) = r.frame_range(source)
            {
                ui.weak(format!(
                    "[{}, {}) {} · {} Hz",
                    frames.start,
                    frames.end,
                    text("frames"),
                    source.sample_rate.unwrap_or_default()
                ));
            }
            ui.colored_label(
                theme.muted,
                format!(
                    "[{:.3}, {:.3}) {} · {:.4} s · {:.2} dB",
                    first.clip.start,
                    first.span().end,
                    text("Beats"),
                    r.output_seconds(),
                    match &submitted {
                        Some(Change::Gain(db)) => *db,
                        _ => r.edits.gain_db,
                    }
                ),
            );
            if let Some(source) = source {
                ui.push_id(("clip_source", doc.revision, &source.id), |ui| {
                    if let Some(path) = &mut self.relink {
                        crate::widgets::path_field(ui, path, "", f32::INFINITY);
                        let cancel = ui
                            .horizontal_wrapped(|ui| {
                                #[cfg(any(windows, target_os = "macos"))]
                                super::browse(ui, doc, path, zh);
                                out = super::relink(ui, doc, source, path, zh);
                                ui.small_button(text("Cancel")).clicked()
                            })
                            .inner;
                        if cancel {
                            self.relink = None;
                        }
                    } else {
                        let path = crate::widgets::display_path(&source.path);
                        ui.add(Label::new(path.clone()).truncate())
                            .on_hover_text(path);
                        out = preparation.source(ui, doc, source, zh);
                        if ui.small_button(text("Relink…")).clicked() {
                            self.relink = Some(source.path.clone());
                        }
                    }
                });
            }
            preparation.processing(ui, doc.revision, &first.clip.uid, zh);
            if self.relink.is_some() {
                return out;
            }
        }

        let draft = if let Some(held) = &mut submitted {
            ui.disable();
            held
        } else {
            self.change
                .get_or_insert_with(|| Change::Gain(r.edits.gain_db))
        };
        let before = draft.clone();
        ui.push_id(("media_edit", doc.revision, &first.clip.uid), |ui| {
            draft.choose(ui, project, targets, zh);
            ui.push_id(draft.label(), |ui| {
                draft.controls(ui, project, targets, zh, f64::from(sensitivity), &names);
            });
        });
        if before != *draft {
            self.preview = None;
        }
        if batch {
            ui.separator();
            let height = ui.text_style_height(&TextStyle::Small);
            ScrollArea::vertical()
                .id_salt("media_batch")
                .max_height(5. * height)
                .show_rows(ui, height, targets.len(), |ui, rows| {
                    for &target in &targets[rows] {
                        let summary = draft.summary(target, first, zh, &names);
                        ui.add(
                            Label::new(
                                RichText::new(format!("{} · {summary}", target.clip.uid)).small(),
                            )
                            .truncate(),
                        )
                        .on_hover_text(format!(
                            "{} · {}\n{summary}",
                            target.track.id, target.clip.uid
                        ));
                    }
                });
        }
        let consolidate = matches!(draft, Change::Consolidate { .. });
        let pending = matches!(self.preview, Some(Preview::Pending(_) | Preview::Queued(_)));
        let ready = matches!(self.preview, Some(Preview::Ready(_)));
        if let Some(Preview::Error(message)) = &self.preview {
            ui.colored_label(ui.visuals().error_fg_color, text(message));
        } else if ready {
            ui.colored_label(theme.accent, text("Preview valid · one undo step"));
        }
        ui.horizontal_wrapped(|ui| {
            let label = if consolidate {
                "Queue consolidation"
            } else if batch && !ready {
                "Preview"
            } else {
                "Apply"
            };
            if ui
                .add_enabled(!pending && doc.error.is_none(), Button::new(text(label)))
                .clicked()
            {
                let change = self.change.clone();
                out = if ready {
                    self.apply()
                } else {
                    self.prepare(project, targets)
                };
                if !consolidate && let (Some(request), Some(change)) = (&out, change) {
                    crate::preview::stage(
                        ui.ctx(),
                        key,
                        request,
                        crate::preview::Until::Document(doc.revision),
                        change,
                    );
                }
            }
            if ui.button(text("Cancel")).clicked() {
                self.cancel();
            }
        });
        out
    }
}

fn shape_name(shape: FadeShape) -> &'static str {
    match shape {
        FadeShape::Linear => "Linear",
        FadeShape::EqualPower => "Equal power",
        FadeShape::SCurve => "S-curve",
    }
}

fn shape_picker(ui: &mut Ui, shape: &mut FadeShape, zh: bool) {
    ComboBox::from_id_salt("shape")
        .selected_text(tr(zh, shape_name(*shape)))
        .show_ui(ui, |ui| {
            for item in FadeShape::ALL {
                ui.selectable_value(shape, item, tr(zh, shape_name(item)));
            }
        });
}

impl Change {
    fn label(&self) -> &'static str {
        use Change::*;
        match self {
            Gain(_) => "Clip gain",
            Consolidate { .. } => "Consolidate",
            Fade { incoming: true, .. } => "Fade in",
            Fade { .. } => "Fade out",
            Reverse(_) => "Reverse",
            Move { copy: true, .. } => "Copy clip",
            Move { .. } => "Move",
            Slip(_) => "Slip",
            Duration(_) => "Duration (s)",
            SlipFrames(_) => "Slip (frames)",
            DurationFrames(_) => "Duration (frames)",
            Trim(_) => "Trim",
            Split(_) => "Split",
            Crossfade { .. } => "Crossfade",
            Envelope(_) => "Gain envelope",
            Pitch(_) => "Pitch",
            Stretch(_) => "Stretch ratio",
            Warp { .. } => "Warp anchors",
        }
    }

    fn choose(&mut self, ui: &mut Ui, p: &Project, targets: &[Target<'_>], zh: bool) {
        use Change::*;
        let first = targets[0];
        let clip = first.clip;
        let r = first.region;
        let e = &r.edits;
        let single = targets.len() == 1;
        ComboBox::from_id_salt("operation")
            .width(ui.available_width())
            .selected_text(tr(zh, self.label()))
            .show_ui(ui, |ui| {
                let mut choice = |value: Change| {
                    if ui
                        .selectable_label(self.label() == value.label(), tr(zh, value.label()))
                        .clicked()
                    {
                        *self = value;
                    }
                };
                choice(Gain(e.gain_db));
                choice(Fade {
                    incoming: true,
                    seconds: e.fade_in_seconds,
                    shape: e.fade_in_shape,
                });
                choice(Fade {
                    incoming: false,
                    seconds: e.fade_out_seconds,
                    shape: e.fade_out_shape,
                });
                if targets.len() <= 2 {
                    let other = peers(targets)
                        .next()
                        .map(|t| t.clip.uid.clone())
                        .unwrap_or_default();
                    choice(Crossfade {
                        other,
                        shape: FadeShape::EqualPower,
                    });
                }
                choice(Reverse(e.reverse));
                choice(Change::consolidate(targets));
                if single {
                    choice(Envelope(e.envelope.clone()));
                }
                for copy in [false, true] {
                    choice(Move {
                        copy,
                        start: if copy { first.span().end } else { clip.start },
                        track: None,
                    });
                }
                choice(Slip(r.offset_seconds));
                choice(Duration(r.duration_seconds));
                if single {
                    if let Some(frames) = first.source(p).and_then(|s| r.frame_range(s)) {
                        choice(SlipFrames(frames.start));
                        choice(DurationFrames(frames.end - frames.start));
                    }
                    choice(Trim(first.span()));
                    choice(Split(clip.start + clip.length * 0.5));
                }
                choice(Pitch(e.pitch_semitones));
                choice(Stretch(e.stretch_ratio));
                if single {
                    choice(new_anchor(r));
                }
            });
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        p: &Project,
        targets: &[Target<'_>],
        zh: bool,
        speed: f64,
        names: &FreezeNames<'_>,
    ) {
        use Change::*;
        let text = |key: &str| tr(zh, key);
        let first = targets[0];
        let number = |ui: &mut Ui, n: &mut f64, min: f64, max: f64, label: &str| {
            ui.horizontal_wrapped(|ui| {
                let hint = if min == f64::EPSILON {
                    format!("0 < t ≤ {max:.6}")
                } else if max == f64::MAX {
                    format!("≥ {min}")
                } else {
                    format!("{min} … {max}")
                };
                ui.add(
                    DragValue::new(n)
                        .range(min..=max.max(min))
                        .speed(0.01 * speed)
                        .max_decimals(8)
                        .clamp_existing_to_range(false),
                )
                .on_hover_text(&hint);
                ui.label(text(label)).on_hover_text(hint);
            });
        };
        match self {
            Consolidate { range, path } => {
                number(ui, &mut range.start, 0., p.beats(), "Start (beats)");
                number(ui, &mut range.end, 0., p.beats(), "End (beats)");
                crate::widgets::path_field(ui, path, text("New WAV path"), f32::INFINITY);
                ui.weak(text("Queue a pre-fader WAV. Replace complete clips on one track after export. Undo keeps both files. Follow File → Export audio."));
            }
            Gain(db) => number(ui, db, -90., 12., "Gain (dB)"),
            Fade { seconds, shape, .. } => {
                number(ui, seconds, 0., f64::MAX, "Duration (s)");
                shape_picker(ui, shape, zh);
            }
            Reverse(enabled) => {
                ui.checkbox(enabled, text("Reverse"));
            }
            Move { start, track, .. } => {
                let last = p.seconds_at(p.beats());
                let mut min = 0_f64;
                let mut max = p.beats();
                for &target in targets {
                    let delta = target.clip.start - first.clip.start;
                    min = min.max(-delta);
                    max = max.min(
                        p.beat_at_seconds((last - target.region.output_seconds()).max(0.)) - delta,
                    );
                }
                number(ui, start, min, max, "Start (beats)");
                if targets.len() > 1 {
                    ui.weak(text("The first start shifts the group together."));
                } else {
                    ComboBox::from_id_salt("destination")
                        .width(ui.available_width())
                        .selected_text(track.as_ref().unwrap_or(&first.track.id))
                        .show_ui(ui, |ui| {
                            for t in &p.tracks {
                                ui.selectable_value(
                                    track,
                                    (t.id != first.track.id).then(|| t.id.clone()),
                                    format!("{} · {}", t.name, t.id),
                                );
                            }
                        });
                }
            }
            Slip(offset) => {
                let limit = targets
                    .iter()
                    .filter_map(|t| {
                        Some(t.source(p)?.duration_seconds? - t.region.duration_seconds)
                    })
                    .fold(f64::MAX, f64::min);
                number(ui, offset, 0., limit, "Source in (s)");
                ui.weak(text(
                    "Absolute source offset. Position and length stay fixed.",
                ));
            }
            SlipFrames(_) | DurationFrames(_) => {
                let Some(source) = first.source(p) else {
                    return;
                };
                let (Some(count), Some(rate)) = (source.frames, source.sample_rate) else {
                    return;
                };
                let (value, min, used, label) = match self {
                    SlipFrames(n) => (n, 0, first.region.duration_seconds, "Absolute source frame"),
                    DurationFrames(n) => (n, 1, first.region.offset_seconds, "Source frames"),
                    _ => unreachable!(),
                };
                let max = count
                    .saturating_sub((used * f64::from(rate)).round() as u64)
                    .max(min);
                ui.horizontal_wrapped(|ui| {
                    ui.add(DragValue::new(value).range(min..=max))
                        .on_hover_text(format!("{min} … {max} · {rate} Hz"));
                    ui.label(text(label));
                });
            }
            Duration(duration) => {
                let limit = targets
                    .iter()
                    .map(|t| {
                        let remaining = p.seconds_at(p.beats()) - p.seconds_at(t.clip.start);
                        let ratio = t.region.edits.stretch_ratio;
                        let source = t
                            .source(p)
                            .and_then(|s| s.duration_seconds)
                            .unwrap_or(f64::MAX);
                        (source - t.region.offset_seconds).min(remaining / ratio)
                    })
                    .fold(f64::MAX, f64::min);
                number(ui, duration, f64::EPSILON, limit, "Source length (s)");
            }
            Trim(range) => {
                number(ui, &mut range.start, 0., p.beats(), "Start (beats)");
                number(ui, &mut range.end, 0., p.beats(), "End (beats)");
                if let Some(trimmed) = first.trimmed(p, *range) {
                    ui.weak(format!(
                        "{}   [{:.4}, {:.4}) s",
                        names.clip(first.track, &trimmed.source),
                        trimmed.offset_seconds,
                        trimmed.offset_seconds + trimmed.duration_seconds
                    ));
                } else {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        text("Trim must overlap the clip and fit the source."),
                    );
                }
            }
            Split(at) => number(ui, at, first.clip.start, first.span().end, "Cut (beats)"),
            Crossfade { other, shape } => {
                let mut overlap = None;
                ComboBox::from_id_salt("pair")
                    .width(ui.available_width())
                    .selected_text(other.as_str())
                    .show_ui(ui, |ui| {
                        for t in peers(targets) {
                            ui.selectable_value(other, t.clip.uid.clone(), &t.clip.uid);
                        }
                    });
                if let Some((left, right)) = peers(targets)
                    .find(|t| t.clip.uid == *other)
                    .and_then(|t| first.overlap(t))
                {
                    overlap = Some(p.seconds_at(left.span().end) - p.seconds_at(right.clip.start));
                }
                if let Some(seconds) = overlap {
                    ui.label(format!("{}   {seconds:.4} s", text("Overlap")));
                    shape_picker(ui, shape, zh);
                } else {
                    ui.weak(text("Select two partially overlapping clips on one track."));
                }
            }
            Envelope(points) => envelope(
                ui,
                points,
                first.region.output_seconds(),
                first.region.edits.gain_db,
                zh,
                speed,
            ),
            Pitch(value) => number(ui, value, -48., 48., "Semitones"),
            Stretch(value) => number(ui, value, 1. / 16., 16., "Output / source"),
            Warp { .. } => warp(ui, self, first, p, zh, speed),
        }
    }

    fn summary(
        &self,
        t: Target<'_>,
        first: Target<'_>,
        zh: bool,
        names: &FreezeNames<'_>,
    ) -> String {
        use Change::*;
        let r = t.region;
        let e = &r.edits;
        match self {
            Gain(db) => format!("{:.2} → {db:.2} dB", e.gain_db),
            Reverse(reverse) => {
                let state = |on| tr(zh, if on { "On" } else { "Off" });
                format!("{} → {}", state(e.reverse), state(*reverse))
            }
            Fade {
                incoming,
                seconds,
                shape,
            } => {
                let (old, old_shape) = if *incoming {
                    (e.fade_in_seconds, e.fade_in_shape)
                } else {
                    (e.fade_out_seconds, e.fade_out_shape)
                };
                format!(
                    "{old:.3} {} → {seconds:.3} s {}",
                    tr(zh, shape_name(old_shape)),
                    tr(zh, shape_name(*shape))
                )
            }
            Move { start, .. } => format!(
                "{:.3} → {:.3} {}",
                t.clip.start,
                t.clip.start + (start - first.clip.start),
                tr(zh, "Beats")
            ),
            Slip(n) => format!("{:.4} → {n:.4} s", r.offset_seconds),
            Duration(n) => format!("{:.4} → {n:.4} s", r.duration_seconds),
            Pitch(n) => format!("{} → {n}", e.pitch_semitones),
            Stretch(n) => format!("{} → {n}", e.stretch_ratio),
            _ => names.clip(t.track, &r.source).to_owned(),
        }
    }
}

fn peers<'a>(targets: &'a [Target<'a>]) -> impl Iterator<Item = Target<'a>> {
    let first = targets[0];
    first
        .track
        .clips
        .iter()
        .filter_map(move |c| Target::new(first.track, c))
        .filter(move |t| targets.len() == 1 || targets[1].clip.uid == t.clip.uid)
        .filter(move |&t| first.overlap(t).is_some())
}

fn new_id(prefix: &str, mut used: impl FnMut(&str) -> bool) -> String {
    (1..)
        .map(|n| format!("{prefix}{n}"))
        .find(|id| !used(id))
        .unwrap()
}

fn envelope(
    ui: &mut Ui,
    points: &mut Vec<EnvelopePoint>,
    duration: f64,
    gain: f64,
    zh: bool,
    speed: f64,
) {
    ui.weak(tr(zh, "Local seconds · −90 to +12 dB"));
    let mut remove = None;
    for (i, point) in points.iter_mut().enumerate() {
        ui.push_id(&point.id, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(&point.id);
                if (0.0..=duration).contains(&point.seconds) {
                    ui.add(
                        DragValue::new(&mut point.seconds)
                            .range(0.0..=duration)
                            .speed(0.005 * speed)
                            .max_decimals(8)
                            .suffix(" s"),
                    );
                } else {
                    ui.weak(format!(
                        "{:.4} s · {}",
                        point.seconds,
                        tr(zh, "Outside trim")
                    ));
                }
                ui.add(
                    DragValue::new(&mut point.gain_db)
                        .range(-90.0..=12.)
                        .speed(0.1 * speed)
                        .suffix(" dB"),
                );
                let hold = point.curve == Curve::Hold;
                if ui
                    .small_button(tr(zh, if hold { "Hold value" } else { "Linear" }))
                    .clicked()
                {
                    point.curve = if hold { Curve::Linear } else { Curve::Hold };
                }
                if ui.small_button(tr(zh, "Remove")).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        points.remove(i);
    }
    ui.horizontal_wrapped(|ui| {
        if ui.small_button(tr(zh, "Add point")).clicked() {
            let id = new_id("p", |id| points.iter().any(|p| p.id == id));
            let mut times = points
                .iter()
                .map(|p| p.seconds)
                .filter(|t| (0.0..=duration).contains(t))
                .collect::<Vec<_>>();
            times.extend([0., duration]);
            times.sort_by(f64::total_cmp);
            let gap = times
                .windows(2)
                .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
                .unwrap();
            let seconds = if times[1] > 0. {
                0.
            } else if times[times.len() - 2] < duration {
                duration
            } else {
                (gap[0] + gap[1]) * 0.5
            };
            points.push(EnvelopePoint {
                id,
                seconds,
                gain_db: gain,
                curve: Curve::Linear,
            });
            points.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
        }
        if ui.small_button(tr(zh, "Clear")).clicked() {
            points.clear();
        }
    });
}

pub(super) fn visible_anchors(region: &Region) -> impl Iterator<Item = &WarpPoint> {
    let inside = |n, limit| {
        n > 0.
            && n < limit
            && !velto_protocol::BeatRange::same_beat(n, 0.)
            && !velto_protocol::BeatRange::same_beat(n, limit)
    };
    let output = region.output_seconds();
    region.edits.warp.iter().filter(move |point| {
        inside(point.seconds, output) && inside(point.source_seconds, region.duration_seconds)
    })
}

fn new_anchor(region: &Region) -> Change {
    let id = new_id("w", |id| region.edits.warp.iter().any(|p| p.id == id));
    // Split the longest visible segment without changing its slope. Hidden IDs stay reserved.
    let output = region.output_seconds();
    let source = region.duration_seconds;
    let mut start = (0., 0.);
    let mut gap = 0.;
    let mut middle = (0., 0.);
    for end in visible_anchors(region)
        .map(|p| (p.seconds, p.source_seconds))
        .chain([(output, source)])
    {
        if end.0 - start.0 > gap {
            gap = end.0 - start.0;
            middle = ((start.0 + end.0) * 0.5, (start.1 + end.1) * 0.5);
        }
        start = end;
    }
    Change::Warp {
        action: "add",
        id,
        seconds: middle.0,
        source_seconds: middle.1,
        beat: None,
        source_frame: None,
    }
}

fn warp(ui: &mut Ui, change: &mut Change, t: Target<'_>, p: &Project, zh: bool, speed: f64) {
    let Change::Warp { id, .. } = change else {
        return;
    };
    let selected = id.clone();
    ComboBox::from_id_salt("anchors")
        .selected_text(&selected)
        .show_ui(ui, |ui| {
            if ui.selectable_label(false, tr(zh, "New anchor")).clicked() {
                *change = new_anchor(t.region);
            }
            for point in visible_anchors(t.region) {
                if ui
                    .selectable_label(selected == point.id, &point.id)
                    .clicked()
                {
                    *change = Change::Warp {
                        action: "update",
                        id: point.id.clone(),
                        seconds: point.seconds,
                        source_seconds: point.source_seconds,
                        beat: None,
                        source_frame: None,
                    };
                }
            }
        });
    let Change::Warp {
        action,
        seconds,
        source_seconds,
        beat,
        source_frame,
        ..
    } = change
    else {
        return;
    };
    if *action != "add" {
        let mut delete = *action == "delete";
        ui.checkbox(&mut delete, tr(zh, "Delete point"));
        *action = if delete { "delete" } else { "update" };
    }
    ui.weak(tr(
        zh,
        "Local and source seconds increase from the playback start, even in reverse. Each segment must stretch by 1/16 to 16.",
    ));
    ui.add_enabled_ui(*action != "delete", |ui| {
        let start = p.seconds_at(t.clip.start);
        let mut project_beats = beat.is_some();
        if ui
            .checkbox(&mut project_beats, tr(zh, "Project beat"))
            .changed()
        {
            *beat = project_beats.then(|| p.beat_at_seconds(start + *seconds));
        }
        if let Some(at) = beat {
            ui.add(
                DragValue::new(at)
                    .range(t.clip.start..=t.span().end)
                    .speed(0.01 * speed)
                    .max_decimals(8),
            );
            *seconds = p.seconds_at(*at) - start;
        } else {
            local_time(
                ui,
                seconds,
                t.region.output_seconds(),
                speed,
                tr(zh, "Local time (s)"),
            );
        }
        if let Some(source) = t.source(p)
            && let Some(rate) = source.sample_rate
            && let Some(bounds) = t.region.frame_range(source)
        {
            let rate = f64::from(rate);
            let mut frames = source_frame.is_some();
            let r = t.region;
            let elapsed = |s: f64| {
                if r.edits.reverse {
                    r.duration_seconds - s
                } else {
                    s
                }
            };
            if ui
                .checkbox(&mut frames, tr(zh, "Absolute source frame"))
                .changed()
            {
                *source_frame = frames
                    .then(|| ((r.offset_seconds + elapsed(*source_seconds)) * rate).round() as u64);
            }
            if let Some(frame) = source_frame {
                ui.add(DragValue::new(frame).range(bounds.start..=bounds.end))
                    .on_hover_text(format!("{} … {} · {rate} Hz", bounds.start, bounds.end));
                *source_seconds = elapsed(*frame as f64 / rate - r.offset_seconds);
                return;
            }
        }
        local_time(
            ui,
            source_seconds,
            t.region.duration_seconds,
            speed,
            tr(zh, "Source time (s)"),
        );
    });
}

fn local_time(ui: &mut Ui, n: &mut f64, max: f64, speed: f64, label: String) {
    ui.horizontal_wrapped(|ui| {
        ui.add(
            DragValue::new(n)
                .range(0.0..=max)
                .clamp_existing_to_range(false)
                .speed(0.005 * speed)
                .max_decimals(8),
        )
        .on_hover_text(format!("0 < t < {max}"));
        ui.label(label);
    });
}

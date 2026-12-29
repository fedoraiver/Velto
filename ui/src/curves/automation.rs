//! Track points retain their own IDs, native ranges and project beat positions.
use super::Editor;
use crate::{
    Action, Desktop,
    actions::Hints,
    extensions::Extensions,
    layout::Panel,
    mouse, tr,
    widgets::{number, pointer_cancelled},
};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{
    BeatRange, Document, Project, Status, Track,
    parameters::{Curve, Parameter},
};

impl Editor {
    pub(crate) fn automation_links(
        &mut self,
        ui: &mut Ui,
        zh: bool,
        desktop: &Desktop,
        hints: &Hints,
        action: &mut Option<Action>,
    ) {
        let enabled = !desktop.workspace.disabled.contains(&Panel::Curves);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, "Automation"));
            for (key, label) in [
                (Parameter::Gain, "Gain curve"),
                (Parameter::Pan, "Pan curve"),
            ] {
                if ui
                    .add_enabled(enabled, Button::new(tr(zh, label)).small())
                    .on_hover_text(
                        hints.tooltip(Action::Curves.id(), tr(zh, "Edit track points in Curves")),
                    )
                    .on_disabled_hover_text(tr(zh, "Enable the Curves panel first."))
                    .clicked()
                {
                    self.abort_transfer();
                    self.open_track_points(key);
                    *action = Some(Action::Curves);
                }
            }
        });
    }

    fn open_track_points(&mut self, key: Parameter) {
        self.cancel();
        self.embedded = None;
        self.automation = Some(TrackPoints::new(key));
    }

    pub(super) fn automation_tabs(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        status: &Status,
        zh: bool,
    ) {
        let t = |s: &str| tr(zh, s);
        let track = selected_track(project, status);
        ui.horizontal_wrapped(|ui| {
            let editing_points = self.automation.is_some();
            if ui
                .selectable_label(editing_points, t("Track points"))
                .clicked()
                && !editing_points
            {
                let key = project
                    .curves
                    .instances
                    .iter()
                    .find(|i| i.id == self.focus)
                    .and_then(|i| Parameter::resolve(project, &i.target))
                    .filter(|(owner, _)| track.is_some_and(|tr| owner.id == tr.id))
                    .map(|(_, key)| key)
                    .or_else(|| track.and_then(|tr| tr.automation.first().map(|p| p.parameter)))
                    .unwrap_or(Parameter::Gain);
                self.open_track_points(key);
            }
            if ui
                .selectable_label(!editing_points, t("Shared curves"))
                .clicked()
                && let Some(points) = self.automation.take()
                && let Some(track) = track
            {
                let address = points.key.address(&track.id);
                if let Some(instance) = project
                    .curves
                    .active(&address, status.beat)
                    .map(|(i, _)| i)
                    .or_else(|| {
                        project
                            .curves
                            .instances
                            .iter()
                            .find(|i| i.target == address)
                    })
                {
                    if !self.lanes.contains(&instance.id) {
                        self.lanes.push(instance.id.clone());
                    }
                    self.focus_lane(&instance.id);
                }
            }
            if self.automation.is_none()
                && let Some(lane) = project.curves.instances.iter().find(|i| i.id == self.focus)
            {
                ui.separator();
                let editing = format!(
                    "{} · {} → {} · {}",
                    t("Editing source"),
                    lane.source,
                    lane.target,
                    lane.id
                );
                ui.add(Label::new(&editing).truncate())
                    .on_hover_text(&editing);
                if let Some((owner, key)) = Parameter::resolve(project, &lane.target) {
                    reading(ui, project, owner, key, status.beat, zh);
                }
            }
        });
    }
}

fn selected_track<'a>(project: &'a Project, status: &Status) -> Option<&'a Track> {
    let id = status.track.as_deref()?;
    project.tracks.iter().find(|track| track.id == id)
}

fn shared_at(project: &Project, address: &str, beat: f64, zh: bool) -> Option<String> {
    let (i, source) = project.curves.active(address, beat)?;
    Some(format!(
        "{} {} · {} [{:.3}–{:.3}]",
        tr(zh, "Shared curve"),
        source.id,
        i.id,
        i.start,
        i.start + i.length
    ))
}

fn reading(
    ui: &mut Ui,
    project: &Project,
    track: &Track,
    key: Parameter,
    beat: f64,
    zh: bool,
) -> f64 {
    let address = key.address(&track.id);
    let value = key.at_project(project, track, beat).as_f64().unwrap();
    let source = shared_at(project, &address, beat, zh).unwrap_or_else(|| {
        if key.point_at(track, beat).is_some() {
            tr(zh, "Track points")
        } else {
            tr(zh, "Base value")
        }
    });
    let unit = if key == Parameter::Gain { " dB" } else { "" };
    let label = format!(
        "{} {beat:.3} → {value:.3}{unit} · {source}",
        tr(zh, "Effective at beat")
    );
    ui.label(label).on_hover_text(address);
    value
}

pub(super) struct TrackPoints {
    key: Parameter,
    lane: Option<Id>,
    write: bool,
    take: Option<Gesture>,
    touched: bool,
}

impl TrackPoints {
    fn new(key: Parameter) -> Self {
        Self {
            key,
            lane: None,
            write: false,
            take: None,
            touched: false,
        }
    }

    pub(super) fn initial(project: &Project, status: &Status) -> Option<Self> {
        Some(Self::new(
            selected_track(project, status)?
                .automation
                .first()?
                .parameter,
        ))
    }

    pub(super) fn cancel(&mut self) {
        self.take = None;
    }

    pub(super) fn finish_frame(&mut self) {
        if !std::mem::take(&mut self.touched) {
            self.cancel();
        }
    }
}

#[derive(Default)]
struct Gesture(Vec<(f64, f64)>);

impl Gesture {
    fn sample(&mut self, beat: f64, value: f64) {
        if let Some(index) = self.0.iter().position(|p| BeatRange::same_beat(p.0, beat)) {
            self.0.remove(index);
        }

        // Thin long drags before reaching the transaction staging limit.
        if self.0.len() == 64 {
            self.0 = self.0.iter().step_by(2).copied().collect();
        }
        self.0.push((beat, value));
    }

    fn finish(self, revision: u64, address: &str) -> Option<Value> {
        if self.0.is_empty() {
            return None;
        }
        let edits = self
            .0
            .into_iter()
            .map(|(beat, value)| {
                json!({
                    "op":"set_parameter","address":address,"record_at":beat,"value":value
                })
            })
            .collect::<Vec<_>>();
        Some(json!({"op":"transaction","revision":revision,"edits":edits}))
    }
}

impl TrackPoints {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        desktop: &Desktop,
        extensions: &Extensions,
        view: Option<&Value>,
        zh: bool,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        let track = selected_track(project, status);
        let t = |key: &str| tr(zh, key);
        let mut request = None;
        let theme = desktop.theme.for_panel(Panel::Curves);
        let beat = status.beat;
        let scroll = ScrollArea::vertical()
            .id_salt("track-points")
            .auto_shrink([false, false]);
        scroll.show_viewport(ui, |ui, viewport| {
            ui.horizontal_wrapped(|ui| {
                let label = |track: &Track| format!("{} · {}", track.name, track.id);
                ComboBox::from_id_salt("track")
                    .selected_text(track.map_or_else(|| t("Select a track"), label))
                    .show_ui(ui, |ui| {
                        for tr in &project.tracks {
                            let current = track.is_some_and(|track| tr.id == track.id);
                            if ui.selectable_label(current, label(tr)).clicked() && !current {
                                request = Some(json!({"op":"select","track":tr.id}));
                            }
                        }
                    });
                ui.selectable_value(&mut self.key, Parameter::Gain, t("Gain (dB)"));
                ui.selectable_value(&mut self.key, Parameter::Pan, t("Pan"));
            });
            let Some(track) = track else {
                self.lane = None;
                return;
            };
            let key = self.key;
            let address = key.address(&track.id);
            let lane = ui.id().with((ui.ctx().viewport_id(), &project.id, &address));
            if self.lane.replace(lane) != Some(lane) {
                self.cancel();
                self.write = false;
            }
            let points = key.points(track);
            let occupied = points.iter().any(|p| BeatRange::same_beat(p.beat, beat));
            let mut at_playhead = false;
            let value = ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.write, false, t("Read"));
                ui.selectable_value(&mut self.write, true, t("Write"));
                at_playhead = ui
                    .add_enabled(!occupied, Button::new(t("Add point at playhead")))
                    .clicked();
                reading(ui, project, track, key, beat, zh)
            }).inner;
            if project.curves.instances.iter().any(|i| i.target == address) {
                let message = "Shared curves override shaded beats. Edits and Write affect only track points.";
                ui.colored_label(theme.warning, t(message));
            }
            let mut selected = ui.data(|d| d.get_temp::<String>(lane)).unwrap_or_default();
            if !points.iter().any(|p| p.id == selected) {
                selected = points.first().map_or_else(String::new, |p| p.id.clone());
            }
            let row = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
            let reserved = if points.is_empty() { 0. } else { 3. * row };
            let remaining = viewport.height() - (ui.cursor().top() - ui.max_rect().top());
            let fader = if self.write { row } else { 0. };
            let height = (remaining - reserved - fader - 10.).max(76.);
            let add = ui.push_id((lane, doc.revision), |ui| {
                if self.write {
                    self.touched = true;
                    if let Some(cmd) = record(
                        ui, &mut self.take, doc.revision, &address, key, beat, value,
                    ) {
                        request = Some(cmd);
                    }
                }
                let hint = || view.map(|view| {
                    mouse::local_hint(desktop, extensions, view, mouse::Target::Automation)
                }).unwrap_or_default();
                chart(
                    ui, project, track, key, beat, &mut selected, desktop, height, zh, hint,
                )
            }).inner;
            if let Some((beat, value)) = add.or_else(|| at_playhead.then_some((beat, value))) {
                request = Some(json!({
                    "op":"edit_automation","revision":doc.revision,"address":address,
                    "action":"add","beat":beat,"value":value
                }));
            }
            if let Some(edit) = point_editor(ui, doc, lane, &address, points, selected, zh) {
                request = Some(edit);
            }
        });
        request.filter(|_| ui.is_enabled())
    }
}

fn record(
    ui: &mut Ui,
    pending: &mut Option<Gesture>,
    revision: u64,
    address: &str,
    key: Parameter,
    beat: f64,
    value: f64,
) -> Option<Value> {
    let mut take = pending.take();
    let mut next = take
        .as_ref()
        .and_then(|g| g.0.last())
        .map_or(value, |p| p.1);
    ui.spacing_mut().slider_width = (ui.available_width() - 58.).max(42.);
    let slider = ui.add(
        Slider::new(&mut next, key.range()?)
            .max_decimals(2)
            .update_while_editing(false),
    );
    if !ui.is_enabled() || ui.input(pointer_cancelled) {
        return None;
    }
    // Only the original press can arm a drag. A revision change, cancellation
    // or target switch while held must not start a new take on the next frame.
    if slider.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
        take = Some(Gesture::default());
    }
    if slider.changed() {
        if let Some(take) = &mut take {
            take.sample(beat, next);
        } else if !slider.drag_stopped()
            && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released())
        {
            let mut entry = Gesture::default();
            entry.sample(beat, next);
            return entry.finish(revision, address);
        }
    }
    if slider.dragged() || slider.is_pointer_button_down_on() {
        *pending = take;
        return None;
    }
    if slider.drag_stopped() || ui.input(|i| i.pointer.primary_released()) {
        return take?.finish(revision, address);
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn chart(
    ui: &mut Ui,
    project: &Project,
    track: &Track,
    key: Parameter,
    beat: f64,
    selected: &mut String,
    desktop: &Desktop,
    height: f32,
    zh: bool,
    hint: impl FnOnce() -> String,
) -> Option<(f64, f64)> {
    use crate::beat_grid::{Meter, Tick};
    let range = key.range()?;
    let points = key.points(track);
    let address = key.address(&track.id);
    let theme = desktop.theme.for_panel(Panel::Curves);
    let settings = &desktop.curves;
    let (bounds, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let rect = bounds.shrink(settings.radius + 3.);
    if !rect.is_positive() {
        return None;
    }
    let plot = super::canvas::Plot {
        rect,
        visible: BeatRange {
            start: 0.,
            end: project.beats(),
        },
    };
    let painter = ui.painter_at(bounds);
    painter.rect_filled(bounds, theme.radius, theme.bg);
    let xy = |b: f64, v: f64| plot.pos(b, (v - range.start()) / (range.end() - range.start()));
    let sample = |pos| {
        let p = plot.sample(pos);
        (
            p.beat,
            range.start() + (range.end() - range.start()) * p.value,
        )
    };
    for i in project
        .curves
        .instances
        .iter()
        .filter(|i| i.target == address)
    {
        painter.rect_filled(
            Rect::from_x_y_ranges(plot.x(i.start)..=plot.x(i.start + i.length), rect.y_range()),
            0,
            theme.warning.gamma_multiply(0.16),
        );
    }
    let mut next_label = rect.left();
    Meter::Project(project).ticks(
        plot.visible,
        rect.width(),
        desktop.grid,
        &theme.canvas,
        |b, tick| {
            let x = plot.x(b);
            painter.vline(x, rect.y_range(), theme.grid_line(tick.alpha()));
            if x >= next_label && matches!(tick, Tick::Bar(_)) {
                let label = painter.text(
                    pos2(x + 3., rect.top()),
                    Align2::LEFT_TOP,
                    format!("{}", (b * 1000.).round() / 1000.),
                    FontId::proportional(10.),
                    theme.muted,
                );
                next_label = label.right() + 5.;
            }
        },
    );
    let stroke = Stroke::new(settings.width, settings.tint.unwrap_or(theme.accent));
    let mut previous = xy(0., key.value(track).as_f64()?);
    let mut curve = Curve::Hold;
    for point in points {
        let next = xy(point.beat, point.value);
        if curve == Curve::Hold {
            let corner = pos2(next.x, previous.y);
            painter.line_segment([previous, corner], stroke);
            previous = corner;
        }
        painter.line_segment([previous, next], stroke);
        previous = next;
        curve = point.curve;
    }
    painter.line_segment([previous, pos2(rect.right(), previous.y)], stroke);
    painter.vline(plot.x(beat), rect.y_range(), (1., theme.warning));
    let hit = response.interact_pointer_pos().and_then(|pos| {
        points
            .iter()
            .min_by_key(|p| xy(p.beat, p.value).distance_sq(pos) as u32)
            .filter(|p| xy(p.beat, p.value).distance(pos) <= settings.radius + 3.)
    });
    if response.clicked()
        && let Some(point) = hit
    {
        *selected = point.id.clone();
    }
    for point in points {
        let active = point.id == *selected;
        painter.circle_filled(
            xy(point.beat, point.value),
            settings.radius + if active { 1.5 } else { 0. },
            if active { theme.text } else { stroke.color },
        );
    }
    if let Some(pos) = response.hover_pos().filter(|p| rect.contains(*p)) {
        let (at, value) = sample(pos);
        let mut text = format!("{} {at:.3} → {value:.3}", tr(zh, "Beat"));
        if let Some(source) = shared_at(project, &address, at, zh) {
            text.push('\n');
            text.push_str(&source);
        }
        if !points.iter().any(|p| {
            BeatRange::same_beat(p.beat, at)
                || xy(p.beat, p.value).distance(pos) <= settings.radius + 3.
        }) {
            let binding = hint();
            if !binding.is_empty() {
                text.push_str(&format!("\n{}   {binding}", tr(zh, "Add automation point")));
            }
        }
        response.clone().on_hover_text(text);
    }
    let pos = response.interact_pointer_pos()?;
    if hit.is_some() || !rect.contains(pos) {
        return None;
    }
    let (at, value) = sample(pos);
    (!points.iter().any(|p| BeatRange::same_beat(p.beat, at))
        && mouse::hit(
            &response,
            mouse::Target::Automation,
            &address,
            json!({"track":track.id,"address":address,"beat":at,"value":value}),
        ))
    .then_some((at, value))
}

fn point_editor(
    ui: &mut Ui,
    doc: &Document,
    lane: Id,
    address: &str,
    points: &[velto_protocol::parameters::Point],
    mut selected: String,
    zh: bool,
) -> Option<Value> {
    let t = |key: &str| tr(zh, key);
    let end = doc.project.as_ref()?.beats();
    let key = points.first()?.parameter;
    let range = key.range()?;
    let mut request = None;
    let label = |p: &velto_protocol::parameters::Point| format!("{:.3} → {:.2}", p.beat, p.value);
    let current = points.iter().find(|p| p.id == selected).unwrap();
    ComboBox::from_id_salt("point")
        .selected_text(label(current))
        .show_ui(ui, |ui| {
            for p in points {
                ui.selectable_value(&mut selected, p.id.clone(), label(p))
                    .on_hover_text(&p.id);
            }
        });
    ui.data_mut(|d| d.insert_temp(lane, selected.clone()));
    let point = points.iter().find(|p| p.id == selected).unwrap();
    let mut edit = json!({"op":"edit_automation","revision":doc.revision,"address":address,"action":"update","point_id":point.id});
    ui.push_id((lane, &point.id, doc.revision), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Beat"));
            if let Some(v) = number(ui, point.beat, 0.0..=end, 0.05, 4, "") {
                edit["beat"] = json!(v);
            }
            ui.label(t("Value"));
            if let Some(v) = number(
                ui,
                point.value,
                range,
                if key == Parameter::Pan { 0.01 } else { 0.2 },
                3,
                "",
            ) {
                edit["value"] = json!(v);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (curve, name) in [(Curve::Linear, "Linear"), (Curve::Hold, "Hold value")] {
                if ui.selectable_label(point.curve == curve, t(name)).clicked()
                    && point.curve != curve
                {
                    edit["curve"] = json!(curve);
                }
            }
            if ui.small_button(t("Delete point")).clicked() {
                edit["action"] = json!("delete");
            }
        });
    });
    if edit["action"] == "delete"
        || ["beat", "value", "curve"]
            .iter()
            .any(|k| edit.get(k).is_some())
    {
        request = Some(edit);
    }

    request
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_fader_commits_observed_beats_only_on_release() {
        let ctx = Context::default();
        let start = pos2(50., 12.);
        let end = pos2(190., 12.);
        let pointer = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        let mut pending = None;
        let mut frame = |beat, events| {
            let mut command = None;
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(300., 100.))),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    command = record(
                        ui,
                        &mut pending,
                        42,
                        "track:keys:pan",
                        Parameter::Pan,
                        beat,
                        0.,
                    );
                },
            );
            output.textures_delta.clear();
            command
        };
        assert!(frame(0., vec![]).is_none());
        assert!(frame(1., pointer(start, true)).is_none());
        assert!(frame(1.5, vec![Event::PointerMoved(pos2(90., 12.))]).is_none());
        assert!(frame(2.5, vec![Event::PointerMoved(end)]).is_none());
        let command = frame(2.5, pointer(end, false)).unwrap();
        let edits = command["edits"].as_array().unwrap();
        assert!(edits.iter().any(|v| v["record_at"] == 1.5));
        assert!(edits.iter().any(|v| v["record_at"] == 2.5));
        assert!(frame(3., vec![]).is_none());
    }

    #[test]
    fn record_coalesces_stationary_samples_and_bounds_each_undo_step() {
        let mut take = Gesture::default();
        for beat in 0..=128 {
            take.sample(beat as f64, 0.);
        }
        take.sample(128., 0.75);
        let request = take.finish(42, "track:keys:pan").unwrap();
        assert_eq!(request["op"], "transaction");
        assert_eq!(request["revision"], 42);
        let edits = request["edits"].as_array().unwrap();
        assert!(edits.len() <= 64);
        assert_eq!(edits[0]["record_at"], 0.);
        assert_eq!(
            edits.last().unwrap(),
            &json!({
                "op":"set_parameter","address":"track:keys:pan","record_at":128.,"value":0.75
            })
        );
        assert_eq!(edits.iter().filter(|e| e["record_at"] == 128.).count(), 1);
    }
}

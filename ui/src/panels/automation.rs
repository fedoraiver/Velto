//! The automation fader captures control changes at observed project beats.
//! State is window-local. Only a completed gesture becomes an engine request.
use crate::{tr, widgets::number};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{
    BeatRange, Document, Track,
    parameters::{Curve, Parameter},
};

#[derive(Clone, Default)]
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

pub(super) fn inspector(
    ui: &mut Ui,
    id: Id,
    doc: &Document,
    track: &Track,
    beat: f64,
    zh: bool,
) -> Option<Value> {
    let mut request = None;
    let t = |key: &str| tr(zh, key);
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if ui.toggle_value(&mut open, t("Automation")).changed() {
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if !open {
        return None;
    }
    ui.scope(|ui| {
        if doc.error.is_some() {
            ui.disable();
        }
        let mut key = ui
            .data(|d| d.get_temp::<Parameter>(id))
            .unwrap_or(Parameter::Gain);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut key, Parameter::Gain, t("Gain (dB)"));
            ui.selectable_value(&mut key, Parameter::Pan, t("Pan"));
        });
        ui.data_mut(|d| d.insert_temp(id, key));
        let address = key.address(&track.id);
        let lane = id.with(key);
        let points = key.points(track);
        let project = doc.project.as_ref().unwrap();
        let end = project.beats();
        let value = key.at_project(project, track, beat).as_f64().unwrap();
        let mut selected = ui.data(|d| d.get_temp::<String>(lane)).unwrap_or_default();
        let mut write = ui.data(|d| d.get_temp::<bool>(lane)).unwrap_or(false);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut write, false, t("Read"));
            ui.selectable_value(&mut write, true, t("Write"));
            ui.monospace(format!("{beat:.2} → {value:.2}"))
                .on_hover_text(&address);
        });
        ui.data_mut(|d| d.insert_temp(lane, write));
        let add = chart(ui, track, key, end, beat, &mut selected);
        if write {
            request = record(ui, lane, doc.revision, &address, key, beat, value);
        }
        let occupied = points.iter().any(|p| BeatRange::same_beat(p.beat, beat));
        let at_playhead = ui
            .add_enabled(!occupied, Button::new(t("Add point at playhead")))
            .clicked();
        if let Some((beat, value)) = add.or_else(|| at_playhead.then_some((beat, value))) {
            request = Some(json!({
                "op":"edit_automation","revision":doc.revision,"address":address,
                "action":"add","beat":beat,"value":value
            }));
        }
        if let Some(edit) = point_editor(ui, doc, lane, &address, points, selected, zh) {
            request = Some(edit);
        }
        ui.weak(t("Playback and audio export follow automation. Shared curves take priority over the points shown here."));
    });
    request
}

fn record(
    ui: &mut Ui,
    lane: Id,
    revision: u64,
    address: &str,
    key: Parameter,
    beat: f64,
    value: f64,
) -> Option<Value> {
    let gesture_id = lane.with(revision);
    let mut take = ui
        .data_mut(|d| d.remove_temp::<Gesture>(gesture_id))
        .unwrap_or_default();
    let mut next = take.0.last().map_or(value, |p| p.1);
    ui.spacing_mut().slider_width = (ui.available_width() - 58.).max(42.);
    let slider = ui.add(
        Slider::new(&mut next, key.range()?)
            .max_decimals(2)
            .update_while_editing(false),
    );
    if !ui.is_enabled() || ui.input(|i| i.key_pressed(Key::Escape)) {
        return None;
    }
    if slider.changed() {
        take.sample(beat, next);
    }
    if slider.dragged() || slider.is_pointer_button_down_on() {
        ui.data_mut(|d| d.insert_temp(gesture_id, take));
        return None;
    }
    if slider.changed() || slider.drag_stopped() || ui.input(|i| i.pointer.any_released()) {
        return take.finish(revision, address);
    }
    None
}

fn chart(
    ui: &mut Ui,
    track: &Track,
    key: Parameter,
    end: f64,
    beat: f64,
    selected: &mut String,
) -> Option<(f64, f64)> {
    let range = key.range().unwrap();
    let points = key.points(track);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 62.), Sense::click());
    let rect = rect.shrink(3.);
    let painter = ui.painter_at(rect.expand(3.));
    painter.rect_filled(rect, 3., ui.visuals().extreme_bg_color);
    let xy = |b: f64, v: f64| {
        pos2(
            lerp(rect.x_range(), (b / end) as f32),
            lerp(
                rect.bottom()..=rect.top(),
                ((v - range.start()) / (range.end() - range.start())) as f32,
            ),
        )
    };
    let stroke = Stroke::new(1.5, ui.visuals().selection.stroke.color);
    let mut previous = xy(0., key.value(track).as_f64().unwrap());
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
    painter.vline(
        xy(beat, 0.).x,
        rect.y_range(),
        (1., ui.visuals().weak_text_color()),
    );
    if response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
        && let Some(point) = points
            .iter()
            .min_by_key(|p| xy(p.beat, p.value).distance_sq(pos) as u32)
    {
        *selected = point.id.clone();
    }
    if !points.iter().any(|p| p.id == *selected) {
        *selected = points.first().map_or_else(String::new, |p| p.id.clone());
    }
    for point in points {
        let active = point.id == *selected;
        painter.circle_filled(
            xy(point.beat, point.value),
            if active { 3.5 } else { 2. },
            if active {
                ui.visuals().text_color()
            } else {
                stroke.color
            },
        );
    }
    let pos = response
        .interact_pointer_pos()
        .filter(|_| response.clicked())?;
    if !rect.is_positive()
        || !rect.contains(pos)
        || points
            .iter()
            .any(|p| xy(p.beat, p.value).distance(pos) <= 4.)
    {
        return None;
    }
    let at = end * f64::from((pos.x - rect.left()) / rect.width());
    let value = range.start()
        + (range.end() - range.start()) * f64::from((rect.bottom() - pos.y) / rect.height());
    let address = key.address(&track.id);
    (!points.iter().any(|p| BeatRange::same_beat(p.beat, at))
        && crate::mouse::hit(
            &response,
            crate::mouse::Target::Automation,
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
        let frame = |beat, events| {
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
                        Id::new("test"),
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

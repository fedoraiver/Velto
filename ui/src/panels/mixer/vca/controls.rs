use super::{Mixer, Vca, display_db};
use crate::{mouse, music_controls::Number, theme::TrackSwitch, tr, widgets};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{
    BeatRange,
    parameters::Curve,
    vca::{MAX_DB, MIN_DB},
};

#[derive(Clone, Copy)]
struct Drag {
    frame: u64,
    value: f64,
}

// Arm only on the initial press. Switching groups, receiving another
// revision or closing the window must discard a captured drag.
pub(super) fn fader(ui: &mut Ui, base: f64) -> (f64, Option<f64>) {
    let id = ui.id().with("vca-fader");
    let frame = ui.ctx().cumulative_frame_nr();
    let mut drag = ui
        .data_mut(|d| {
            let active = d.get_temp::<Drag>(id);
            d.remove::<Drag>(id);
            active
        })
        .filter(|d| frame <= d.frame + 1);
    let mut value = drag.map_or(base, |d| d.value);
    ui.spacing_mut().slider_width = 122.;
    let response = ui.add(
        Slider::new(&mut value, MIN_DB..=MAX_DB)
            .vertical()
            .show_value(false)
            .max_decimals(2),
    );
    if !ui.is_enabled() || ui.input(widgets::pointer_cancelled) {
        return (base, None);
    }
    if mouse::dispatch(&response, mouse::Target::Parameter) {
        return (0., (base != 0.).then_some(0.));
    }
    if response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
        drag = Some(Drag { frame, value });
    }
    if drag.is_some() {
        if response.drag_stopped() || ui.input(|i| i.pointer.primary_released()) {
            return (value, (value != base).then_some(value));
        }
        if response.is_pointer_button_down_on() || response.dragged() {
            ui.data_mut(|d| d.insert_temp(id, Drag { frame, value }));
            return (value, None);
        }
    }
    if response.changed() && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
        return (value, Some(value));
    }
    (base, None)
}

pub(super) fn strip(ui: &mut Ui, mixer: &Mixer<'_>, v: &Vca) -> (Option<f64>, Option<Value>) {
    let zh = mixer.controls.zh;
    let doc = mixer.doc;
    let gain = Number::Track(v.gain_address());
    let base = gain.display(ui.ctx(), doc, v.gain_db);
    let mut request = None;
    let beat = mixer.status.playing.then_some(mixer.status.beat);
    let automated = beat.and_then(|b| v.automated_db(b));
    let mut offset = v.offset_db(beat);
    ui.horizontal(|ui| {
        let (preview, released) = fader(ui, base);
        if !v.paused && !v.mute && automated.is_none() {
            offset = Some(preview);
        }
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(zh, "VCA base"));
                let typed = widgets::number(
                    ui,
                    preview,
                    MIN_DB..=MAX_DB,
                    0.2 * f64::from(mixer.controls.sensitivity),
                    2,
                    " dB",
                );
                if let Some(value) = typed.or(released) {
                    request = Some(gain.write(ui.ctx(), doc, value));
                }
            });
            ui.horizontal_wrapped(|ui| {
                let mute = ui
                    .button("M")
                    .on_hover_text(tr(zh, "Mute VCA post-fader output"));
                if v.mute {
                    TrackSwitch::Mute.paint_on(mixer.controls.theme, ui, &mute);
                }
                if mute.clicked() {
                    request = Some(json!({"op":"set_parameter","revision":doc.revision,
                        "address":format!("vca:{}:mute", v.id),"value":!v.mute}));
                }
                let label = if v.paused { "Resume VCA" } else { "Pause VCA" };
                if ui.selectable_label(v.paused, tr(zh, label)).clicked() {
                    request = Some(json!({"op":"set_parameter","revision":doc.revision,
                        "address":format!("vca:{}:paused", v.id),"value":!v.paused}));
                }
            });
            let label = if automated.is_some() && !v.paused && !v.mute {
                "Automated offset"
            } else {
                "Effective offset"
            };
            ui.strong(format!("{}  {} dB", tr(zh, label), display_db(offset)));
            ui.weak(tr(zh, "Pre-fader sends and track settings stay unchanged."));
        });
    });
    (offset, request)
}

pub(super) fn automation(
    ui: &mut Ui,
    mixer: &Mixer<'_>,
    v: &Vca,
    selected: &mut String,
) -> Option<Value> {
    let zh = mixer.controls.zh;
    let revision = mixer.doc.revision;
    let beat = mixer.status.beat;
    let points = &v.automation;
    let address = v.gain_address();
    let mut request = None;
    let title = format!("{} · {}", tr(zh, "Automation"), points.len());
    CollapsingHeader::new(title)
        .id_salt("gain-points")
        .show(ui, |ui| {
            ui.weak(tr(
                zh,
                "Points replace the VCA base during playback. The last value holds.",
            ));
            let here = points.iter().find(|p| BeatRange::same_beat(p.beat, beat));
            if ui
                .add_enabled(
                    here.is_none() && (0.0..=mixer.project.beats()).contains(&beat),
                    Button::new(tr(zh, "Add point at playhead")),
                )
                .clicked()
            {
                let value = v.automated_db(beat).unwrap_or(v.gain_db);
                request = Some(json!({"op":"edit_automation","action":"add",
                    "revision":revision,"address":address,"beat":beat,"value":value}));
            }
            if points.is_empty() {
                return;
            }
            if !points.iter().any(|p| p.id == *selected) {
                *selected = here.unwrap_or(&points[0]).id.clone();
            }
            widgets::dropdown(
                ui,
                ComboBox::from_id_salt("point").selected_text(selected.as_str()),
                |ui| {
                    let height = ui.spacing().interact_size.y;
                    ScrollArea::vertical().max_height(180.).show_rows(
                        ui,
                        height,
                        points.len(),
                        |ui, range| {
                            for p in &points[range] {
                                let title = format!("{} · {} · {:+.2} dB", p.id, p.beat, p.value);
                                ui.selectable_value(selected, p.id.clone(), title);
                            }
                        },
                    );
                },
            );
            let Some(point) = points.iter().find(|p| p.id == *selected) else {
                return;
            };
            ui.push_id(&point.id, |ui| {
                let update = |key: &str, value: Value| {
                    json!({"op":"edit_automation","action":"update","revision":revision,
                        "address":address,"point_id":point.id,(key):value})
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr(zh, "Beat"));
                    let range = 0.0..=mixer.project.beats();
                    if let Some(next) = widgets::number(ui, point.beat, range, 0.01, 4, "") {
                        request = Some(update("beat", json!(next)));
                    }
                    let gain = widgets::number(ui, point.value, MIN_DB..=MAX_DB, 0.2, 2, " dB");
                    if let Some(next) = gain {
                        request = Some(update("value", json!(next)));
                    }
                    for (curve, label) in [(Curve::Linear, "Linear"), (Curve::Hold, "Hold value")] {
                        if ui
                            .selectable_label(curve == point.curve, tr(zh, label))
                            .clicked()
                            && curve != point.curve
                        {
                            request = Some(update("curve", json!(curve)));
                        }
                    }
                    if ui.button(tr(zh, "Delete")).clicked() {
                        request = Some(json!({"op":"edit_automation","action":"delete",
                            "revision":revision,"address":address,"point_id":point.id}));
                    }
                });
            });
        });
    request
}

//! Track inspector. Each completed gesture replaces one ordered chain at the
//! displayed revision. The example is local and never opens an input port.
use crate::{
    preview,
    theme::Transition,
    tr,
    widgets::{dropdown, number},
};
use egui::{Button, ComboBox, Id, Ui, emath::TSTransform, vec2};
use serde_json::{Value, json};
use velto_protocol::{
    Document, Track,
    midi_chain::{self, CONTROLLERS, MAX_PROCESSORS, Operation, Processor},
};

#[cfg(test)]
mod tests;

fn label(operation: Operation) -> &'static str {
    match operation {
        Operation::Transpose { .. } => "Transpose",
        Operation::Velocity { .. } => "Velocity",
        Operation::ScaleCc { .. } => "Scale CC",
    }
}

fn parameters(ui: &mut Ui, op: &mut Operation, zh: bool, sensitivity: f32) {
    let speed = f64::from(sensitivity) * 0.25;
    let signed = |ui: &mut Ui, field: &mut i16, key: &str| {
        ui.label(tr(zh, key));
        if let Some(v) = number(ui, f64::from(*field), -127.0..=127., speed, 0, "") {
            *field = v.round() as i16;
        }
    };
    let scale = |ui: &mut Ui, percent: &mut u16| {
        if let Some(v) = number(ui, f64::from(*percent), 0.0..=200., speed, 0, "%") {
            *percent = v.round() as u16;
        }
    };
    ui.horizontal_wrapped(|ui| match op {
        Operation::Transpose { semitones } => signed(ui, semitones, "Semitones"),
        Operation::Velocity { percent, offset } => {
            scale(ui, percent);
            signed(ui, offset, "Offset");
        }
        Operation::ScaleCc {
            controller,
            percent,
        } => {
            dropdown(
                ui,
                ComboBox::from_id_salt("cc")
                    .width(70.)
                    .selected_text(format!("CC {controller}")),
                |ui| {
                    for cc in CONTROLLERS {
                        ui.selectable_value(controller, cc, format!("CC {cc}"));
                    }
                },
            )
            .on_hover_text(tr(
                zh,
                "Scale modulation, volume or expression for the built-in instrument.",
            ));
            scale(ui, percent);
        }
    });
}

#[derive(Clone, Copy)]
struct Motion {
    from: f32,
    target: f32,
    shown: f32,
    start: f64,
}

// Track the row's offset inside the list so scrolling does not trigger motion.
fn shift(ui: &Ui, id: Id, target: f32) -> TSTransform {
    let now = ui.input(|i| i.time);
    let mut motion = ui.data(|d| d.get_temp::<Motion>(id)).unwrap_or(Motion {
        from: target,
        target,
        shown: target,
        start: now,
    });
    if motion.target != target {
        motion.from = motion.shown;
        motion.target = target;
        motion.start = now;
    }
    let progress = Transition::Reorder.progress(now - motion.start);
    motion.shown = if ui.style().animation_time > 0. && progress < 1. && motion.from != target {
        ui.ctx().request_repaint();
        motion.from + (target - motion.from) * progress
    } else {
        motion.from = target;
        target
    };
    ui.data_mut(|d| d.insert_temp(id, motion));
    TSTransform::from_translation(vec2(0., motion.shown - target))
}

fn example(ui: &mut Ui, chain: &[Processor], zh: bool) {
    let (pitch, velocity) = midi_chain::note(chain, 60, 96);
    ui.weak(tr(zh, "Example · input → instrument"));
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{} 60 → {pitch}", tr(zh, "Pitch")));
        ui.label(format!("{} 96 → {velocity}", tr(zh, "Velocity")));
    });
    for (cc, value) in [(1, 32), (7, 110), (11, 100)] {
        if chain.iter().any(
            |p| matches!(p.operation, Operation::ScaleCc { controller, .. } if controller == cc),
        ) {
            let result = midi_chain::cc(chain, cc, value);
            ui.label(format!("CC {cc}   {value} → {result}"));
        }
    }
}

pub(crate) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    zh: bool,
    sensitivity: f32,
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let key = Id::new(("midi-chain", &project.id, &track.id, ui.ctx().viewport_id()));
    let t = |s| tr(zh, s);
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    ui.horizontal_wrapped(|ui| {
        if ui.toggle_value(&mut open, t("MIDI chain")).changed() {
            ui.data_mut(|d| d.insert_temp(key, open));
        }
        if !track.midi_chain.is_empty() {
            let count = track.midi_chain.iter().filter(|p| !p.bypassed).count();
            ui.weak(format!("{count}/{}", track.midi_chain.len()));
        }
    });
    if !open {
        return None;
    }
    let pending = key.with(doc.revision);
    let staged = preview::get::<Vec<Processor>>(ui.ctx(), pending);
    let enabled = doc.error.is_none() && staged.is_none();
    let mut chain = staged.unwrap_or_else(|| track.midi_chain.clone());
    ui.weak(t("Before the instrument, from top to bottom."))
        .on_hover_text(t("Changing the active chain releases held notes on this track. Recordings and MIDI output ports keep the original input."));
    ui.add_enabled_ui(enabled, |ui| {
        let top = ui.cursor().top();
        let mut swap = None;
        let mut remove = None;
        let len = chain.len();
        for (i, processor) in chain.iter_mut().enumerate() {
            let motion = shift(ui, key.with(&processor.id), ui.cursor().top() - top);
            let row = pending.with(&processor.id);
            ui.push_id(row, |ui| {
                // Only painting moves. All actions refer to the committed ID and order.
                ui.with_visual_transform(motion, |ui| {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("{} · {}", i + 1, t(label(processor.operation))))
                            .on_hover_text(&processor.id);
                        ui.checkbox(&mut processor.bypassed, t("Bypass"));
                    });
                    parameters(ui, &mut processor.operation, zh, sensitivity);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(i > 0, Button::new(t("Earlier")).small())
                            .clicked()
                        {
                            swap = Some((i, i - 1));
                        }
                        if ui
                            .add_enabled(i + 1 < len, Button::new(t("Later")).small())
                            .clicked()
                        {
                            swap = Some((i, i + 1));
                        }
                        if ui.small_button(t("Remove")).clicked() {
                            remove = Some(i);
                        }
                    });
                });
            });
        }
        if let Some((a, b)) = swap {
            chain.swap(a, b);
        } else if let Some(i) = remove {
            chain.remove(i);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(chain.len() < MAX_PROCESSORS, |ui| {
                ui.menu_button(t("Add MIDI processor"), |ui| {
                    for operation in [
                        Operation::Transpose { semitones: 12 },
                        Operation::Velocity {
                            percent: 75,
                            offset: 0,
                        },
                        Operation::ScaleCc {
                            controller: 11,
                            percent: 50,
                        },
                    ] {
                        if ui.button(t(label(operation))).clicked() {
                            let id = (1..)
                                .map(|n| format!("midi_{}_{n}", doc.revision))
                                .find(|id| !chain.iter().any(|p| p.id == *id))
                                .unwrap();
                            chain.push(Processor {
                                id,
                                bypassed: false,
                                operation,
                            });
                            ui.close();
                        }
                    }
                });
            });
            if ui
                .add_enabled(!chain.is_empty(), Button::new(t("Clear")).small())
                .clicked()
            {
                chain.clear();
            }
        });
    });
    if !chain.is_empty() {
        example(ui, &chain, zh);
    }
    if !enabled || chain == track.midi_chain {
        return None;
    }
    let request = json!({
        "op":"set_midi_chain", "track":track.id, "revision":doc.revision, "processors":chain
    });
    preview::stage(
        ui.ctx(),
        pending,
        &request,
        preview::Until::Document(doc.revision),
        chain,
    );
    Some(request)
}

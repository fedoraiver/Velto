//! Capture input on the egui clock before handing requests to the network thread.
use super::*;
use velto_protocol::TAP_TEMPO;

#[cfg(test)]
mod tests;

fn time_us(ctx: &Context) -> u64 {
    ctx.input(|i| (i.time * 1_000_000.).round() as u64)
}

fn press_id(ctx: &Context) -> Id {
    Id::new(("action_press", ctx.viewport_id()))
}

pub fn remember_press(ctx: &Context, view: &Value) {
    if ctx.input(|i| i.pointer.primary_pressed()) {
        let id = press_id(ctx);
        let press = (time_us(ctx), view.clone());
        ctx.data_mut(|d| d.insert_temp(id, press));
    }
}

pub fn stamp(ctx: &Context, view: &Value, cmd: &mut Value, keyboard: bool) {
    // A button can activate on release. Use its original press, even across frames.
    let pointer =
        !keyboard && ctx.input(|i| i.pointer.primary_pressed() || i.pointer.primary_released());
    let id = press_id(ctx);
    let (time, view) = pointer
        .then(|| ctx.data(|d| d.get_temp::<(u64, Value)>(id)))
        .flatten()
        .unwrap_or_else(|| (time_us(ctx), view.clone()));
    cmd["input"] = json!({"source":if pointer {"pointer"} else {"keyboard"}, "time_us":time});
    cmd["window"] = view["window"].clone();
    cmd["revision"] = view["revision"].clone();
    cmd["ui"] = view;
}

pub fn tap() -> Value {
    json!({"id":TAP_TEMPO,"arguments":{}})
}

#[derive(Default)]
pub struct Preview {
    latest: Option<(Instant, Value)>,
}

impl Preview {
    pub fn receive(&mut self, result: &Value) {
        if result["id"] == TAP_TEMPO {
            self.latest = (result["mode"] != "apply"
                && result["count"].as_u64().is_some_and(|n| n > 0))
            .then(|| (Instant::now(), result.clone()));
        }
    }

    pub fn press(button: Response, pending: &mut Option<Value>) {
        if !button.enabled() {
            return;
        }
        if (button.is_pointer_button_down_on() && button.ctx.input(|i| i.pointer.primary_pressed()))
            || (button.clicked()
                && button
                    .ctx
                    .input(|i| !i.pointer.primary_released() || i.pointer.primary_pressed()))
        {
            *pending = Some(tap());
        }
    }

    pub fn current(&self, revision: u64) -> Option<&Value> {
        let (at, preview) = self.latest.as_ref()?;
        (preview["revision"] == revision && at.elapsed().as_secs() < 30).then_some(preview)
    }

    pub fn confirmation(&self, ui: &mut Ui, zh: bool, revision: u64, pending: &mut Option<Value>) {
        self.show_confirmation(ui, zh, revision, pending, None);
    }

    pub fn show_confirmation(
        &self,
        ui: &mut Ui,
        zh: bool,
        revision: u64,
        pending: &mut Option<Value>,
        theme: Option<&theme::Theme>,
    ) {
        let Some(preview) = self.current(revision) else {
            return;
        };
        let bpm = preview["bpm"].as_f64();
        let estimate = bpm.map_or_else(|| tr(zh, "Tap again"), |v| format!("{v:.2} BPM"));
        let mut label = RichText::new(estimate).monospace();
        if let Some(theme) = theme {
            label = label
                .font(theme.font_id(theme::TextRole::Value))
                .color(theme.accent);
        }
        widgets::hint(
            ui.label(label),
            preview["window"].as_str().unwrap_or_default(),
        );
        let mut button = |label: &str, enabled| {
            let label = tr(zh, label);
            if let Some(theme) = theme {
                ui.add_enabled(enabled, widgets::Control::new(theme, &label))
                    .clicked()
            } else {
                ui.add_enabled(enabled, Button::new(label)).clicked()
            }
        };
        let apply = button("Apply", bpm.is_some());
        let reset = button("Restart tapping", true);
        if apply || reset {
            let arguments = if apply {
                json!({"mode":"apply","last_time_us":preview["last_time_us"]})
            } else {
                json!({"mode":"reset"})
            };
            *pending = Some(json!({"id":TAP_TEMPO,"window":preview["window"],
                "revision":revision,"arguments":arguments}));
        }
    }
}

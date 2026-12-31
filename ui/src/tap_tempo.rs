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
    open: bool,
    raise: bool,
    latest: Option<(Instant, Value)>,
    // The engine separates taps by logical window, including detached panels.
    active: HashMap<String, u64>,
    resets: Vec<String>,
}

impl Preview {
    pub fn open(&mut self) {
        self.open = true;
        self.raise = true;
    }

    pub fn track(&mut self, request: &Value) {
        if request["id"] != TAP_TEMPO {
            return;
        }
        let Some(window) = request["window"].as_str() else {
            return;
        };
        match request["arguments"]["mode"].as_str().unwrap_or("tap") {
            "tap" => {
                if let Some(time) = request["input"]["time_us"].as_u64() {
                    self.active.entry(window.to_owned()).or_insert(time);
                }
            }
            "reset" => {
                self.active.remove(window);
                self.latest.take_if(|(_, p)| p["window"] == window);
            }
            _ => {}
        }
    }

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.latest = None;
        self.resets.extend(self.active.drain().map(|(w, _)| w));
    }

    pub fn next_reset(&mut self, pending: Option<&Value>) -> Option<Value> {
        // Drain on idle frames. If the same window taps again sooner, send its
        // reset first and keep the already timestamped tap queued for next frame.
        let window = if let Some(cmd) = pending {
            if cmd["id"] != TAP_TEMPO {
                return None;
            }
            let window = cmd["window"].as_str()?;
            let index = self.resets.iter().position(|w| w == window)?;
            self.resets.swap_remove(index)
        } else {
            self.resets.pop()?
        };
        Some(json!({"id":TAP_TEMPO,"window":window,"arguments":{"mode":"reset"}}))
    }

    pub fn project_changed(&mut self, pending: &mut Option<Value>) {
        // Never send an old project's cleanup or confirmation to the new session.
        pending.take_if(|cmd| cmd["id"] == TAP_TEMPO);
        *self = Self::default();
    }

    pub fn receive(&mut self, result: &Value) {
        if result["id"] != TAP_TEMPO {
            return;
        }
        let Some(window) = result["window"].as_str() else {
            return;
        };
        // A reply from before close/reset can arrive after tapping starts again.
        let Some(first) = self.active.get(window) else {
            return;
        };
        if result["last_time_us"]
            .as_u64()
            .is_none_or(|time| time < *first)
        {
            return;
        }
        if result["mode"] == "apply" {
            self.active.remove(window);
        }
        self.latest = result["count"]
            .as_u64()
            .is_some_and(|n| n > 0)
            .then(|| (Instant::now(), result.clone()));
    }

    fn press(button: Response, pending: &mut Option<Value>) {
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

    fn latest(&self, revision: u64) -> Option<&Value> {
        let (at, preview) = self.latest.as_ref()?;
        (preview["revision"] == revision && at.elapsed().as_secs() < 30).then_some(preview)
    }

    pub fn confirmation(&self, ui: &mut Ui, zh: bool, revision: u64, pending: &mut Option<Value>) {
        let Some(preview) = self.latest(revision).filter(|p| p["mode"] != "apply") else {
            return;
        };
        let bpm = preview["bpm"].as_f64();
        let estimate = bpm.map_or_else(|| tr(zh, "Tap again"), |v| format!("{v:.2} BPM"));
        widgets::hint(
            ui.monospace(estimate),
            preview["window"].as_str().unwrap_or_default(),
        );
        let apply = ui
            .add_enabled(bpm.is_some(), Button::new(tr(zh, "Apply")))
            .clicked();
        let reset = ui.button(tr(zh, "Restart tapping")).clicked();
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

impl Studio {
    pub(super) fn tap_tempo_dialog(&mut self, ctx: &Context, doc: &Document) {
        if !self.tap.open {
            return;
        }
        let Some(project) = &doc.project else {
            return;
        };
        let zh = self.settings.zh;
        let view = self
            .views
            .iter()
            .find(|v| v["windowFocus"] == true)
            .unwrap_or(&Value::Null);
        let enabled = self.offline.is_none()
            && doc.error.is_none()
            && self.extensions.available(TAP_TEMPO, view);
        let mut open = true;
        let id = Id::new("tap_tempo");
        if std::mem::take(&mut self.tap.raise) {
            crate::floating::Target::TapTempo.activate(ctx);
            ctx.move_to_top(LayerId::new(Order::Middle, id));
        }
        crate::floating::Target::TapTempo.show(
            ctx,
            Window::new(tr(zh, "Tap tempo"))
                .id(id)
                .resizable(false)
                .default_pos(ctx.viewport_rect().center() - vec2(140., 90.))
                .default_width(280.),
            egui::Frame::window(&ctx.global_style()),
            &mut open,
            |ui| {
                ui.label(format!(
                    "{}   {:.2} BPM",
                    tr(zh, "Initial tempo"),
                    project.tempo
                ));
                ui.add_enabled_ui(enabled, |ui| {
                    let button = ui.add_sized(
                        [ui.available_width(), ui.spacing().interact_size.y * 2.5],
                        Button::new(RichText::new(tr(zh, "TAP")).heading().strong()),
                    );
                    let hint = self
                        .extensions
                        .hints
                        .tooltip(TAP_TEMPO, tr(zh, "Tap tempo"));
                    Preview::press(widgets::hint(button, hint), &mut self.extensions.pending);
                    match self.tap.latest(doc.revision) {
                        None => {
                            ui.weak(tr(zh, "Tap once per quarter note"));
                        }
                        Some(result) if result["mode"] == "apply" => {
                            ui.strong(tr(zh, "Tempo applied"));
                        }
                        Some(_) => {
                            ui.horizontal_wrapped(|ui| {
                                self.tap.confirmation(
                                    ui,
                                    zh,
                                    doc.revision,
                                    &mut self.extensions.pending,
                                );
                            });
                        }
                    }
                });
            },
        );
        if !open {
            self.tap.close();
        }
    }
}

use super::{Controls, Reading, Scale, ShapeKind, meter, tr};
use crate::cursor::{self, Kind};
use crate::theme::{Component, TextRole};
use egui::*;
use serde_json::Value;

impl Reading<'_> {
    pub(crate) fn number(&self, ui: &mut Ui, sensitivity: f64, suffix: &str) -> Option<f64> {
        crate::widgets::number(
            ui,
            self.value,
            self.range.clone(),
            self.speed * sensitivity,
            2,
            suffix,
        )
        .filter(|&n| ui.is_enabled() && self.changed(n))
    }

    fn exact(&self, value: f64) -> String {
        if self.scale == Scale::Tempo {
            value.to_string()
        } else {
            (value as f32).to_string()
        }
    }

    fn changed(&self, value: f64) -> bool {
        self.range.contains(&value)
            && if self.scale == Scale::Tempo {
                value != self.value
            } else {
                value as f32 != self.value as f32
            }
    }

    fn details(&self, label: &str, value: f64, zh: bool) -> String {
        let mut text = format!(
            "{label} · {} {}\n{} {}   ·   {} … {}",
            self.exact(value),
            self.scale.unit(),
            tr(zh, "Default value"),
            self.default,
            self.range.start(),
            self.range.end()
        );
        if let Some(n) = self.automation {
            text.push_str(&format!(
                "\n{} {n:.4} {}",
                tr(zh, "Automation at playhead"),
                self.scale.unit()
            ));
        }
        text
    }
}

#[derive(Clone, Copy, Default)]
struct Drag {
    origin: Pos2,
    base: f64,
    frame: u64,
}

#[derive(Clone, Default)]
struct Entry {
    text: String,
    focus: bool,
}

impl Controls<'_> {
    fn horizontal(&self, kind: ShapeKind) -> bool {
        match kind {
            ShapeKind::Horizontal => true,
            ShapeKind::Knob => self.options.horizontal_drag,
            ShapeKind::Vertical(_) => false,
        }
    }

    pub fn edit(
        &self,
        ui: &mut Ui,
        kind: ShapeKind,
        label: &str,
        reading: &Reading,
        size: Vec2,
    ) -> Option<f64> {
        let t = self.theme;
        let (bounds, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut pad = bounds;
        let mut button = bounds;
        let gap = t.padding.min(5.);
        if let ShapeKind::Vertical(peaks) = kind {
            button.min.y = button.bottom() - (t.font_id(TextRole::Value).size + 10.);
            pad.max.y = button.top() - gap;
            let mut bars = pad;
            bars.min.x = pad.center().x + t.fader * 0.5 + 3.;
            bars.max.x = bars.min.x + 12.;
            pad.max.x = bars.left() - 3.;
            pad.min.x = pad.right() - (t.fader + 16.);
            meter(ui, bars, peaks, self.options.hold, t, label, self.zh);
        } else {
            let width = if matches!(kind, ShapeKind::Knob) {
                size.y.min(size.x * 0.48)
            } else {
                (size.x - t.font_id(TextRole::Value).size * 5.2).max(size.x * 0.46)
            };
            pad.max.x = pad.left() + width;
            button.min.x = pad.right() + gap;
            let h = (t.font_id(TextRole::Value).size + 10.).min(button.height());
            button = Rect::from_center_size(button.center(), vec2(button.width(), h));
        }

        let id = ui.id().with(reading.binding);
        let r = ui.interact(pad, id, Sense::click_and_drag());
        let (preview, commit) = self.drag(ui, &r, kind, reading);
        let details = reading.details(label, preview, self.zh);
        r.widget_info(|| WidgetInfo::slider(r.enabled(), preview, &details));
        self.paint(ui, &r, kind, reading, preview);

        let shown = match reading.scale {
            Scale::Pan => format!("{preview:.3}"),
            Scale::Gain => format!("{preview:.2} dB"),
            Scale::Tempo => format!("{preview:.2}"),
        };
        let style = t.component(Component::Controls);
        let ink = ui.visuals().override_text_color.unwrap_or(style.text);
        let text = RichText::new(shown)
            .font(t.font_id(TextRole::Value))
            .color(ink);
        let mut child = crate::layout::child(
            ui,
            button,
            id.with("value"),
            Layout::centered_and_justified(Direction::LeftToRight),
        );
        child.spacing_mut().button_padding.x = 2.;
        let entry = child.add(Button::new(text).truncate());
        entry.widget_info(|| WidgetInfo::labeled(WidgetType::Button, entry.enabled(), &details));
        if let Some(address) = reading.automation_address {
            crate::last_automation::control_menu(&entry, address, self.zh);
        }
        let typed = self.editor(ui, &entry, &r, reading, &details);
        entry.on_hover_text(&details);
        // egui can retain drag capture after the parameter preview was cancelled.
        if !r.dragged() || ui.data(|d| d.get_temp::<Drag>(id).is_some()) {
            let cursor = if self.horizontal(kind) {
                Kind::Stretch
            } else {
                Kind::Velocity
            };
            cursor::drag_control(ui, &r, cursor);
        }
        r.on_hover_text(details);

        typed
            .or(commit)
            .filter(|&n| ui.is_enabled() && reading.changed(n))
    }

    fn drag(
        &self,
        ui: &Ui,
        r: &Response,
        kind: ShapeKind,
        reading: &Reading,
    ) -> (f64, Option<f64>) {
        let base = reading.value;
        let frame = ui.ctx().cumulative_frame_nr();
        let mut drag = ui.data_mut(|d| d.remove_temp::<Drag>(r.id));
        if !r.enabled() || ui.input(crate::widgets::pointer_cancelled) {
            return (base, None);
        }
        let click = crate::mouse::route(r, crate::mouse::Target::Parameter, (), Value::Null, false);
        if click == crate::mouse::Dispatch::Local {
            return (reading.default, Some(reading.default));
        }
        if click == crate::mouse::Dispatch::Unbound
            && let Some(address) = reading.automation_address
        {
            crate::last_automation::control_menu(r, address, self.zh);
        }
        if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
            r.request_focus();
            drag = ui.input(|i| i.pointer.press_origin()).map(|origin| Drag {
                origin,
                base,
                frame,
            });
        }
        let Some(mut drag) = drag.filter(|d| frame <= d.frame + 1) else {
            return (base, None);
        };
        let stopped = r.drag_stopped_by(PointerButton::Primary);
        if !stopped && ui.input(|i| i.pointer.primary_down()) {
            drag.frame = frame;
            ui.data_mut(|d| d.insert_temp(r.id, drag));
        }
        if !(r.dragged_by(PointerButton::Primary) || stopped) {
            return (base, None);
        }
        let Some(pos) = ui.input(|i| i.pointer.interact_pos()) else {
            return (base, None);
        };
        let delta = pos - drag.origin;
        let next = if matches!(kind, ShapeKind::Knob) || self.options.relative {
            let dx = if self.horizontal(kind) {
                delta.x
            } else {
                -delta.y
            };
            drag.base + f64::from(dx * self.sensitivity) * reading.speed
        } else {
            let fraction = match kind {
                ShapeKind::Horizontal => remap_clamp(pos.x, r.rect.shrink(6.).x_range(), 0.0..=1.0),
                _ => remap_clamp(pos.y, r.rect.shrink(6.).y_range(), 1.0..=0.0),
            };
            reading.value_at(fraction, kind)
        };
        let n = next.clamp(*reading.range.start(), *reading.range.end());
        let preview = if reading.scale == Scale::Tempo {
            n
        } else {
            f64::from(n as f32)
        };
        (preview, (stopped && preview != drag.base).then_some(n))
    }

    fn editor(
        &self,
        ui: &Ui,
        entry: &Response,
        r: &Response,
        reading: &Reading,
        details: &str,
    ) -> Option<f64> {
        let id = r.id.with("entry");
        if !r.enabled() || !ui.input(|i| i.focused) {
            Popup::close_id(ui.ctx(), id);
            return None;
        }
        // Keyboard and assistive activation of the dial open the same exact editor.
        let open = entry.clicked() || (r.clicked() && !r.clicked_by(PointerButton::Primary));
        if open {
            let draft = Entry {
                text: reading.exact(reading.value),
                focus: true,
            };
            ui.data_mut(|d| d.insert_temp(id, draft));
            Popup::toggle_id(ui.ctx(), id);
        }
        let mut applied = None;
        Popup::from_response(entry)
            .id(id)
            .open_memory(None)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                self.theme.apply_style(ui.style_mut());
                ui.set_width(232.);
                ui.label(details);
                let mut draft = ui
                    .data_mut(|d| d.remove_temp::<Entry>(id))
                    .unwrap_or_default();
                let field = id.with("value");
                // A sizing pass cannot keep focus. Select once before the first
                // visible TextEdit consumes input so even the first key replaces the value.
                if draft.focus && !ui.is_sizing_pass() {
                    draft.focus = false;
                    ui.memory_mut(|m| m.request_focus(field));
                    let mut state = TextEdit::load_state(ui.ctx(), field).unwrap_or_default();
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::default(),
                            egui::text::CCursor::new(draft.text.chars().count()),
                        )));
                    state.store(ui.ctx(), field);
                }
                ui.add(
                    TextEdit::singleline(&mut draft.text)
                        .id(field)
                        .font(self.theme.font_id(TextRole::Value))
                        .char_limit(64)
                        .desired_width(f32::INFINITY),
                );
                let parsed = draft
                    .text
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|n| reading.range.contains(n));
                if parsed.is_none() {
                    ui.colored_label(
                        self.theme.color(crate::theme::State::Error),
                        tr(self.zh, "Enter a value in range"),
                    );
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(parsed.is_some(), Button::new(tr(self.zh, "Apply")))
                        .clicked()
                    {
                        applied = parsed;
                        ui.close();
                    }
                    if ui.button(tr(self.zh, "Default value")).clicked() {
                        draft.text = reading.default.to_string();
                    }
                    if ui.button(tr(self.zh, "Cancel")).clicked() {
                        ui.close();
                    }
                });
                ui.data_mut(|d| d.insert_temp(id, draft));
            });
        applied
    }
}

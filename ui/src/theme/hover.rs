//! Transient pointer feedback. Selection and keyboard focus are independent.
use super::{State, Theme};
use egui::{Color32, Context, Event, Plugin, RawInput, Response, Rgba, TouchPhase};

/// egui hit-tests the previous pointer position even after a focus loss.
/// Invalidate that viewport's stale position and press before hit-testing.
/// Leave fresh events intact, including releases and cross-window drags.
pub(super) struct ClearLostPointer;

impl Plugin for ClearLostPointer {
    fn debug_name(&self) -> &'static str {
        "Velto pointer cancellation"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let cancelled = !input.focused
            || input.events.iter().any(|event| {
                matches!(
                    event,
                    Event::WindowFocused(false)
                        | Event::Touch {
                            phase: TouchPhase::Cancel,
                            ..
                        }
                )
            });
        if cancelled || input.events.contains(&Event::PointerGone) {
            ctx.input_mut_for(input.viewport_id, |previous| {
                // PointerGone alone must not end a captured dock/undock gesture.
                if cancelled || !previous.pointer.any_down() {
                    previous.pointer = Default::default();
                }
            });
        }
    }
}

/// egui can retain capture while dragging outside a widget, and treats keyboard
/// focus as active. Neither should keep a pointer highlight alive.
pub(crate) fn pointer_state(response: &Response) -> Option<State> {
    if !response.enabled()
        || !response.interact_rect.contains(response.hover_pos()?)
        || response.ctx.input(crate::widgets::pointer_cancelled)
    {
        return None;
    }
    Some(if response.is_pointer_button_down_on() {
        State::Pressed
    } else {
        State::Hover
    })
}

pub(crate) fn close_colors(state: Option<State>, idle: Color32) -> (Color32, Color32) {
    match state {
        Some(State::Pressed) => (Color32::from_rgb(165, 14, 30), Color32::WHITE),
        Some(State::Hover) => (Color32::from_rgb(209, 25, 43), Color32::WHITE),
        _ => (Color32::TRANSPARENT, idle),
    }
}

fn luminance(color: Color32) -> f32 {
    let rgb = Rgba::from(color);
    0.2126 * rgb.r() + 0.7152 * rgb.g() + 0.0722 * rgb.b()
}

pub(super) fn contrast(surface: Color32, ink: Color32) -> f32 {
    let bg = luminance(surface) + 0.05;
    let fg = luminance(surface.blend(ink)) + 0.05;
    fg.max(bg) / fg.min(bg)
}

impl Theme {
    /// Keep the configured foreground if legible, including over translucent
    /// swatches. Otherwise choose the higher contrast of black and white.
    pub(crate) fn interaction_text(&self, fill: Color32, preferred: Color32) -> Color32 {
        let surface = self.panel.blend(fill);
        if contrast(surface, preferred) >= 4.5 {
            preferred
        } else if contrast(surface, Color32::BLACK) > contrast(surface, Color32::WHITE) {
            Color32::BLACK
        } else {
            Color32::WHITE
        }
    }
}

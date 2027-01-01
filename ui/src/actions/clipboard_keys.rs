//! egui-winit replaces some physical presses with clipboard events. Restore
//! the input stroke before normal layer, chord, condition and binding lookup.
use egui::{Event, InputState, Key};
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
struct Keys {
    copy: Key,
    cut: Key,
    paste: Key,
}

static KEYS: LazyLock<Keys> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/keyboard-events.json"))
        .expect("Invalid native clipboard key names")
});

#[derive(Default)]
pub struct ClipboardKeys {
    // Only recover an omitted press during a modifier gesture begun here.
    window: String,
    control: bool,
    super_key: bool,
    paste_down: bool,
}

impl ClipboardKeys {
    pub fn cancel(&mut self, window: &str) {
        if self.window == window {
            *self = Self::default();
        }
    }

    pub fn translate(&mut self, input: &mut InputState, window: &str, active: bool) {
        if !active {
            self.cancel(window);
            return;
        }
        if self.window != window {
            *self = Self {
                window: window.to_owned(),
                ..Default::default()
            };
        }
        let mut modifiers = input.modifiers;
        let press = |key, modifiers, repeat| Event::Key {
            key,
            physical_key: None,
            modifiers,
            pressed: true,
            repeat,
        };
        let mut missing = Vec::new();
        for (i, event) in input.events.iter_mut().enumerate() {
            match event {
                Event::WindowFocused(false) => {
                    self.control = false;
                    self.super_key = false;
                    self.paste_down = false;
                    modifiers = egui::Modifiers::NONE;
                }
                Event::ModifiersChanged(state) => {
                    self.control &= state.ctrl;
                    modifiers = *state;
                    self.super_key &= state.mac_cmd;
                }
                Event::Key {
                    key: Key::ControlLeft | Key::ControlRight,
                    pressed,
                    repeat: false,
                    ..
                } => {
                    self.control = *pressed;
                    modifiers.ctrl = *pressed;
                }
                Event::Key {
                    key: Key::SuperLeft | Key::SuperRight,
                    pressed,
                    repeat: false,
                    ..
                } => self.super_key = *pressed,
                Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } if *key == KEYS.paste => {
                    // With no system text egui-winit emits only the release.
                    // Never infer a press across a focus or text input change.
                    let local = (modifiers.ctrl && self.control)
                        || (modifiers.mac_cmd && modifiers.command && self.super_key);
                    if !*pressed && !self.paste_down && local {
                        missing.push((i, press(*key, *modifiers, false)));
                    }
                    self.paste_down = *pressed;
                }
                _ if !modifiers.command && !modifiers.ctrl => {}
                Event::Copy => *event = press(KEYS.copy, modifiers, false),
                Event::Cut => *event = press(KEYS.cut, modifiers, false),
                Event::Paste(_) => {
                    *event = press(KEYS.paste, modifiers, self.paste_down);
                    self.paste_down = true;
                }
                _ => {}
            }
        }
        for (i, event) in missing.into_iter().rev() {
            input.events.insert(i, event);
        }
    }
}

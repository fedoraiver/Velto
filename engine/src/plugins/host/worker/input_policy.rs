//! Legacy synthetic input fixtures, compiled only for regression tests.
//! The Windows worker uses real input and never dispatches this protocol.
use super::super::surface::accepts;
use std::{cell::Cell, ptr::null_mut};
use velto_local::editor::{Input, Mailbox, shared::Slot};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

/// The worker counts completed captures on both paths. The mailbox sequence
/// only tracks CPU pixels. A writable GPU slot alone proves no publication,
/// and a retired slot must wait for CPU pixels or a replacement stream.
pub(super) fn live_frame(channel: &Mailbox, published: u64) -> bool {
    published != 0
        && !channel.closed()
        && match channel.texture_slot() {
            Slot::Cpu => channel.sequence() != 0,
            Slot::Writable | Slot::Ready | Slot::Reading => true,
            Slot::Offered | Slot::Native => false,
        }
}

pub(super) fn wheel(event: Input) -> bool {
    matches!(event.kind, Input::WHEEL | Input::HORIZONTAL)
}

pub(super) trait Windows {
    fn active_owner(&self) -> Option<HWND>;
    fn owns(&self, target: HWND) -> bool;
    fn usable(&self, target: HWND) -> bool;
    fn capture(&self) -> HWND;
    fn release(&mut self, target: HWND);
    fn hit(&self, event: Input) -> Option<HWND>;
    fn point(&self, target: HWND, event: Input) -> Option<[i32; 2]>;
    fn scan(&self, key: u16) -> u32;
    fn send(&mut self, target: HWND, message: u32, wp: usize, lp: isize);
    fn preview(&mut self, down: bool);
}

thread_local! {
    // All placements in one rack share a UI thread. A new click revokes
    // the old route even if that mailbox has not delivered its reset yet.
    // No HWND or key state is shared between instances.
    static FOCUS: Cell<u64> = const { Cell::new(0) };
}

#[derive(Default)]
pub(super) struct Dispatch {
    focus: HWND,
    epoch: u64,
    keys: [u64; 4],
    hover: HWND,
    buttons: usize,
    pressed: HWND,
    captured: HWND,
}

const MODIFIERS: [(u8, u16); 3] = [
    (Input::SHIFT, VK_SHIFT),
    (Input::CTRL, VK_CONTROL),
    (Input::ALT, VK_MENU),
];

fn key_data(scan: u32, up: bool, repeat: bool) -> isize {
    let bits = 1
        | ((scan & 255) << 16)
        | (u32::from(scan > 255) << 24)
        | (u32::from(up || repeat) << 30)
        | (u32::from(up) << 31);
    bits as isize
}

fn packed([x, y]: [i32; 2]) -> isize {
    // Extreme drags must not wrap around to the opposite side of a control.
    let word = |v: i32| v.clamp(i16::MIN.into(), i16::MAX.into()) as u16 as u32;
    (word(x) | (word(y) << 16)) as isize
}

fn release_capture(ui: &mut impl Windows, target: HWND) {
    // A cancel or final up handler may have already released capture or
    // transferred it to a different window, including another instance.
    if ui.capture() == target && ui.owns(target) {
        ui.release(target);
    }
}

impl Dispatch {
    /// Check even an empty batch. A vendor can change capture or destroy
    /// children during a synchronous message or between two pump calls.
    fn ready(&mut self, ui: &impl Windows) -> bool {
        let Some(owner) = ui.active_owner() else {
            return false;
        };
        if !self.focus.is_null() && (self.epoch != FOCUS.get() || !ui.usable(self.focus)) {
            return false;
        }
        let capture = ui.capture();
        // The worker leaves winit's capture on its own queue. Even if a
        // third party joins the queues, never target or release the studio.
        if capture.is_null() || capture == owner {
            // Once a child took native capture, losing it cancels the drag
            // even if capture went back to the studio.
            return self.buttons == 0 || (self.captured.is_null() && ui.usable(self.pressed));
        }
        if !ui.usable(capture) {
            return false;
        }
        if self.buttons != 0 {
            self.captured = capture;
        }
        true
    }

    pub(super) fn pump(
        &mut self,
        ui: &mut impl Windows,
        size: [u32; 2],
        drain: impl FnOnce(&mut dyn FnMut(Option<Input>)),
        reset: impl Fn(),
    ) -> bool {
        let mut interaction = false;
        let mut live = self.ready(ui);
        if !live {
            self.cancel(ui);
            reset();
        }
        drain(&mut |event| {
            if !live {
                return;
            }
            if let Some(event) = event {
                if self.ready(ui)
                    && let Some(sent) = self.apply(ui, size, event)
                    && self.ready(ui)
                {
                    interaction |= sent;
                    return;
                }
                reset();
            }
            // A reset invalidates the remainder even if the studio regains
            // foreground before this drain finishes.
            live = false;
            self.cancel(ui);
        });
        interaction
    }

    fn leave(&mut self, ui: &mut impl Windows) {
        let hover = std::mem::take(&mut self.hover);
        if ui.owns(hover) {
            ui.send(hover, WM_MOUSELEAVE, 0, 0);
        }
    }

    pub(super) fn cancel(&mut self, ui: &mut impl Windows) {
        if self.buttons & 1 != 0 {
            ui.preview(false);
        }
        if self.buttons != 0 {
            let current = ui.capture();
            let capture = if ui.owns(current) {
                current
            } else {
                self.captured
            };
            if ui.owns(capture) {
                ui.send(capture, WM_CANCELMODE, 0, 0);
                if capture == current {
                    release_capture(ui, capture);
                }
            }
            if self.pressed != capture && ui.owns(self.pressed) {
                ui.send(self.pressed, WM_CANCELMODE, 0, 0);
            }
        }
        self.leave(ui);
        self.release_keys(ui);
        *self = Self::default();
    }

    fn held(&self, key: u16) -> bool {
        self.keys[key as usize / 64] & (1u64 << (key % 64)) != 0
    }

    fn release_keys(&mut self, ui: &mut impl Windows) {
        let mut held = std::mem::take(&mut self.keys);
        // End shortcuts before releasing their modifiers. Revalidate after
        // each call in case a key-up handler destroys or reparents the child.
        let mut release = |key: u16| {
            if ui.owns(self.focus) {
                let data = key_data(ui.scan(key), true, false);
                ui.send(self.focus, WM_KEYUP, key as usize, data);
            }
        };
        let modifiers = held[0] & ((1 << VK_SHIFT) | (1 << VK_CONTROL) | (1 << VK_MENU));
        held[0] &= !modifiers;
        for (i, mut keys) in held.into_iter().enumerate() {
            while keys != 0 {
                release((i * 64 + keys.trailing_zeros() as usize) as u16);
                keys &= keys - 1;
            }
        }
        for (_, key) in MODIFIERS {
            if modifiers & (1 << key) != 0 {
                release(key);
            }
        }
    }

    fn key(&mut self, ui: &mut impl Windows, code: u16, up: bool) -> Option<isize> {
        if !self.ready(ui) {
            return None;
        }
        let data = key_data(ui.scan(code), up, self.held(code));
        let word = &mut self.keys[code as usize / 64];
        let mask = 1u64 << (code % 64);
        if up {
            *word &= !mask;
        } else {
            *word |= mask;
        }
        let message = if up { WM_KEYUP } else { WM_KEYDOWN };
        ui.send(self.focus, message, code as usize, data);
        Some(data)
    }

    fn modifiers(&mut self, ui: &mut impl Windows, modifiers: u8) -> Option<()> {
        for (bit, key) in MODIFIERS {
            let up = modifiers & bit == 0;
            if self.held(key) == up {
                self.key(ui, key, up)?;
            }
        }
        Some(())
    }

    /// None aborts the batch. Only a delivered interaction starts the
    /// frame watchdog. Rejected duplicates and hover cannot renew it.
    fn apply(&mut self, ui: &mut impl Windows, size: [u32; 2], event: Input) -> Option<bool> {
        let Input {
            kind,
            code,
            modifiers,
            ..
        } = event;
        if !accepts(event, size, self.buttons != 0, !self.focus.is_null()) {
            return Some(false);
        }
        match kind {
            Input::LEAVE => self.leave(ui),
            Input::MODIFIERS => self.modifiers(ui, modifiers)?,
            Input::CHAR => ui.send(self.focus, WM_CHAR, code as usize, 1),
            Input::KEY_DOWN | Input::KEY_UP => {
                let up = kind == Input::KEY_UP;
                // A late release from another focus must not synthesize
                // modifier transitions on the newly selected child.
                if up && !self.held(code) {
                    return Some(false);
                }
                self.modifiers(ui, modifiers)?;
                let data = self.key(ui, code, up)?;
                // These non-printing keys have no matching egui Text event.
                if !up && matches!(code, 8 | 9 | 13) && modifiers & (Input::CTRL | Input::ALT) == 0
                {
                    if !self.ready(ui) {
                        return None;
                    }
                    ui.send(self.focus, WM_CHAR, code as usize, data);
                }
                return Some(!up);
            }
            _ => return self.pointer(ui, event),
        }
        Some(false)
    }

    fn pointer(&mut self, ui: &mut impl Windows, event: Input) -> Option<bool> {
        let Input {
            kind,
            code,
            modifiers,
            ..
        } = event;
        let held = self.buttons != 0;
        let up = kind == Input::UP;
        let mut extra = 0;
        let mut mask = 0;
        let message = match kind {
            Input::MOVE => WM_MOUSEMOVE,
            Input::DOWN | Input::DOUBLE | Input::UP => {
                let (bit, base) = match code {
                    0 => (1, WM_LBUTTONDOWN),
                    1 => (2, WM_RBUTTONDOWN),
                    2 => (16, WM_MBUTTONDOWN),
                    _ => return Some(false),
                };
                if (self.buttons & bit != 0) != up {
                    return Some(false);
                }
                mask = bit;
                base + if up {
                    1
                } else if kind == Input::DOUBLE {
                    2
                } else {
                    0
                }
            }
            Input::WHEEL | Input::HORIZONTAL => {
                extra = (code as usize) << 16;
                if kind == Input::WHEEL {
                    WM_MOUSEWHEEL
                } else {
                    WM_MOUSEHWHEEL
                }
            }
            _ => return Some(false),
        };
        let target = self.pointer_target(ui, event)?;
        if !ui.usable(target) {
            return None;
        }
        let leaving = !self.hover.is_null() && self.hover != target;
        if leaving {
            self.leave(ui);
        }
        let starting = mask != 0 && !held;
        if starting {
            if self.focus != target {
                self.release_keys(ui);
                if !self.ready(ui) || !ui.usable(target) {
                    return None;
                }
                self.focus = target;
                self.epoch = FOCUS.get().wrapping_add(1);
                FOCUS.set(self.epoch);
            }
            self.modifiers(ui, modifiers)?;
        }
        // Leave, key-up and modifier handlers can change capture or hit
        // testing. Never deliver the pending action to a stale recipient.
        if (leaving || starting)
            && (!self.ready(ui) || self.pointer_target(ui, event)? != target || !ui.usable(target))
        {
            return None;
        }
        let point = ui.point(target, event)?;
        self.hover = target;
        if mask != 0 {
            if !held {
                self.pressed = target;
            }
            self.buttons ^= mask;
            if mask == 1 {
                ui.preview(!up);
            }
        }
        let wp = extra | self.buttons | ((modifiers as usize & 3) << 2);
        ui.send(target, message, wp, packed(point));
        if up && self.buttons == 0 {
            release_capture(ui, target);
            self.pressed = null_mut();
            self.captured = null_mut();
        }
        Some(if kind == Input::MOVE { held } else { !up })
    }

    fn pointer_target(&self, ui: &impl Windows, event: Input) -> Option<HWND> {
        if self.buttons == 0 {
            ui.hit(event)
        } else if self.captured.is_null() {
            Some(self.pressed)
        } else {
            Some(self.captured)
        }
    }
}

#[cfg(test)]
#[path = "input_policy/tests.rs"]
mod tests;

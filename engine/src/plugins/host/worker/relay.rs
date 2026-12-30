//! Route semantic input to this editor's children, never to the global desktop.
use velto_local::editor::{Input, Mailbox};
use windows_sys::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    System::Threading::GetCurrentThreadId,
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Default)]
pub(super) struct Relay {
    buttons: usize,
    pressed: HWND,
    focus: HWND,
    hover: HWND,
    keys: [u64; 4],
}

fn belongs(frame: HWND, target: HWND) -> bool {
    // SAFETY: checking both the thread and root keeps even an owned dialog,
    // a reparented child or a second instance out of this route.
    unsafe {
        !target.is_null()
            && GetWindowThreadProcessId(target, std::ptr::null_mut()) == GetCurrentThreadId()
            && GetAncestor(target, GA_ROOT) == frame
            && IsWindowVisible(target) != 0
            && IsWindowEnabled(target) != 0
    }
}

fn send(frame: HWND, to: HWND, message: u32, wp: usize, lp: isize) {
    if belongs(frame, to) {
        // SAFETY: same-thread, same-editor messages only. All payloads are
        // scalars. The peer never chooses a HWND, a message number or a pointer.
        unsafe {
            SendMessageW(to, message, wp, lp);
        }
    }
}

fn packed(p: POINT) -> isize {
    (p.x as u16 as u32 | ((p.y as u16 as u32) << 16)) as isize
}

fn at(frame: HWND, screen: POINT) -> Option<HWND> {
    let mut target = frame;
    for _ in 0..32 {
        let mut point = screen;
        // SAFETY: descend one level of our own visible child hierarchy at a time.
        let child = unsafe {
            if !belongs(frame, target) || ScreenToClient(target, &mut point) == 0 {
                return None;
            }
            ChildWindowFromPointEx(
                target,
                point,
                CWP_SKIPDISABLED | CWP_SKIPINVISIBLE | CWP_SKIPTRANSPARENT,
            )
        };
        if child == target {
            return Some(target);
        }
        target = child;
    }
    None
}

fn key_data(key: u16, up: bool, repeat: bool) -> isize {
    // SAFETY: keyboard-layout lookup only.
    let scan = unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX) };
    let bits = 1
        | ((scan & 255) << 16)
        | (u32::from(scan > 255) << 24)
        | (u32::from(up || repeat) << 30)
        | (u32::from(up) << 31);
    bits as isize
}

impl Relay {
    fn leave(&mut self, frame: HWND) {
        send(frame, std::mem::take(&mut self.hover), WM_MOUSELEAVE, 0, 0);
    }

    pub(super) fn cancel(&mut self, frame: HWND) {
        self.leave(frame);
        if self.buttons != 0 {
            send(frame, self.pressed, WM_CANCELMODE, 0, 0);
            super::super::super::mouse::relay(frame, false);
            // SAFETY: release only capture owned by this editor on this thread.
            unsafe {
                if belongs(frame, GetCapture()) {
                    ReleaseCapture();
                }
            }
        }
        for (i, mut keys) in self.keys.into_iter().enumerate() {
            while keys != 0 {
                let key = (i * 64 + keys.trailing_zeros() as usize) as u16;
                send(
                    frame,
                    self.focus,
                    WM_KEYUP,
                    key as usize,
                    key_data(key, true, false),
                );
                keys &= keys - 1;
            }
        }
        *self = Self::default();
    }

    pub(super) fn pump(&mut self, frame: HWND, owner: HWND, channel: &Mailbox) -> bool {
        // SAFETY: the studio must still be the foreground root. This also
        // blocks late input after Alt-Tab, native modal dialogs and detach.
        let active = || unsafe { GetForegroundWindow() == owner && belongs(frame, frame) };
        if !active() {
            channel.cancel();
        }
        let mut interaction = false;
        channel.drain(|ev| {
            if let Some(event) = ev
                && active()
            {
                if !super::surface::accepts(
                    event,
                    channel.size(),
                    self.buttons != 0,
                    belongs(frame, self.focus),
                ) {
                    return;
                }
                interaction |= matches!(
                    event.kind,
                    Input::DOWN
                        | Input::DOUBLE
                        | Input::WHEEL
                        | Input::HORIZONTAL
                        | Input::KEY_DOWN
                ) || (self.buttons != 0 && event.kind == Input::MOVE);
                self.apply(frame, event);
            } else {
                self.cancel(frame);
            }
        });
        interaction
    }

    fn modifiers(&mut self, frame: HWND, modifiers: u8) {
        // Send transitions only to the selected child. Do not change the
        // desktop keyboard state or synthesize global system shortcuts.
        for (bit, key) in [
            (Input::SHIFT, VK_SHIFT),
            (Input::CTRL, VK_CONTROL),
            (Input::ALT, VK_MENU),
        ] {
            let mask = 1u64 << key;
            let up = modifiers & bit == 0;
            if (self.keys[0] & mask != 0) == up {
                self.keys[0] ^= mask;
                send(
                    frame,
                    self.focus,
                    if up { WM_KEYUP } else { WM_KEYDOWN },
                    key as usize,
                    key_data(key, up, false),
                );
            }
        }
    }

    fn apply(&mut self, frame: HWND, event: Input) {
        let Input {
            kind,
            modifiers,
            code,
            x,
            y,
        } = event;
        if kind == Input::LEAVE {
            self.leave(frame);
            return;
        }
        if kind == Input::MODIFIERS {
            self.modifiers(frame, modifiers);
            return;
        }
        if matches!(kind, Input::KEY_DOWN | Input::KEY_UP | Input::CHAR) {
            if !belongs(frame, self.focus) {
                return;
            }
            if kind == Input::CHAR {
                if code >= 32 {
                    send(frame, self.focus, WM_CHAR, code as usize, 1)
                }
                return;
            }
            self.modifiers(frame, modifiers);
            let up = kind == Input::KEY_UP;
            let word = &mut self.keys[code as usize / 64];
            let mask = 1u64 << (code % 64);
            let held = *word & mask != 0;
            if up && !held {
                return;
            }
            if up {
                *word &= !mask
            } else {
                *word |= mask
            }
            let data = key_data(code, up, held);
            send(
                frame,
                self.focus,
                if up { WM_KEYUP } else { WM_KEYDOWN },
                code as usize,
                data,
            );
            // These non-printing keys have no matching egui Text event.
            if !up && matches!(code, 8 | 9 | 13) && modifiers & (Input::CTRL | Input::ALT) == 0 {
                send(frame, self.focus, WM_CHAR, code as usize, data);
            }
            return;
        }
        let held = self.buttons != 0;
        let mut point = POINT {
            x: x.into(),
            y: y.into(),
        };
        // SAFETY: coordinates come from the full client, including scroll.
        if unsafe { ClientToScreen(frame, &mut point) } == 0 {
            return;
        }
        let target = if held {
            // A child may have handed a drag to another child of this frame.
            let capture = unsafe { GetCapture() };
            if belongs(frame, capture) {
                capture
            } else {
                self.pressed
            }
        } else if let Some(hit) = at(frame, point) {
            hit
        } else {
            return;
        };
        if !belongs(frame, target) {
            self.cancel(frame);
            return;
        }
        if target != self.hover {
            self.leave(frame);
            self.hover = target;
        }
        let mut extra = 0usize;
        let msg = match kind {
            Input::MOVE => WM_MOUSEMOVE,
            Input::DOWN | Input::UP | Input::DOUBLE => {
                let (mask, base) = match code {
                    0 => (1, WM_LBUTTONDOWN),
                    1 => (2, WM_RBUTTONDOWN),
                    2 => (16, WM_MBUTTONDOWN),
                    _ => return,
                };
                let up = kind == Input::UP;
                if (self.buttons & mask != 0) != up {
                    return;
                }
                if up {
                    self.buttons &= !mask;
                } else {
                    if self.focus != target {
                        self.cancel(frame);
                    }
                    self.focus = target;
                    self.pressed = target;
                    self.buttons |= mask;
                }
                if code == 0 {
                    super::super::super::mouse::relay(frame, !up);
                }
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
            _ => return,
        };
        // SAFETY: wheel messages use screen coordinates, the rest child-local.
        if !matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL)
            && unsafe { ScreenToClient(target, &mut point) } == 0
        {
            self.cancel(frame);
            return;
        }
        let wp = extra | self.buttons | ((modifiers as usize & 3) << 2);
        send(frame, target, msg, wp, packed(point));
        if self.buttons == 0 && kind == Input::UP {
            self.pressed = std::ptr::null_mut();
        }
    }
}

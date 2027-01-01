// Only a native 64-bit Mac instance may receive this worker's NSView.
use super::super::cocoa::Window;
use super::{Component, Host, abi::*};
use std::sync::{Arc, atomic::Ordering};

pub(super) struct Frame {
    pub(super) window: Window,
    handle: Handle,
    host: Arc<Host>,
}

impl Frame {
    pub(super) fn open(plugin: &Component) -> Option<Self> {
        let window = Window::new("VST2")?;
        let parent = window.parent()?;
        let frame = Self {
            window,
            handle: plugin.handle,
            host: plugin.host.clone(),
        };
        frame.host.size.store(0, Ordering::Release);
        frame.host.editing.store(true, Ordering::Release);
        // SAFETY: the component owns the effect. The parent is borrowed
        // from the worker window through EditorClose. The borrowed ERect
        // is consumed before the next call to the plug-in.
        unsafe {
            frame.handle.send(Op::EditorOpen, 0, 0, parent, 0.);
            if !frame.window.live() {
                return None;
            }
            let mut rect: *const Rect = std::ptr::null();
            frame
                .handle
                .send(Op::EditorRect, 0, 0, (&raw mut rect).cast(), 0.);
            let size = frame.host.size.swap(0, Ordering::AcqRel);
            let (w, h) = if size != 0 {
                ((size >> 32) as u32, size as u32)
            } else {
                if !rect.is_aligned() {
                    return None;
                }
                let r = rect.as_ref()?;
                (
                    (i32::from(r.right) - i32::from(r.left)) as u32,
                    (i32::from(r.bottom) - i32::from(r.top)) as u32,
                )
            };
            frame.window.resize(w, h).then_some(frame)
        }
    }

    pub(super) fn refresh(&mut self) -> bool {
        if !self.window.live() {
            return false;
        }
        self.handle.command(Op::EditorIdle, 0, 0);
        let size = self.host.size.swap(0, Ordering::AcqRel);
        (size == 0 || self.window.resize((size >> 32) as u32, size as u32)) && self.window.live()
    }

    pub(super) fn focused(&self) -> bool {
        self.window.focused()
    }
    pub(super) fn focus(&self) -> bool {
        self.window.focus()
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        self.window.cancel();
        self.host.editing.store(false, Ordering::Release);
        self.handle.command(Op::EditorClose, 0, 0);
    }
}

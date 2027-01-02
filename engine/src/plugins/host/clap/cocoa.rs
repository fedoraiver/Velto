// CLAP Cocoa uses logical points. Retina and wrapper zoom are applied once,
// by the view snapshot, never by calling the Win32-style set_scale hook.
use super::super::cocoa::Window;

pub(super) struct Frame {
    pub(super) window: Window,
    api: Api,
    plugin: Handle,
    req: *const Requests,
    shown: bool,
}

impl Frame {
    pub(super) fn open(api: Api, plugin: Handle, req: &Requests) -> Option<Self> {
        let window = Window::new("CLAP")?;
        // SAFETY: supported() checked the required functions. Instance owns
        // the requests and plug-in until after the view has been destroyed.
        unsafe {
            if !api.create?(plugin, PLATFORM.as_ptr(), false) {
                return None;
            }
            let mut frame = Self {
                window,
                api,
                plugin,
                req,
                shown: false,
            };
            req.close.store(false, Ordering::Release);
            req.size.store(0, Ordering::Release);
            req.active.store(true, Ordering::Release);
            let mut width = 0;
            let mut height = 0;
            if !api.get_size?(plugin, &mut width, &mut height)
                || !valid(width, height)
                || !frame.window.resize(width, height)
                || !api.set_parent?(
                    plugin,
                    &Parent {
                        api: PLATFORM.as_ptr(),
                        __bindgen_anon_1: View {
                            cocoa: frame.window.parent()?,
                        },
                    },
                )
                || !api.show?(plugin)
            {
                return None;
            }
            frame.shown = true;
            frame.refresh().then_some(frame)
        }
    }

    pub(super) fn refresh(&mut self) -> bool {
        // SAFETY: the boxed request storage outlives Frame.
        let req = unsafe { &*self.req };
        let size = req.size.swap(0, Ordering::AcqRel);
        !req.close.load(Ordering::Acquire)
            && (size == 0 || self.window.resize((size >> 32) as u32, size as u32))
            && self.window.live()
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
        // SAFETY: a successful create is paired with one destroy, even when
        // attachment failed or the host is shutting down without a close call.
        unsafe {
            let req = &*self.req;
            req.active.store(false, Ordering::Release);
            if self.shown && !req.close.load(Ordering::Acquire) {
                self.api.hide.unwrap()(self.plugin);
            }
            self.api.destroy.unwrap()(self.plugin);
        }
    }
}

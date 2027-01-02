//! The studio authorizes the placement. It must never become the Win32
//! owner or parent of a worker window, or a target for writes.
#[path = "direct.rs"]
mod direct;
use super::{
    Instance,
    capture::{self, Capture, StartError},
    relay::Relay,
    surface::{
        self, Detach, Negotiation, Plan,
        capture_policy::{Binding, Handoff, Health, cancel_input, reveal_window, show_cloaked},
    },
};
use direct::Direct;
use std::{
    ptr::{from_mut, null_mut},
    time::Instant,
};
use velto_protocol::editor_surface::{EditorMetrics, EditorSurface, ScaleStatus};
use windows_sys::Win32::{
    Foundation::{GetLastError, HWND, LPARAM, RECT, SetLastError},
    Graphics::Gdi::{GetWindowRgnBox, RGN_ERROR},
    System::Threading::GetCurrentThreadId,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

const POSITION: u32 = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER;
const UNAVAILABLE: &str = "Native editor placement unavailable. Use the separate editor window.";
const LOST: &str = "The native editor window is no longer available.";
const RESTORE_FAILED: &str = "Could not restore the separate editor window.";

fn class(window: HWND, name: &mut [u16; 64]) -> &[u16] {
    // SAFETY: GetClassNameW writes at most the supplied capacity.
    let len = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    &name[..len as usize]
}

fn info(window: HWND) -> Option<WINDOWINFO> {
    let mut info = WINDOWINFO {
        cbSize: size_of::<WINDOWINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the caller supplies a borrowed HWND and initialized structure size.
    (unsafe { GetWindowInfo(window, &mut info) } != 0).then_some(info)
}

fn studio(window: HWND, pid: u32) -> bool {
    let mut actual = 0;
    let mut title = [0; 32];
    // SAFETY: only read the caption of a top-level window in the verified
    // desktop child. GetWindowTextW reads the foreign caption without IPC.
    unsafe {
        if GetWindowThreadProcessId(window, &mut actual) == 0
            || actual != pid
            || GetAncestor(window, GA_ROOT) != window
            || !GetWindow(window, GW_OWNER).is_null()
        {
            return false;
        }
        GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
    }
    surface::studio(pid, actual, class(window, &mut [0; 64]), &title)
}

#[derive(Clone, Copy)]
pub(super) struct Studio {
    pub(super) hwnd: HWND,
    pid: u32,
}

impl Studio {
    pub(super) fn verifies(self, frame: HWND) -> bool {
        // SAFETY: read only the original studio and this worker's own root.
        studio(self.hwnd, self.pid)
            && unsafe {
                surface::isolated(
                    !GetWindow(frame, GW_OWNER).is_null(),
                    GetWindowLongW(frame, GWL_EXSTYLE) as u32,
                )
            }
    }
}

fn find_studio(pid: u32) -> Option<Studio> {
    struct Search {
        pid: u32,
        window: HWND,
    }
    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> i32 {
        // SAFETY: EnumWindows borrows this stack object synchronously.
        let search = unsafe { &mut *(data as *mut Search) };
        if studio(window, search.pid) {
            if !search.window.is_null() {
                return 0; // Ambiguous studio. Fail enumeration.
            }
            search.window = window;
        }
        1
    }
    let mut search = Search {
        pid,
        window: null_mut(),
    };
    // SAFETY: the callback cannot outlive search.
    let ok = unsafe { EnumWindows(Some(visit), from_mut(&mut search) as LPARAM) };
    (ok != 0 && !search.window.is_null()).then_some(Studio {
        hwnd: search.window,
        pid,
    })
}

pub(super) fn frame(instance: &Instance) -> Option<HWND> {
    let (window, expected) = match instance {
        Instance::Vst2(i) => (i.editor_window(), "Velto.VST2.Frame"),
        Instance::Vst3(i) => (i.editor_window(0, 0), "Velto.VST3.Frame"),
        Instance::Clap(i) => (i.editor_window(), "Velto.CLAP.Frame"),
    };
    let mut pid = 0;
    // SAFETY: reject stale handles and child windows before mutating any style.
    unsafe {
        (!window.is_null()
            && GetWindowThreadProcessId(window, &mut pid) == GetCurrentThreadId()
            && pid == std::process::id()
            && GetAncestor(window, GA_ROOT) == window
            && GetWindowLongW(window, GWL_STYLE) as u32 & WS_CHILD == 0
            && class(window, &mut [0; 64])
                .iter()
                .copied()
                .eq(expected.encode_utf16()))
        .then_some(window)
    }
}

fn client_size(window: HWND) -> Option<(i32, i32)> {
    let mut r = RECT::default();
    // SAFETY: only the checked frame is queried on its owning thread.
    (unsafe { GetClientRect(window, &mut r) } != 0 && r.right > 0 && r.bottom > 0)
        .then_some((r.right, r.bottom))
}

/// Scope only geometry queries to the verified frame's awareness. Drop this
/// before SetWindowRgn, message delivery or any other vendor callback.
pub(super) struct FrameSpace {
    pub(super) pixels: surface::FramePixels,
    previous: DPI_AWARENESS_CONTEXT,
}

impl FrameSpace {
    pub(super) fn enter(frame: HWND, physical: (i32, i32)) -> Option<Self> {
        let mut space = Self {
            pixels: surface::FramePixels::new(physical, physical)?,
            previous: null_mut(),
        };
        // SAFETY: both callers checked this worker's root and physical extent.
        unsafe {
            let context = GetWindowDpiAwarenessContext(frame);
            if context.is_null() {
                return None;
            }
            if AreDpiAwarenessContextsEqual(context, DPI_AWARENESS_CONTEXT_UNAWARE) != 0 {
                if GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext())
                    != DPI_AWARENESS_PER_MONITOR_AWARE
                {
                    return None;
                }
                space.previous = SetThreadDpiAwarenessContext(context);
                if space.previous.is_null() {
                    return None;
                }
                space.pixels = surface::FramePixels::new(physical, client_size(frame)?)?;
            }
        }
        Some(space)
    }

    pub(super) fn virtualized(&self) -> bool {
        !self.previous.is_null()
    }
}

impl Drop for FrameSpace {
    fn drop(&mut self) {
        if self.virtualized() {
            // SAFETY: restore the context returned on this same UI thread.
            unsafe { SetThreadDpiAwarenessContext(self.previous) };
        }
    }
}

fn set(window: HWND, index: i32, value: isize) -> bool {
    // SAFETY: only change styles on the instance's checked, worker-owned frame.
    unsafe {
        SetLastError(0);
        SetWindowLongPtrW(window, index, value) != 0 || GetLastError() == 0
    }
}

fn visibility(window: HWND, visible: bool) -> bool {
    // SAFETY: keep the worker frame's Z order without activating it.
    let flag = if visible {
        SWP_SHOWWINDOW
    } else {
        SWP_HIDEWINDOW
    };
    unsafe {
        (IsWindowVisible(window) != 0) == visible
            || SetWindowPos(
                window,
                null_mut(),
                0,
                0,
                0,
                0,
                POSITION | SWP_NOSIZE | SWP_NOMOVE | flag,
            ) != 0
                && (IsWindowVisible(window) != 0) == visible
    }
}

pub(super) type Placement = super::super::Frame<Popup>;

pub(super) struct Popup {
    frame: HWND,
    studio: Studio,
    surface: EditorSurface,
    original: WINDOWPLACEMENT,
    style: u32,
    extended: u32,
    client: (u32, u32),
    negotiated: Option<Negotiation>,
    capture: Option<Capture>,
    direct: Option<Direct>,
    cloaked: bool,
    relay: Relay,
    handoff: Handoff,
    restoring: bool,
}

impl Placement {
    pub(super) fn present(&self, instance: &Instance) -> bool {
        let Some(window) = frame(instance) else {
            return false;
        };
        if matches!(self, Self::Standalone) {
            // SAFETY: explicit standalone opens retain their normal activation.
            unsafe {
                ShowWindow(window, SW_SHOW);
                return frame(instance) == Some(window) && IsWindowVisible(window) != 0;
            }
        }
        true
    }

    pub(super) fn before_close(&mut self, instance: &Instance) {
        // Release held input on the verified child hierarchy while it still
        // exists. Closing must never reveal the standalone frame.
        if let Self::Attached(popup) = self {
            popup.suspend(instance);
        }
        *self = Self::Standalone;
    }

    pub(super) fn close(&mut self, instance: &mut Instance) -> Result<(), String> {
        // Only CLAP has a separate hide/show contract. Cancelled launches,
        // partial restores and teardown must destroy the view unconditionally.
        let reusable = matches!(instance, Instance::Clap(_))
            && match self {
                Self::Standalone => frame(instance).is_some_and(|window| {
                    visibility(window, false) && frame(instance) == Some(window)
                }),
                Self::Attached(popup) if !popup.restoring => {
                    popup.detach(instance, Detach::Close).is_ok()
                }
                _ => false,
            };
        if reusable && let Instance::Clap(clap) = instance {
            *self = Self::Standalone;
            clap.hide_editor();
            return Ok(());
        }
        self.before_close(instance);
        instance.editor("close")
    }

    pub(super) fn metrics(&self, instance: &Instance) -> Option<EditorMetrics> {
        let window = frame(instance)?;
        let (width, height) = client_size(window)?;
        let negotiated = self
            .attached()
            .filter(|p| p.frame == window)
            .and_then(|p| p.negotiated);
        // SAFETY: the worker owns this frame. An embedded view follows the
        // verified desktop DPI independently of its capture source.
        let metrics = EditorMetrics {
            width: width as u32,
            height: height as u32,
            dpi: negotiated.map_or_else(|| unsafe { GetDpiForWindow(window) }, |n| n.dpi),
            scale: negotiated.map_or(1., |n| n.zoom),
            scale_status: negotiated.map_or(ScaleStatus::Unrequested, |n| n.status),
        };
        metrics.is_valid().then_some(metrics)
    }

    pub(super) fn hidden(&self) -> bool {
        // SAFETY: visibility queries also fail closed for destroyed windows.
        self.hidden_if(|p| {
            p.restoring || !p.surface.visible || unsafe { IsWindowVisible(p.frame) == 0 }
        })
    }

    pub(super) fn place(
        &mut self,
        instance: &mut Instance,
        pid: u32,
        surface: Option<EditorSurface>,
    ) -> Result<(), &'static str> {
        if pid == 0
            || pid == std::process::id()
            || self.attached().is_some_and(|p| p.studio.pid != pid)
        {
            return Err("Invalid editor desktop process.");
        }
        let Some(surface) = surface else {
            return self.restore(instance);
        };
        if !surface.ready_for_worker() {
            return Err("Invalid editor surface.");
        }
        if self.attached().is_some_and(|p| p.restoring) {
            self.restore(instance)?;
        }
        if self.wait_for_visible(surface.visible) {
            return Ok(());
        }
        if let Self::Attached(popup) = self {
            popup.surface = surface;
        } else {
            let mut popup = match Popup::capture(instance, pid, surface) {
                Ok(popup) => popup,
                Err(error) => {
                    self.restore(instance)?;
                    return Err(error);
                }
            };
            let attached = popup.attach(instance);
            *self = Self::Attached(popup);
            if !attached {
                self.restore(instance)?;
                return Err(UNAVAILABLE);
            }
        }
        self.refresh(instance)
    }

    fn restore(&mut self, instance: &mut Instance) -> Result<(), &'static str> {
        match self {
            Self::Standalone => return Ok(()),
            Self::AwaitingSurface => {
                let window = frame(instance).ok_or(LOST)?;
                if !visibility(window, true) || frame(instance) != Some(window) {
                    return Err(RESTORE_FAILED);
                }
            }
            Self::Attached(popup) => {
                let result = popup.detach(instance, Detach::Restore);
                if result.is_ok() || frame(instance) != Some(popup.frame) {
                    *self = Self::Standalone;
                }
                return result;
            }
        }
        *self = Self::Standalone;
        Ok(())
    }

    pub(super) fn refresh(&mut self, instance: &mut Instance) -> Result<(), &'static str> {
        let Self::Attached(popup) = self else {
            return Ok(());
        };
        // Preserve the saved placement for an explicit retry after a partial
        // restore. The engine has already revoked the old placement slot.
        if popup.restoring {
            return Ok(());
        }
        let same = frame(instance) == Some(popup.frame);
        let owner = (same && popup.verified())
            .then(|| info(popup.studio.hwnd))
            .flatten();
        match surface::plan(popup.surface, same, owner.as_ref()) {
            Plan::Forget => {
                *self = Self::Standalone;
                return Err(LOST);
            }
            Plan::Restore => {}
            Plan::Hide => {
                popup.handoff.hide();
                if popup.suspend(instance) {
                    return Ok(());
                }
            }
            plan @ Plan::Show { .. } => {
                if popup.show(instance, plan) {
                    return Ok(());
                }
            }
        }
        self.restore(instance)?;
        Err(UNAVAILABLE)
    }
}

impl Popup {
    fn capture(
        instance: &Instance,
        pid: u32,
        surface: EditorSurface,
    ) -> Result<Self, &'static str> {
        let frame = frame(instance).ok_or(UNAVAILABLE)?;
        let studio = find_studio(pid).ok_or(UNAVAILABLE)?;
        let mut original = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let mut client = RECT::default();
        let details = info(frame).ok_or(UNAVAILABLE)?;
        // SAFETY: preserve an ordinary, unowned frame. Never overwrite a
        // vendor-defined window region, owner or always-on-top policy.
        unsafe {
            if !GetWindow(frame, GW_OWNER).is_null()
                || details.dwStyle & WS_POPUP != 0
                || details.dwExStyle & WS_EX_TOPMOST != 0
                || GetWindowRgnBox(frame, &mut RECT::default()) != RGN_ERROR
                || GetWindowPlacement(frame, &mut original) == 0
                || GetClientRect(frame, &mut client) == 0
                || client.right <= 0
                || client.bottom <= 0
            {
                return Err(UNAVAILABLE);
            }
        }
        Ok(Self {
            frame,
            studio,
            surface,
            original,
            style: details.dwStyle,
            extended: details.dwExStyle,
            client: (client.right as u32, client.bottom as u32),
            negotiated: None,
            capture: None,
            direct: Direct::detect(frame),
            cloaked: false,
            relay: Relay::default(),
            handoff: Handoff::default(),
            restoring: false,
        })
    }

    fn attach(&mut self, instance: &Instance) -> bool {
        let (_, popup) = surface::styles(self.style);
        if !visibility(self.frame, false)
            || frame(instance) != Some(self.frame)
            || !studio(self.studio.hwnd, self.studio.pid)
        {
            return false;
        }
        let extended = if self.direct.is_some() {
            surface::direct_style(self.extended)
        } else {
            self.cloaked = capture::cloak(self.frame, true);
            if !self.cloaked {
                return false;
            }
            surface::capture_style(self.extended)
        };
        // SAFETY: the worker replaces only the non-client chrome on its own
        // top-level window. The vendor's original child hierarchy stays intact.
        unsafe {
            set(self.frame, GWL_EXSTYLE, extended as isize)
                && frame(instance) == Some(self.frame)
                && set(self.frame, GWL_STYLE, popup as isize)
                && frame(instance) == Some(self.frame)
                && SetWindowPos(
                    self.frame,
                    null_mut(),
                    0,
                    0,
                    self.client.0 as i32,
                    self.client.1 as i32,
                    POSITION | SWP_NOMOVE | SWP_FRAMECHANGED,
                ) != 0
        }
    }

    fn suspend(&mut self, instance: &Instance) -> bool {
        if let Some(direct) = &mut self.direct {
            return direct.suspend(instance, self.frame, &mut self.handoff);
        }
        surface::suspend_capture(&mut self.capture, &mut self.handoff, |c| {
            c.pause();
            (c.key, c.channel.closed())
        });
        let window = self.frame;
        cancel_input(
            || frame(instance) == Some(window),
            || self.relay.cancel(window),
        )
    }

    fn verified(&self) -> bool {
        if self.direct.is_none() {
            return self.studio.verifies(self.frame);
        }
        // SAFETY: refresh has checked this worker's own root window.
        studio(self.studio.hwnd, self.studio.pid)
            && unsafe {
                let flags = GetWindowLongW(self.frame, GWL_EXSTYLE) as u32;
                GetWindow(self.frame, GW_OWNER).is_null()
                    && flags & WS_EX_TOPMOST == 0
                    && flags == surface::direct_style(flags)
            }
    }

    fn show(&mut self, instance: &mut Instance, plan: Plan) -> bool {
        // SAFETY: refresh verified the desktop and the worker's own popup.
        let dpi = unsafe { GetDpiForWindow(self.studio.hwnd) };
        if dpi == 0 {
            return false;
        }
        self.negotiated = Some(Negotiation::update(
            self.negotiated,
            dpi,
            self.surface.scale,
            |dpi, zoom| match instance {
                Instance::Vst2(_) => ScaleStatus::Unsupported,
                Instance::Vst3(i) => i.scale_editor(dpi, zoom),
                Instance::Clap(i) => i.scale_editor(dpi, zoom),
            },
        ));
        // A scale refusal leaves a usable view. Only a lost frame or failed
        // placement should restore the independent window.
        if frame(instance) != Some(self.frame) {
            return false;
        }
        let Some(key) = self.surface.stream.filter(|s| s.valid()) else {
            return false;
        };
        if self.direct.is_some() {
            return self.show_direct(instance, plan, key);
        }
        // Never reposition the source under the desktop or park it off-screen.
        // The visible wrapper moves and clips entirely within the egui layer.
        if !show_cloaked(
            self.cloaked,
            || visibility(self.frame, true),
            || capture::cloaked(self.frame),
        ) || frame(instance) != Some(self.frame)
        {
            return false;
        }
        let size_matches = client_size(self.frame) == Some((key.width as i32, key.height as i32));
        let current = self.capture.as_ref().map(|c| (c.key, c.channel.closed()));
        match self
            .handoff
            .select(Instant::now(), key, size_matches, current)
        {
            Binding::Restore => return false,
            Binding::Wait => return self.suspend(instance),
            Binding::Start => {
                if !self.suspend(instance) {
                    return false;
                }
                // Signal retirement before trying to acquire another permit.
                self.capture = None;
                match Capture::start(self.frame, self.studio.pid, key) {
                    Ok(capture) => self.capture = Some(capture),
                    Err(StartError::Missing) => {
                        self.handoff.missing(key);
                        return true;
                    }
                    Err(StartError::Busy) => return true,
                    Err(StartError::Spawn) => return false,
                }
            }
            Binding::Use => {}
        }
        let Some(capture) = &mut self.capture else {
            return false;
        };
        let health = capture.resume();
        // A desktop resize can race setup or a driver failure. Retirement of
        // this mapping takes precedence over errors from its capture thread.
        if capture.channel.closed() {
            return self.suspend(instance);
        }
        match health {
            Health::Starting => true,
            Health::Failed => false,
            Health::Ready => {
                self.handoff.ready();
                // A failed DPI conversion cancels the batch and restores the
                // independent window through the normal placement failure path.
                self.relay
                    .pump(self.frame, self.studio, capture)
                    .is_some_and(|sent| !sent || capture.interact())
            }
        }
    }

    fn detach(&mut self, instance: &mut Instance, mode: Detach) -> Result<(), &'static str> {
        self.restoring = true;
        self.negotiated = None;
        if !self.suspend(instance) {
            return Err(LOST);
        }
        self.capture = None;
        let mut original = self.original;
        original.showCmd = mode.show_command(original.showCmd);
        let style = surface::styles(self.style).0;
        // SAFETY: undo every step even after partial attachment failure. The
        // placement uses workspace coordinates, as required by SetWindowPlacement.
        unsafe {
            let mut ok = visibility(self.frame, false);
            if frame(instance) != Some(self.frame) {
                return Err(LOST);
            }
            if let Some(direct) = &mut self.direct {
                ok &= direct.clear_region(self.frame);
                if frame(instance) != Some(self.frame) {
                    return Err(LOST);
                }
            }
            // Restore the original shell and activation flags while hidden,
            // before interpreting the saved placement in workspace coordinates.
            ok &= set(self.frame, GWL_EXSTYLE, self.extended as isize);
            if frame(instance) != Some(self.frame) {
                return Err(LOST);
            }
            ok &= set(self.frame, GWL_STYLE, style as isize);
            if frame(instance) != Some(self.frame) {
                return Err(LOST);
            }
            ok &= SetWindowPos(
                self.frame,
                null_mut(),
                0,
                0,
                0,
                0,
                POSITION | SWP_NOSIZE | SWP_NOMOVE | SWP_FRAMECHANGED,
            ) != 0;
            if frame(instance) != Some(self.frame) {
                return Err(LOST);
            }
            ok &= SetWindowPlacement(self.frame, &original) != 0;
            if frame(instance) != Some(self.frame) {
                return Err(LOST);
            }
            if mode == Detach::Close {
                // Drop capture and cloak. Keep the parent
                // invisible even if a vendor callback refuses to hide its view.
                return (ok
                    && IsWindowVisible(self.frame) == 0
                    && GetWindow(self.frame, GW_OWNER).is_null()
                    && GetWindowLongW(self.frame, GWL_EXSTYLE) as u32 == self.extended
                    && GetWindowLongW(self.frame, GWL_STYLE) as u32 == style
                    && capture::cloak(self.frame, false)
                    && frame(instance) == Some(self.frame))
                .then_some(())
                .ok_or(RESTORE_FAILED);
            }
            ok &= match instance {
                // sizeWindow may have changed the vendor's fixed size while docked.
                Instance::Vst2(i) => i.restore_editor_size(),
                Instance::Clap(i) => i.fit_editor(self.client.0, self.client.1),
                Instance::Vst3(i) => {
                    i.scale_editor(GetDpiForWindow(self.frame), 1.);
                    frame(instance) == Some(self.frame)
                }
            };
            // Keep the popup cloaked through placement and vendor resizing.
            // Verify the result even when every Win32 call reported success.
            ok &= reveal_window(
                || frame(instance) == Some(self.frame),
                || {
                    if self.cloaked {
                        capture::cloak(self.frame, false);
                    }
                    if IsWindowVisible(self.frame) == 0 || IsIconic(self.frame) != 0 {
                        ShowWindow(self.frame, SW_SHOWNOACTIVATE);
                    }
                },
                || {
                    IsWindowVisible(self.frame) != 0
                        && IsIconic(self.frame) == 0
                        && GetWindow(self.frame, GW_OWNER).is_null()
                        && GetWindowLongW(self.frame, GWL_EXSTYLE) as u32 == self.extended
                        && surface::styles(GetWindowLongW(self.frame, GWL_STYLE) as u32).0 == style
                        && (!self.cloaked || capture::cloaked(self.frame) == Some(false))
                        && client_size(self.frame).is_some()
                },
            );
            if frame(instance) != Some(self.frame) {
                return Err(LOST);
            }
            if !ok {
                return Err(RESTORE_FAILED);
            }
        }
        Ok(())
    }
}

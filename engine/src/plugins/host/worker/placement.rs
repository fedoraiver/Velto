//! Only the worker UI thread borrows these handles. The studio is an owner,
//! never a parent of a plug-in child or a target for writes.
use super::{
    Instance,
    surface::{self, Negotiation, Plan},
};
use std::ptr::{from_mut, null_mut};
use velto_protocol::editor_surface::{EditorMetrics, EditorSurface, ScaleStatus};
use windows_sys::Win32::{
    Foundation::{GetLastError, HWND, LPARAM, RECT, SetLastError},
    Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, GetWindowRgnBox, RGN_DIFF, RGN_ERROR, SetWindowRgn,
    },
    System::Threading::GetCurrentThreadId,
    UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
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

fn find_studio(pid: u32) -> Option<HWND> {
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
    (ok != 0 && !search.window.is_null()).then_some(search.window)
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

fn set(window: HWND, index: i32, value: isize) -> bool {
    // SAFETY: only applied to the instance's checked, worker-owned top-level
    // frame. For a top-level window GWLP_HWNDPARENT changes its owner.
    unsafe {
        SetLastError(0);
        SetWindowLongPtrW(window, index, value) != 0 || GetLastError() == 0
    }
}

fn visibility(window: HWND, visible: bool) -> bool {
    // SAFETY: only called for a live worker frame. Keep Windows' owned-popup
    // Z order without activating the editor or lifting the studio.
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
    }
}

pub(super) type Placement = super::super::Frame<Popup>;

pub(super) struct Popup {
    frame: HWND,
    owner: HWND,
    pid: u32,
    surface: EditorSurface,
    original: WINDOWPLACEMENT,
    style: u32,
    client: (u32, u32),
    negotiated: Option<Negotiation>,
    clip: Option<Clip>,
}

type Edges = (i32, i32, i32, i32);

struct Clip {
    bounds: Edges,
    holes: Vec<Edges>,
}

impl Clip {
    fn apply(&self, window: HWND) -> bool {
        let (left, top, right, bottom) = self.bounds;
        // SAFETY: the worker owns this checked popup. Build the full difference
        // before installing it, so even a failed subtraction cannot expose a menu.
        unsafe {
            let region = CreateRectRgn(left, top, right, bottom);
            if region.is_null() {
                return false;
            }
            let complete = self.holes.iter().all(|&(l, t, r, b)| {
                let hole = CreateRectRgn(l, t, r, b);
                if hole.is_null() {
                    return false;
                }
                let result = CombineRgn(region, region, hole, RGN_DIFF);
                DeleteObject(hole);
                result != RGN_ERROR
            });
            // Windows takes ownership of the final region only on success.
            if !complete || SetWindowRgn(window, region, 1) == 0 {
                DeleteObject(region);
                return false;
            }
            true
        }
    }
}

impl Placement {
    pub(super) fn present(&self, instance: &Instance) -> bool {
        let Some(window) = frame(instance) else {
            return false;
        };
        if matches!(self, Self::Standalone) {
            // SAFETY: explicit standalone opens retain their normal activation.
            unsafe { ShowWindow(window, SW_SHOW) };
        }
        true
    }

    pub(super) fn metrics(&self, instance: &Instance) -> Option<EditorMetrics> {
        let window = frame(instance)?;
        let (width, height) = client_size(window)?;
        let negotiated = self
            .attached()
            .filter(|p| p.frame == window)
            .and_then(|p| p.negotiated);
        // SAFETY: the worker owns this frame. An embedded view follows the
        // verified desktop DPI even if most of its scrolled area is offscreen.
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
        self.hidden_if(|p| !p.surface.visible || unsafe { IsWindowVisible(p.frame) == 0 })
    }

    pub(super) fn place(
        &mut self,
        instance: &mut Instance,
        pid: u32,
        surface: Option<EditorSurface>,
    ) -> Result<(), &'static str> {
        if pid == 0 || pid == std::process::id() || self.attached().is_some_and(|p| p.pid != pid) {
            return Err("Invalid editor desktop process.");
        }
        let Some(surface) = surface else {
            return self.restore(instance);
        };
        if !surface.is_valid() {
            return Err("Invalid editor surface.");
        }
        if self.wait_for_visible(surface.visible) {
            return Ok(());
        }
        if let Self::Attached(popup) = self {
            popup.surface = surface;
        } else {
            let popup = match Popup::capture(instance, pid, surface) {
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
                if !visibility(frame(instance).ok_or(LOST)?, true) {
                    return Err(RESTORE_FAILED);
                }
            }
            Self::Attached(popup) => {
                let result = popup.restore(instance);
                *self = Self::Standalone;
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
        let same = frame(instance) == Some(popup.frame);
        // SAFETY: GW_OWNER is read on our own top-level popup.
        let owner = (same
            && unsafe { GetWindow(popup.frame, GW_OWNER) } == popup.owner
            && studio(popup.owner, popup.pid))
        .then(|| info(popup.owner))
        .flatten();
        match surface::plan(popup.surface, same, owner.as_ref()) {
            Plan::Forget => {
                *self = Self::Standalone;
                return Err(LOST);
            }
            Plan::Restore => {}
            Plan::Hide => {
                if visibility(popup.frame, false) {
                    return Ok(());
                }
            }
            Plan::Show {
                x,
                y,
                width,
                height,
            } => {
                if popup.show(instance, x, y, width, height) {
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
        let owner = find_studio(pid).ok_or(UNAVAILABLE)?;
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
            owner,
            pid,
            surface,
            original,
            style: details.dwStyle,
            client: (client.right as u32, client.bottom as u32),
            negotiated: None,
            clip: None,
        })
    }

    fn attach(&self, instance: &Instance) -> bool {
        let (_, popup) = surface::styles(self.style);
        // SAFETY: the worker replaces only the non-client chrome on its own
        // top-level window. The vendor's original child hierarchy stays intact.
        unsafe {
            visibility(self.frame, false)
                && frame(instance) == Some(self.frame)
                && studio(self.owner, self.pid)
                && set(self.frame, GWLP_HWNDPARENT, self.owner as isize)
                && set(self.frame, GWL_STYLE, popup as isize)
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

    fn show(&mut self, instance: &mut Instance, x: i32, y: i32, width: i32, height: i32) -> bool {
        // SAFETY: refresh verified the desktop and the worker's own popup.
        let dpi = unsafe { GetDpiForWindow(self.owner) };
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
        let Some(current) = info(self.frame) else {
            return false;
        };
        let Some(viewport) = client_size(self.frame)
            .and_then(|client| surface::viewport(self.surface, client, x, y, width, height))
        else {
            return false;
        };
        let (x, y) = viewport.origin;
        // Compare in frame coordinates. Moving a popup need not rebuild its
        // region, but opening or dismissing a menu at the same position must.
        let holes = || self.surface.client_occlusions(viewport.clip);
        if self.clip.as_ref().is_none_or(|clip| {
            clip.bounds != viewport.clip || !clip.holes.iter().copied().eq(holes())
        }) {
            let clip = Clip {
                bounds: viewport.clip,
                holes: holes().collect(),
            };
            if !clip.apply(self.frame) {
                return false;
            }
            self.clip = Some(clip);
        }
        // SAFETY: the checked frame now clips both painting and hit testing.
        unsafe {
            if (current.rcWindow.left, current.rcWindow.top) != (x, y)
                && SetWindowPos(self.frame, null_mut(), x, y, 0, 0, POSITION | SWP_NOSIZE) == 0
            {
                return false;
            }
            visibility(self.frame, true)
        }
    }

    fn restore(&self, instance: &mut Instance) -> Result<(), &'static str> {
        if frame(instance) != Some(self.frame) {
            return Err(LOST);
        }
        let mut original = self.original;
        if original.showCmd == SW_SHOWNORMAL as u32 || original.showCmd == SW_HIDE as u32 {
            original.showCmd = SW_SHOWNOACTIVATE as u32;
        }
        // SAFETY: undo every step even after partial attachment failure. The
        // placement uses workspace coordinates, as required by SetWindowPlacement.
        unsafe {
            let mut ok = visibility(self.frame, false);
            if frame(instance) != Some(self.frame) {
                return Err(LOST);
            }
            ok &= set(self.frame, GWLP_HWNDPARENT, 0);
            ok &= set(
                self.frame,
                GWL_STYLE,
                surface::styles(self.style).0 as isize,
            );
            if self.clip.is_some() {
                ok &= SetWindowRgn(self.frame, null_mut(), 1) != 0;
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
            ok &= SetWindowPlacement(self.frame, &original) != 0;
            ok &= match instance {
                // sizeWindow may have changed the vendor's fixed size while docked.
                Instance::Vst2(i) => i.restore_editor_size(),
                Instance::Clap(i) => i.fit_editor(self.client.0, self.client.1),
                Instance::Vst3(i) => {
                    i.scale_editor(GetDpiForWindow(self.frame), 1.);
                    frame(instance) == Some(self.frame)
                }
            };
            if !ok {
                ShowWindow(self.frame, SW_SHOWNOACTIVATE);
                return Err(RESTORE_FAILED);
            }
        }
        Ok(())
    }
}

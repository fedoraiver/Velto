//! Capture only a top-level window selected on its owning UI thread.
//! The MTA, frame pool and D3D11 device are private to each capture.
#[path = "region.rs"]
mod region;
pub use region::Region;

use std::sync::{
    Arc,
    atomic::{
        AtomicBool, AtomicU8,
        Ordering::{AcqRel, Acquire, Release},
    },
};
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus,
    Win32::{
        Foundation::{E_FAIL, HMODULE, HWND},
        Graphics::{Direct3D::D3D_DRIVER_TYPE_HARDWARE, Direct3D11::*, Dxgi::IDXGIDevice},
        System::WinRT::{
            Direct3D11::CreateDirect3D11DeviceFromDXGIDevice,
            Graphics::Capture::IGraphicsCaptureItemInterop, *,
        },
    },
    core::{Error, Interface, Result, factory},
};
use windows_sys::Win32::{
    System::Threading::GetCurrentThreadId,
    UI::{Input::Ime::*, WindowsAndMessaging::*},
};

/// Both processes use the same monotonic clock, including across suspend.
pub fn tick_ms() -> u64 {
    // SAFETY: this reads system uptime and takes no pointers.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

const NEW: u8 = 0;
const PENDING: u8 = 1;
const ALLOWED: u8 = 2;
const DEFAULT_BORDER: u8 = 3;

// One consent request per worker. Never keep an HWND or a session alive
// through the permission dialog. Windows still owns the final border policy.
static BORDER: AtomicU8 = AtomicU8::new(NEW);

fn request_borderless() {
    if BORDER
        .compare_exchange(NEW, PENDING, AcqRel, Acquire)
        .is_err()
    {
        return;
    }
    let result = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless)
        .and_then(|access| {
            access.when(|status| {
                BORDER.store(
                    if matches!(status, Ok(AppCapabilityAccessStatus::Allowed)) {
                        ALLOWED
                    } else {
                        DEFAULT_BORDER
                    },
                    Release,
                );
            })
        });
    if result.is_err() {
        BORDER.store(DEFAULT_BORDER, Release);
    }
}

#[derive(Default)]
struct BorderPolicy(bool);

impl BorderPolicy {
    fn update(&mut self, access: u8, remove: impl FnOnce() -> Result<()>) {
        if !self.0 && access == ALLOWED {
            self.0 = true;
            // Older builds, policy, or a concurrent capture may require a
            // border. Leave the OS default in place if the request fails.
            let _ = remove();
        }
    }
}

#[test]
fn borderless_requires_consent_and_never_retries_a_refused_setter() {
    let mut policy = BorderPolicy::default();
    for state in [NEW, PENDING, DEFAULT_BORDER] {
        policy.update(state, || panic!("no permission"));
    }
    let mut attempts = 0;
    policy.update(ALLOWED, || {
        attempts += 1;
        Err(fail())
    });
    policy.update(ALLOWED, || panic!("already tried"));
    let mut next = BorderPolicy::default();
    next.update(ALLOWED, || {
        attempts += 1;
        Ok(())
    });
    next.update(ALLOWED, || panic!("already applied"));
    assert_eq!(attempts, 2);
}

fn fail() -> Error {
    Error::from(E_FAIL)
}

fn on_drop<F: FnOnce()>(f: F) -> impl Drop {
    struct Guard<F: FnOnce()>(Option<F>);
    impl<F: FnOnce()> Drop for Guard<F> {
        fn drop(&mut self) {
            if let Some(f) = self.0.take() {
                f();
            }
        }
    }
    Guard(Some(f))
}

/// A window identity. Never accept the handle or thread ID from a peer.
#[derive(Clone, Copy)]
pub struct Source {
    handle: usize,
    owner: u32,
}

impl Source {
    pub fn current(handle: usize) -> Option<Self> {
        // SAFETY: no pointer arguments. The next check validates ownership.
        let source = Self {
            handle,
            owner: unsafe { GetCurrentThreadId() },
        };
        source.valid().then_some(source)
    }

    pub fn valid(self) -> bool {
        let mut pid = 0;
        let hwnd = self.handle as windows_sys::Win32::Foundation::HWND;
        // SAFETY: only query window metadata, without sending any messages.
        unsafe {
            !hwnd.is_null()
                && GetWindowThreadProcessId(hwnd, &mut pid) == self.owner
                && pid == std::process::id()
                && GetAncestor(hwnd, GA_ROOT) == hwnd
                && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CHILD == 0
        }
    }

    /// Run on a dedicated capture thread. Dropping the callback's resources
    /// and closing every WinRT object precedes apartment teardown.
    pub fn capture(
        self,
        [width, height]: [u32; 2],
        live: impl Fn() -> bool,
        failed: &Arc<AtomicBool>,
        consume: impl FnOnce(
            &ID3D11Device,
            &ID3D11DeviceContext,
            &IDXGIDevice,
            &Direct3D11CaptureFramePool,
            SizeInt32,
            &mut dyn FnMut(),
        ) -> Result<()>,
    ) -> Result<()> {
        if !(1..=16384).contains(&width)
            || !(1..=16384).contains(&height)
            || width * height > 16_777_216
        {
            return Err(fail());
        }
        // SAFETY: the guard balances initialization on this same thread.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
        let _apartment = on_drop(|| unsafe { RoUninitialize() });
        let hwnd = HWND(self.handle as _);
        if !live() || !GraphicsCaptureSession::IsSupported()? || !self.valid() {
            return Err(fail());
        }
        let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        // SAFETY: the HWND was selected by the worker from the approved instance,
        // not supplied by the desktop. Recheck after binding the capture item.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd)? };
        if !live() || !self.valid() {
            return Err(fail());
        }
        let gone = failed.clone();
        let token = item.Closed(&TypedEventHandler::new(move |_, _| {
            gone.store(true, Release);
            Ok(())
        }))?;
        let _closed = on_drop(|| {
            let _ = item.RemoveClosed(token);
        });

        let size = SizeInt32 {
            Width: width as i32,
            Height: height as i32,
        };
        let (mut device, mut context) = (None, None);
        // SAFETY: D3D owns the returned device and context on success.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?
        };
        let device = device.ok_or_else(fail)?;
        let context = context.ok_or_else(fail)?;
        let dxgi: IDXGIDevice = device.cast()?;
        // SAFETY: wrap our own live DXGI device.
        let capture_device: IDirect3DDevice =
            unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;
        let _device = on_drop(|| {
            let _ = capture_device.Close();
        });
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &capture_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )?;
        let _pool = on_drop(|| {
            let _ = pool.Close();
        });
        let session = pool.CreateCaptureSession(&item)?;
        let _session = on_drop(|| {
            let _ = session.Close();
        });
        session.SetIsCursorCaptureEnabled(false)?;
        if !live() || failed.load(Acquire) || !self.valid() {
            return Err(fail());
        }
        // The callback only changes the permission flag. Set the property on
        // the capture MTA, whether consent arrives now or after StartCapture.
        let mut policy = BorderPolicy::default();
        let mut refresh_border =
            || policy.update(BORDER.load(Acquire), || session.SetIsBorderRequired(false));
        if session.IsBorderRequired().is_ok() {
            request_borderless();
            refresh_border();
        }
        if !live() || failed.load(Acquire) || !self.valid() {
            return Err(fail());
        }
        session.StartCapture()?;

        consume(&device, &context, &dxgi, &pool, size, &mut refresh_border)
    }
}

/// Only an owned foreground popup belongs to this editor. A modal loop or IME
/// composition may not transfer activation away from the editor at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interaction {
    Idle,
    Captured,
    Popup,
    Composing,
}

impl Source {
    /// Menus may outlive a switch to another desktop application.
    pub fn foreground(self) -> bool {
        let root = self.handle as windows_sys::Win32::Foundation::HWND;
        // SAFETY: both are read-only queries on borrowed handles.
        unsafe {
            let active = GetForegroundWindow();
            self.valid() && !active.is_null() && GetAncestor(active, GA_ROOTOWNER) == root
        }
    }

    /// Inspect only the calling UI thread. No text, keystrokes or foreign
    /// window titles are queried, including when checking the IME.
    pub fn interaction(self) -> Option<Interaction> {
        let root = self.handle as windows_sys::Win32::Foundation::HWND;
        let mut gui = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the thread owns root. Borrow the IME context only to
        // query its byte count, balancing every successful acquisition.
        unsafe {
            if self.owner != GetCurrentThreadId()
                || !self.valid()
                || GetGUIThreadInfo(self.owner, &mut gui) == 0
            {
                return None;
            }
            let ours = |h: windows_sys::Win32::Foundation::HWND| {
                !h.is_null() && GetAncestor(h, GA_ROOTOWNER) == root
            };
            let active = GetForegroundWindow();
            if (active != root && ours(active))
                || ours(gui.hwndMenuOwner)
                || (ours(gui.hwndActive)
                    && gui.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE | GUI_SYSTEMMENUMODE) != 0)
            {
                return Some(Interaction::Popup);
            }
            if ours(gui.hwndCapture) {
                return Some(Interaction::Captured);
            }
            if ours(gui.hwndFocus) {
                let himc = ImmGetContext(gui.hwndFocus);
                if !himc.is_null() {
                    let composing =
                        ImmGetCompositionStringW(himc, GCS_COMPSTR, std::ptr::null_mut(), 0) > 0;
                    ImmReleaseContext(gui.hwndFocus, himc);
                    if composing {
                        return Some(Interaction::Composing);
                    }
                }
            }
        }
        Some(Interaction::Idle)
    }
}

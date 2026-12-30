//! Capture only our verified frame. WGC, D3D and readback live on a private
//! MTA, never the plug-in message pump or the realtime processing thread.
use std::{
    sync::{
        Arc,
        atomic::{
            AtomicBool,
            Ordering::{Acquire, Release},
        },
    },
    thread,
    time::{Duration, Instant},
};
use velto_local::editor::Mailbox;
use velto_protocol::editor_surface::EditorStream;
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::*,
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HMODULE, HWND},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice},
        },
        System::WinRT::{
            Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
            Graphics::Capture::IGraphicsCaptureItemInterop,
            *,
        },
    },
    core::{Interface, Result, factory},
};
use windows_sys::Win32::{Graphics::Dwm::*, UI::WindowsAndMessaging::GetWindowThreadProcessId};

pub(super) fn cloak(hwnd: *mut std::ffi::c_void, on: bool) -> bool {
    let value = i32::from(on);
    // SAFETY: hwnd is the validated worker frame. The attribute accepts a BOOL.
    unsafe { DwmSetWindowAttribute(hwnd, DWMWA_CLOAK as u32, (&raw const value).cast(), 4) >= 0 }
}

pub(super) fn cloaked(hwnd: *mut std::ffi::c_void) -> bool {
    let mut flags = 0u32;
    // SAFETY: the result is a DWORD bitmask. Only the application's own cloak counts.
    unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut flags).cast(), 4) >= 0
            && flags & 1 != 0
    }
}

#[derive(Default)]
struct State {
    stop: AtomicBool,
    paused: AtomicBool,
    failed: AtomicBool,
}

pub(super) struct Capture {
    pub key: EditorStream,
    pub channel: Arc<Mailbox>,
    state: Arc<State>,
    watch: super::surface::FrameWatch,
}

impl Capture {
    pub fn start(frame: *mut std::ffi::c_void, pid: u32, key: EditorStream) -> Option<Self> {
        let permit = super::surface::CapturePermit::acquire()?;
        let channel = Arc::new(Mailbox::connect(key.nonce, [key.width, key.height], pid)?);
        let state = Arc::<State>::default();
        let writer = channel.clone();
        let task = state.clone();
        let hwnd = frame as usize;
        thread::Builder::new()
            .name("editor-capture".into())
            .spawn(move || {
                let _permit = permit;
                let ok = std::panic::catch_unwind(|| {
                    // SAFETY: a fresh capture-only thread owns all WinRT objects.
                    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.ok()?;
                    let result = stream(HWND(hwnd as _), &writer, &task);
                    // SAFETY: stream has released the session, frame pool and device.
                    unsafe { RoUninitialize() };
                    result.ok()
                });
                if !matches!(ok, Ok(Some(()))) {
                    task.failed.store(true, Release);
                }
            })
            .ok()?;
        Some(Self {
            key,
            channel,
            state,
            watch: Default::default(),
        })
    }

    pub fn pause(&mut self) {
        self.watch = Default::default();
        if !self.state.paused.swap(true, Release) {
            self.channel.cancel();
        }
    }

    pub fn active(&self) -> bool {
        self.state.paused.store(false, Release);
        !self.state.failed.load(Acquire)
    }

    pub fn responsive(&mut self, interaction: bool) -> bool {
        self.watch
            .responsive(Instant::now(), self.channel.sequence(), interaction)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // Closing or resizing a view must never wait for a GPU driver.
        self.state.stop.store(true, Release);
    }
}

fn ours(hwnd: HWND) -> bool {
    let mut pid = 0;
    // SAFETY: no foreign HWND, desktop or monitor is ever selected.
    unsafe {
        GetWindowThreadProcessId(hwnd.0, &mut pid) != 0
            && pid == std::process::id()
            && cloaked(hwnd.0)
    }
}

fn stream(hwnd: HWND, channel: &Mailbox, state: &State) -> Result<()> {
    let fail = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
    if !GraphicsCaptureSession::IsSupported()? || !ours(hwnd) || state.stop.load(Acquire) {
        return Err(fail());
    }
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    // SAFETY: the HWND was selected by the worker from the approved instance,
    // not supplied by the desktop. Recheck after binding the capture item.
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd)? };
    if !ours(hwnd) {
        return Err(fail());
    }
    let [width, height] = channel.size();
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
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &capture_device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        2,
        size,
    )?;
    let session = pool.CreateCaptureSession(&item)?;
    let ready = Arc::<AtomicBool>::default();
    let signal = ready.clone();
    let callback = pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
        signal.store(true, Release);
        Ok(())
    }))?;
    let closed = Arc::<AtomicBool>::default();
    let gone = closed.clone();
    let closed_token = item.Closed(&TypedEventHandler::new(move |_, _| {
        gone.store(true, Release);
        Ok(())
    }))?;
    let result = (|| {
        session.SetIsCursorCaptureEnabled(false)?;
        session.StartCapture()?;
        let mut staging: Option<ID3D11Texture2D> = None;
        while !state.stop.load(Acquire) && !channel.closed() {
            if closed.load(Acquire) || !ours(hwnd) {
                return Err(fail());
            }
            if state.paused.load(Acquire) {
                thread::sleep(Duration::from_millis(30));
                continue;
            }
            if !ready.swap(false, Acquire) {
                thread::sleep(Duration::from_millis(4));
                continue;
            }
            let start = Instant::now();
            // FrameArrived can coalesce or race the second read. Never process a backlog.
            let Ok(mut frame) = pool.TryGetNextFrame() else {
                continue;
            };
            if let Ok(latest) = pool.TryGetNextFrame() {
                frame.Close()?;
                frame = latest;
            }
            let actual = frame.ContentSize()?;
            if actual.Width != size.Width || actual.Height != size.Height {
                // A new client size gets a new desktop-owned section and pool.
                frame.Close()?;
                thread::sleep(Duration::from_millis(16));
                continue;
            }
            let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
            // SAFETY: WGC owns the source until Close. The staging texture is
            // created once on this device and mapped only by this thread.
            unsafe {
                let source: ID3D11Texture2D = access.GetInterface()?;
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                source.GetDesc(&mut desc);
                if desc.Width != width
                    || desc.Height != height
                    || desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
                    || desc.ArraySize != 1
                    || desc.MipLevels != 1
                    || desc.SampleDesc.Count != 1
                {
                    return Err(fail());
                }
                if staging.is_none() {
                    desc.Usage = D3D11_USAGE_STAGING;
                    desc.BindFlags = 0;
                    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                    desc.MiscFlags = 0;
                    device.CreateTexture2D(&desc, None, Some(&mut staging))?;
                }
                let dst = staging.as_ref().ok_or_else(fail)?;
                context.CopyResource(dst, &source);
                frame.Close()?;
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                context.Map(dst, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
                let pitch = map.RowPitch as usize;
                let row = width as usize * 4;
                if map.pData.is_null() || !(row..=262144).contains(&pitch) {
                    context.Unmap(dst, 0);
                    return Err(fail());
                }
                if !state.stop.load(Acquire) && !state.paused.load(Acquire) {
                    if !channel.publish_mapped(map.pData.cast(), pitch)
                        && !ready.load(Acquire)
                        && !channel.closed()
                    {
                        // A final release frame may be the last WGC notification.
                        // Give the reader one chance to finish its previous copy.
                        thread::sleep(Duration::from_millis(2));
                        if !state.stop.load(Acquire) && !state.paused.load(Acquire) {
                            channel.publish_mapped(map.pData.cast(), pitch);
                        }
                    }
                }
                context.Unmap(dst, 0);
            }
            thread::sleep(Duration::from_millis(16).saturating_sub(start.elapsed()));
        }
        Ok(())
    })();
    let _ = item.RemoveClosed(closed_token);
    let _ = pool.RemoveFrameArrived(callback);
    let _ = session.Close();
    let _ = pool.Close();
    result
}

//! Capture only our verified frame. WGC, D3D and readback live on a private
//! MTA, never the plug-in message pump or the realtime processing thread.
#[path = "capture/shared.rs"]
mod shared;

use super::surface::{
    CapturePermit,
    capture_policy::{Delivery, Health, Read, Watch, latest, on_drop},
};
use std::{
    sync::{
        Arc,
        atomic::{
            AtomicBool, AtomicU64,
            Ordering::{Acquire, Release},
        },
    },
    thread,
    time::{Duration, Instant},
};
use velto_local::editor::Mailbox;
use velto_plugin_view::win32::Source;
use windows::{
    Graphics::{Capture::*, SizeInt32},
    Win32::{
        Foundation::E_FAIL,
        Graphics::{Direct3D11::*, Dxgi::IDXGIDevice},
        System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess,
    },
    core::{Error, Interface, Result},
};
use windows_sys::Win32::Graphics::Dwm::*;

pub(super) fn cloak(hwnd: *mut std::ffi::c_void, on: bool) -> bool {
    let value = i32::from(on);
    // SAFETY: hwnd is the validated worker frame. The attribute accepts a BOOL.
    unsafe { DwmSetWindowAttribute(hwnd, DWMWA_CLOAK as u32, (&raw const value).cast(), 4) >= 0 }
}

pub(super) fn cloaked(hwnd: *mut std::ffi::c_void) -> Option<bool> {
    let mut flags = 0u32;
    // SAFETY: the result is a DWORD bitmask. Only the application's own cloak counts.
    unsafe {
        (DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut flags).cast(), 4) >= 0)
            .then_some(flags & 1 != 0)
    }
}

#[derive(Default)]
struct State {
    stop: AtomicBool,
    expired: AtomicBool,
    // Only the UI thread writes the epoch. Odd values mean suspended. A map
    // that spans a complete suspend/resume must not publish its old staging data.
    epoch: AtomicU64,
    observed: AtomicU64,
    failed: Arc<AtomicBool>,
    pulse: AtomicU64,
    published: AtomicU64,
}

pub(super) struct Capture {
    state: Arc<State>,
    thread: thread::JoinHandle<()>,
    watch: Watch,
}

impl Capture {
    pub fn start(
        permit: CapturePermit,
        frame: *mut std::ffi::c_void,
        channel: Arc<Mailbox>,
        nonce: [u8; 16],
    ) -> Option<Self> {
        let source = Source::current(frame as usize)?;
        let state = Arc::<State>::default();
        let task = state.clone();
        let thread = thread::Builder::new()
            .name("editor-capture".into())
            .spawn(move || {
                let _permit = permit;
                let result =
                    std::panic::catch_unwind(|| stream(source, nonce, &channel, &task).ok());
                if !matches!(result, Ok(Some(()))) {
                    task.failed.store(true, Release);
                }
                // The thread can own the last view of a retired mailbox.
                // Keep its permit through unmapping and handle closure.
                drop(channel);
            })
            .ok()?;
        Some(Self {
            state,
            thread,
            watch: Watch::default(),
        })
    }

    pub fn stop(&self) {
        self.state.stop.store(true, Release);
    }

    // Do not overlap two producers on the same GPU resource, even if a
    // second gesture starts while the driver is closing the first session.
    pub fn stopping(&self) -> bool {
        self.state.stop.load(Acquire)
    }

    pub fn expired(&self) -> bool {
        self.state.expired.load(Acquire)
    }

    pub fn finished(&self) -> bool {
        self.thread.is_finished()
    }

    pub fn pause(&mut self) {
        self.watch = Watch::default();
        self.state.epoch.fetch_or(1, Release);
    }

    pub fn resume(&mut self) -> Health {
        let mut epoch = self.state.epoch.load(Acquire);
        if epoch & 1 != 0 {
            epoch = self.state.epoch.fetch_add(1, Release).wrapping_add(1);
        }
        // A pre-pause publication cannot establish capture health. Require
        // a healthy poll in this epoch, even for a previously static editor.
        let published = self.published_in(epoch);
        self.watch.check(
            Instant::now(),
            self.state.pulse.load(Acquire),
            published,
            self.state.failed.load(Acquire),
        )
    }

    fn published_in(&self, epoch: u64) -> u64 {
        if epoch & 1 == 0 && self.state.observed.load(Acquire) == epoch {
            self.state.published.load(Acquire)
        } else {
            0
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        // Closing or resizing a view must never wait for a GPU driver.
        self.stop();
    }
}

fn fail() -> Error {
    Error::from(E_FAIL)
}

fn stream(source: Source, nonce: [u8; 16], channel: &Mailbox, state: &Arc<State>) -> Result<()> {
    let live = || {
        // Expiry is checked here as well as on the owner pump so a stalled
        // client or an unresponsive plug-in cannot keep WGC active.
        if !channel.preview_requested() {
            state.expired.store(true, Release);
            state.stop.store(true, Release);
        }
        !state.stop.load(Acquire)
    };
    source.capture(
        channel.size(),
        live,
        &state.failed,
        |device, context, dxgi, pool, size, refresh_border| {
            let mut staging = None;
            let mut writer = shared::Writer::open(channel, nonce, device, dxgi);
            let mut delivery = Delivery::default();
            let mut epoch = state.epoch.load(Acquire);
            let started = Instant::now();
            let mut last_check = started;
            let mut published = false;
            while live() && !state.failed.load(Acquire) {
                refresh_border();
                let start = Instant::now();
                let observed_epoch = state.epoch.load(Acquire);
                if observed_epoch != epoch {
                    epoch = observed_epoch;
                    delivery.suspend();
                }
                if epoch & 1 != 0 {
                    thread::sleep(Duration::from_millis(30));
                    continue;
                }
                if !source.valid() {
                    return Err(fail());
                }
                if start.duration_since(last_check) >= Duration::from_millis(500) {
                    // SAFETY: the capture thread owns the device. A removed device
                    // can stop producing frames without ever failing another Map.
                    unsafe { device.GetDeviceRemovedReason()? };
                    last_check = start;
                }
                // Pull at a bounded cadence even if a notification was missed. A
                // successful null result is normal on a static editor.
                let read = match shared::poll(&mut writer, channel, start) {
                    shared::Poll::Busy => Read::Empty,
                    shared::Poll::Reclaimed(last) => {
                        stage(device, context, &last, &mut staging)?;
                        Read::Copied
                    }
                    shared::Poll::Next => match latest(|| next_frame(pool, &state.failed))? {
                        Some(frame) => copy(
                            &frame.raw,
                            size,
                            device,
                            context,
                            writer.as_ref(),
                            &mut staging,
                        )?,
                        None => Read::Empty,
                    },
                };
                // Return the frame lease, then finish any queued GPU write
                // even if cancellation raced the copy. A failed Map cannot
                // leave this resource available to the next capture device.
                let valid = if matches!(read, Read::Copied) {
                    writer.as_ref().is_some_and(|gpu| gpu.valid(context))
                } else {
                    false
                };
                if !live() || !source.valid() || state.failed.load(Acquire) {
                    break;
                }
                if delivery.deliver(read, || {
                    if let Some(gpu) = writer.as_ref() {
                        if !current(channel, state, epoch) {
                            return Ok(None);
                        }
                        if valid && channel.publish_texture() {
                            return Ok(Some(0));
                        }
                        // A zero sample is inconclusive. Validate the complete frame
                        // using the ordinary mailbox before discarding any pixels.
                        channel.retire_texture();
                        if current(channel, state, epoch) {
                            stage(device, context, &gpu.texture, &mut staging)?;
                        } else {
                            writer = None;
                            return Ok(None);
                        }
                        writer = None;
                    }
                    publish(
                        context,
                        staging.as_ref().ok_or_else(fail)?,
                        channel,
                        state,
                        epoch,
                    )
                })? {
                    state.published.fetch_add(1, Release);
                    published = true;
                }
                if delivery.healthy() {
                    state.pulse.fetch_add(1, Release);
                    state.observed.store(epoch, Release);
                }
                let interval = delivery.interval(start.duration_since(started), published);
                thread::sleep(interval.saturating_sub(start.elapsed()));
            }
            Ok(())
        },
    )
}

struct Frame<'a> {
    raw: Direct3D11CaptureFrame,
    failed: &'a AtomicBool,
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        if self.raw.Close().is_err() {
            self.failed.store(true, Release);
        }
    }
}

fn next_frame<'a>(
    pool: &Direct3D11CaptureFramePool,
    failed: &'a AtomicBool,
) -> Result<Option<Frame<'a>>> {
    match pool.TryGetNextFrame() {
        Ok(raw) => Ok(Some(Frame { raw, failed })),
        // windows-core projects a successful null interface as Error::empty().
        Err(e) if e.code() == Error::empty().code() => Ok(None),
        Err(e) => Err(e),
    }
}

fn copy(
    frame: &Direct3D11CaptureFrame,
    size: SizeInt32,
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    writer: Option<&shared::Writer>,
    staging: &mut Option<ID3D11Texture2D>,
) -> Result<Read> {
    let actual = frame.ContentSize()?;
    if actual.Width != size.Width || actual.Height != size.Height {
        return Ok(Read::WrongSize);
    }
    let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
    // SAFETY: all source interfaces drop before the lease returns to the
    // pool. Never export the leased WGC surface itself.
    unsafe {
        let source: ID3D11Texture2D = access.GetInterface()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        source.GetDesc(&mut desc);
        if !shared::compatible(&desc, [size.Width as u32, size.Height as u32]) {
            return Err(fail());
        }
        if let Some(writer) = writer {
            writer.copy(context, &source);
        } else {
            stage(device, context, &source, staging)?;
        }
    }
    Ok(Read::Copied)
}

fn stage(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    source: &ID3D11Texture2D,
    staging: &mut Option<ID3D11Texture2D>,
) -> Result<()> {
    // SAFETY: only the capture thread uses this staging resource, and both
    // possible sources have already passed the same descriptor checks.
    unsafe {
        if staging.is_none() {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            source.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            device.CreateTexture2D(&desc, None, Some(staging))?;
        }
        context.CopyResource(staging.as_ref().ok_or_else(fail)?, source);
    }
    Ok(())
}

fn current(channel: &Mailbox, state: &State, epoch: u64) -> bool {
    !state.stop.load(Acquire)
        && !state.failed.load(Acquire)
        && state.epoch.load(Acquire) == epoch
        && channel.preview_requested()
}

fn publish(
    context: &ID3D11DeviceContext,
    dst: &ID3D11Texture2D,
    channel: &Mailbox,
    state: &State,
    epoch: u64,
) -> Result<Option<usize>> {
    let current = || current(channel, state, epoch);
    if !current() {
        return Ok(None);
    }
    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the staging resource belongs to this context and matches the
    // mailbox. No driver pointer escapes the lifetime of this mapping.
    unsafe {
        context.Map(dst, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let _mapping = on_drop(|| context.Unmap(dst, 0));
        let pitch = map.RowPitch as usize;
        let row = channel.size()[0] as usize * 4;
        if map.pData.is_null() || !(row..=262144).contains(&pitch) {
            return Err(fail());
        }
        if !current() {
            return Ok(None);
        }
        Ok(channel.publish_mapped(map.pData.cast(), pitch, current))
    }
}

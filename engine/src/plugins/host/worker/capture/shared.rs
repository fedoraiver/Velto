//! D3D11 writes only the desktop's mailbox texture. A one-pixel staging copy
//! ordered after the write proves both GPU completion and a nonempty frame.
use super::*;
use velto_local::editor::shared::{Slot, adapter_id, texture_name};
use windows::{
    Win32::Graphics::Dxgi::{DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE},
    core::PCWSTR,
};

pub(super) use super::super::super::texture_policy::compatible;
use super::super::super::texture_policy::waiting;

pub(super) struct Writer<'a> {
    channel: &'a Mailbox,
    pending: std::cell::Cell<bool>,
    pub texture: ID3D11Texture2D,
    sample: ID3D11Texture2D,
    center: D3D11_BOX,
    busy: Option<Instant>,
}

impl Drop for Writer<'_> {
    fn drop(&mut self) {
        // Flush submits work, but only the ordered staging Map proves that
        // the write finished. Never reopen an indeterminate shared resource.
        if self.pending.get() {
            self.channel.retire_texture();
        }
    }
}

impl<'a> Writer<'a> {
    pub fn open(
        channel: &'a Mailbox,
        nonce: [u8; 16],
        device: &ID3D11Device,
        dxgi: &IDXGIDevice,
    ) -> Option<Self> {
        if !matches!(
            channel.texture_slot(),
            Slot::Offered | Slot::Writable | Slot::Ready | Slot::Reading
        ) {
            return None;
        }
        let result = Self::connect(channel, nonce, device, dxgi);
        if result.is_err() {
            channel.retire_texture();
        }
        result.ok()
    }

    fn connect(
        channel: &'a Mailbox,
        nonce: [u8; 16],
        device: &ID3D11Device,
        dxgi: &IDXGIDevice,
    ) -> Result<Self> {
        let name = texture_name(nonce);
        let device: ID3D11Device1 = device.cast()?;
        // SAFETY: the local name is terminated, derived only from this
        // placement. No handle, adapter selector or resource comes from a
        // plug-in. Open with DXGI pixel access on our capture device.
        unsafe {
            let luid = dxgi.GetAdapter()?.GetDesc()?.AdapterLuid;
            let adapter = adapter_id(luid.LowPart, luid.HighPart);
            if !channel.accept_texture(adapter) && !channel.resume_texture(adapter) {
                return Err(fail());
            }
            let texture: ID3D11Texture2D = device.OpenSharedResourceByName(
                PCWSTR(name.as_ptr()),
                DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0,
            )?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            if !compatible(&desc, channel.size())
                || desc.Usage != D3D11_USAGE_DEFAULT
                || desc.CPUAccessFlags != 0
                || desc.MiscFlags & D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32 != 0
            {
                return Err(fail());
            }
            let left = desc.Width / 2;
            let top = desc.Height / 2;
            let mut sample = None;
            desc.Width = 1;
            desc.Height = 1;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            device.CreateTexture2D(&desc, None, Some(&mut sample))?;
            Ok(Self {
                channel,
                pending: std::cell::Cell::new(false),
                texture,
                sample: sample.ok_or_else(fail)?,
                center: D3D11_BOX {
                    left,
                    top,
                    front: 0,
                    right: left + 1,
                    bottom: top + 1,
                    back: 1,
                },
                busy: None,
            })
        }
    }

    pub fn copy(&self, context: &ID3D11DeviceContext, source: &ID3D11Texture2D) {
        // SAFETY: both resources match the approved BGRA extent. The desktop
        // cannot start reading until valid() completes and we publish.
        unsafe {
            self.pending.set(true);
            context.CopyResource(&self.texture, source);
            context.CopySubresourceRegion(
                &self.sample,
                0,
                0,
                0,
                0,
                &self.texture,
                0,
                Some(&self.center),
            );
            context.Flush();
        }
    }

    pub fn valid(&self, context: &ID3D11DeviceContext) -> bool {
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the WGC lease has already been returned. Only this private
        // capture thread maps the one-pixel staging texture. The existing
        // capture watchdog and permit also cover a stalled driver here.
        unsafe {
            if context
                .Map(&self.sample, 0, D3D11_MAP_READ, 0, Some(&mut map))
                .is_err()
            {
                return false;
            }
            self.pending.set(false);
            let _mapping = on_drop(|| context.Unmap(&self.sample, 0));
            !map.pData.is_null()
                && map.RowPitch >= 4
                && map.pData.cast::<u32>().read_unaligned() != 0
        }
    }
}

pub(super) enum Poll {
    Next,
    Busy,
    Reclaimed(ID3D11Texture2D),
}

/// Keep coalescing in the existing two-frame WGC pool while the desktop owns
/// the slot. A slow or missing reader cannot build up a queue of GPU copies.
pub(super) fn poll(writer: &mut Option<Writer>, channel: &Mailbox, now: Instant) -> Poll {
    let Some(active) = writer.as_mut() else {
        return Poll::Next;
    };
    let slot = channel.texture_slot();
    if slot == Slot::Writable {
        active.busy = None;
        return Poll::Next;
    }
    if waiting(&mut active.busy, slot, now) {
        return Poll::Busy;
    }
    let old = writer.take().unwrap();
    if channel.reclaim_texture() {
        return Poll::Reclaimed(old.texture.clone());
    }
    channel.retire_texture();
    Poll::Next
}

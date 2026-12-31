//! D3D11 writes only the desktop's mailbox texture. A one-pixel staging copy
//! ordered after the write proves both GPU completion and a nonempty frame.
use super::*;
use velto_local::editor::shared::{Slot, adapter_id, texture_name};
use windows::{
    Win32::Graphics::Dxgi::{DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE},
    core::PCWSTR,
};

const HANDOFF_LIMIT: Duration = Duration::from_millis(250);

pub(super) struct Writer {
    pub texture: ID3D11Texture2D,
    sample: ID3D11Texture2D,
    center: D3D11_BOX,
    busy: Option<Instant>,
}

pub(super) fn compatible(desc: &D3D11_TEXTURE2D_DESC, size: [u32; 2]) -> bool {
    [desc.Width, desc.Height] == size
        && desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM
        && desc.ArraySize == 1
        && desc.MipLevels == 1
        && desc.SampleDesc.Count == 1
        && desc.SampleDesc.Quality == 0
}

impl Writer {
    pub fn open(
        channel: &Mailbox,
        nonce: [u8; 16],
        device: &ID3D11Device,
        dxgi: &IDXGIDevice,
    ) -> Option<Self> {
        if channel.texture_slot() != Slot::Offered {
            return None;
        }
        let result = Self::connect(channel, nonce, device, dxgi);
        if result.is_err() {
            channel.retire_texture();
        }
        result.ok()
    }

    fn connect(
        channel: &Mailbox,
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
            if !channel.accept_texture(adapter_id(luid.LowPart, luid.HighPart)) {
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

fn waiting(busy: &mut Option<Instant>, slot: Slot, now: Instant) -> bool {
    if matches!(slot, Slot::Ready | Slot::Reading) {
        return now.duration_since(*busy.get_or_insert(now)) < HANDOFF_LIMIT;
    }
    *busy = None;
    false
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
        return Poll::Reclaimed(old.texture);
    }
    channel.retire_texture();
    Poll::Next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_texture_rejects_mismatched_extent_format_mips_and_samples() {
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: 31,
            Height: 17,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            ..Default::default()
        };
        desc.SampleDesc.Count = 1;
        let size = [31, 17];
        assert!(compatible(&desc, size));
        assert!(!compatible(&desc, [17, 31]));
        for (index, mut bad) in [desc; 5].into_iter().enumerate() {
            match index {
                0 => bad.Format = Default::default(),
                1 => bad.MipLevels = 2,
                2 => bad.ArraySize = 2,
                3 => bad.SampleDesc.Count = 2,
                _ => bad.SampleDesc.Quality = 1,
            }
            assert!(!compatible(&bad, size));
        }
    }

    #[test]
    fn shared_texture_backpressure_cannot_renew_its_deadline_by_starting_a_read() {
        let start = Instant::now();
        let mut busy = None;
        assert!(waiting(&mut busy, Slot::Ready, start));
        assert!(waiting(&mut busy, Slot::Reading, start));
        assert!(!waiting(&mut busy, Slot::Reading, start + HANDOFF_LIMIT));
        assert!(!waiting(&mut busy, Slot::Writable, start + HANDOFF_LIMIT));
        assert!(waiting(&mut busy, Slot::Ready, start + HANDOFF_LIMIT));
        assert!(!waiting(&mut busy, Slot::Cpu, start + HANDOFF_LIMIT));
    }
}

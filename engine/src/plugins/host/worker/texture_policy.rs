//! Pure format and handoff checks shared with the metadata-only test rack.
use std::time::{Duration, Instant};
use velto_local::editor::shared::Slot;
use windows::Win32::Graphics::{
    Direct3D11::D3D11_TEXTURE2D_DESC, Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};

const HANDOFF_LIMIT: Duration = Duration::from_millis(250);

pub(super) fn compatible(desc: &D3D11_TEXTURE2D_DESC, size: [u32; 2]) -> bool {
    [desc.Width, desc.Height] == size
        && desc.Format == DXGI_FORMAT_B8G8R8A8_UNORM
        && desc.ArraySize == 1
        && desc.MipLevels == 1
        && desc.SampleDesc.Count == 1
        && desc.SampleDesc.Quality == 0
}

pub(super) fn waiting(busy: &mut Option<Instant>, slot: Slot, now: Instant) -> bool {
    if matches!(slot, Slot::Ready | Slot::Reading) {
        return now.duration_since(*busy.get_or_insert(now)) < HANDOFF_LIMIT;
    }
    *busy = None;
    false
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

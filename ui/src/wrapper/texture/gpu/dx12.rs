//! Only export a committed allocation created by egui's actual DX12 device.
use super::{Reader, budget};
use eframe::wgpu::{self, hal::api::Dx12};
use std::{
    os::windows::io::{FromRawHandle, OwnedHandle},
    sync::Arc,
};
use velto_local::editor::{
    Mailbox,
    shared::{adapter_id, texture_name},
};
use windows::{
    Win32::{
        Foundation::GENERIC_ALL,
        Graphics::{
            Direct3D12::*,
            Dxgi::Common::{
                DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
            },
        },
    },
    core::PCWSTR,
};

fn descriptor([width, height]: [u32; 2]) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(width),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        ..Default::default()
    }
}

pub(super) fn device(device: &wgpu::Device) -> Option<ID3D12Device> {
    // SAFETY: clone only the COM reference, never destroy the HAL device or
    // operate on its queues. All rendering still goes through wgpu.
    unsafe {
        let hal = device.as_hal::<Dx12>()?;
        let raw = hal.raw_device();
        raw.GetDeviceRemovedReason().ok()?;
        (raw.GetNodeCount() == 1).then(|| raw.clone())
    }
}

pub(super) fn offer(raw: &ID3D12Device, nonce: [u8; 16], channel: &Mailbox) -> Option<Reader> {
    let desc = descriptor(channel.size());
    let target = D3D12_RESOURCE_DESC {
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..desc
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        CreationNodeMask: 1,
        VisibleNodeMask: 1,
        ..Default::default()
    };
    let name = texture_name(nonce);
    // SAFETY: checked single-node device, fixed texture descriptors, one
    // dedicated zero-initialized allocation. The only named NT handle is
    // non-inheritable and stays local. D3D12 requires GENERIC_ALL at creation.
    unsafe {
        raw.GetDeviceRemovedReason().ok()?;
        let luid = raw.GetAdapterLuid();
        let lease = Arc::new(budget::acquire(
            raw.GetResourceAllocationInfo(0, &[desc]).SizeInBytes,
            raw.GetResourceAllocationInfo(0, &[target]).SizeInBytes,
        )?);
        let mut resource: Option<ID3D12Resource> = None;
        raw.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_SHARED,
            &desc,
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &mut resource,
        )
        .ok()?;
        let resource = resource?;
        let handle = raw
            .CreateSharedHandle(&resource, None, GENERIC_ALL.0, PCWSTR(name.as_ptr()))
            .ok()?;
        let handle = OwnedHandle::from_raw_handle(handle.0);
        if !channel.offer_texture(adapter_id(luid.LowPart, luid.HighPart)) {
            return None;
        }
        Some(Reader {
            handle: Some(handle),
            resource,
            view: None,
            lease,
        })
    }
}

pub(super) fn import(
    device: &wgpu::Device,
    resource: &ID3D12Resource,
    size: wgpu::Extent3d,
) -> wgpu::TextureView {
    let desc = wgpu::TextureDescriptor {
        label: Some("Editor capture"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    // SAFETY: the same device created this BGRA allocation in COMMON (the
    // DX12 mapping of PRESENT). The first complete D3D11 write is visible,
    // and the producer has relinquished ownership until queue completion.
    unsafe {
        let hal = wgpu::hal::dx12::Device::texture_from_raw(
            resource.clone(),
            desc.format,
            desc.dimension,
            size,
            1,
            1,
        );
        device
            .create_texture_from_hal::<Dx12>(hal, &desc, wgpu::TextureUses::PRESENT)
            .create_view(&Default::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_texture_uses_a_single_local_bgra_subresource() {
        let desc = descriptor([613, 419]);
        assert_eq!((desc.Width, desc.Height), (613, 419));
        assert_eq!(desc.Format, DXGI_FORMAT_B8G8R8A8_UNORM);
        assert_eq!(desc.DepthOrArraySize, 1);
        assert_eq!(desc.MipLevels, 1);
        assert_eq!(desc.SampleDesc.Count, 1);
        assert_eq!(desc.SampleDesc.Quality, 0);
        assert_eq!(desc.Flags, D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS);
    }
}

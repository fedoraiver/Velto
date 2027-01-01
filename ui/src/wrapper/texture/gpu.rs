//! Copy the single shared BGRA slot into an opaque, private RGBA image.
//! egui can retain this image across resizes without retaining the writer.
mod budget;
mod dx12;

use eframe::{egui_wgpu::RenderState, wgpu};
use egui::{Context, TextureId};
use std::{
    os::windows::io::OwnedHandle,
    sync::{Arc, Weak},
    task::{Poll, Waker},
};
use velto_local::editor::{Mailbox, shared::Slot};
use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12Resource};

type Lease = Arc<budget::Lease<'static>>;

pub(super) struct Image {
    pub id: TextureId,
    pub size: [u32; 2],
    view: wgpu::TextureView,
    alive: Arc<()>,
}

struct Registration {
    id: TextureId,
    alive: Weak<()>,
    lease: Lease,
}

struct Bridge {
    render: RenderState,
    raw: ID3D12Device,
    blitter: Option<wgpu::util::TextureBlitter>,
    registered: Vec<Registration>,
}

impl egui::Plugin for Bridge {
    fn debug_name(&self) -> &'static str {
        "Editor textures"
    }

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        if ui.ctx().viewport_id() != egui::ViewportId::ROOT {
            return;
        }
        // finish() can drop a view after painting it. Keep its binding through
        // that frame's submission, including any immediate child viewports.
        self.registered.retain(|entry| {
            if entry.alive.strong_count() != 0 {
                return true;
            }
            self.render.renderer.write().free_texture(&entry.id);
            let lease = entry.lease.clone();
            self.render
                .queue
                .on_submitted_work_done(move || drop(lease));
            false
        });
    }
}

pub(crate) fn install_gpu(cc: &eframe::CreationContext<'_>) {
    let Some(render) = &cc.wgpu_render_state else {
        return;
    };
    let Some(raw) = dx12::device(&render.device) else {
        return;
    };
    cc.egui_ctx.add_plugin(Bridge {
        render: render.clone(),
        raw,
        blitter: None,
        registered: Vec::new(),
    });
}

pub(super) struct Reader {
    handle: Option<OwnedHandle>,
    resource: ID3D12Resource,
    view: Option<wgpu::TextureView>,
    lease: Lease,
}

pub(super) enum Update {
    Cpu,
    Idle,
    Shown,
    Restart,
}

// Retirement can discard the only Ready frame of a static editor.
// With no CPU publication, request a fresh CPU-only placement. Never
// reclaim an in-flight read or carry the old gesture to that placement.
fn retired(channel: &Mailbox) -> Update {
    if channel.sequence() == 0 {
        Update::Restart
    } else {
        Update::Cpu
    }
}

impl Reader {
    pub fn offer(ctx: &Context, nonce: [u8; 16], channel: &Mailbox) -> Option<Self> {
        ctx.with_plugin(|bridge: &mut Bridge| {
            let limit = bridge.render.device.limits().max_texture_dimension_2d;
            if channel.size().iter().any(|&n| n > limit) {
                return None;
            }
            dx12::offer(&bridge.raw, nonce, channel)
        })?
    }

    pub fn update(
        &mut self,
        ctx: &Context,
        channel: &Arc<Mailbox>,
        image: &mut Option<Image>,
        timing: &mut super::timeline::Observation,
    ) -> Update {
        if channel.texture_slot() == Slot::Cpu {
            return retired(channel);
        }
        let result = ctx.with_plugin(|bridge: &mut Bridge| {
            // SAFETY: the bridge holds a reference to the actual DX12 device.
            if unsafe { bridge.raw.GetDeviceRemovedReason() }.is_err() {
                return Update::Restart;
            }
            if !channel.begin_texture_read() {
                return Update::Idle;
            }
            // A ready frame proves the worker has its own COM reference.
            self.handle = None;
            let device = bridge.render.device.clone();
            let submit = timing.submission(0);
            if !checked(&device, || bridge.copy(self, channel, image)) {
                return Update::Restart;
            }
            if let Some(submit) = submit {
                submit.finish(true);
            }
            let owner = Arc::downgrade(channel);
            let lease = self.lease.clone();
            bridge.render.queue.on_submitted_work_done(move || {
                if let Some(channel) = owner.upgrade() {
                    channel.finish_texture_read();
                }
                drop(lease);
            });
            Update::Shown
        });
        result.unwrap_or(Update::Restart)
    }
}

// On the native wgpu backend error scopes resolve immediately. Never wait
// for a device on the UI thread, including if a future backend defers them.
fn checked(device: &wgpu::Device, copy: impl FnOnce()) -> bool {
    let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    copy();
    let mut cx = std::task::Context::from_waker(Waker::noop());
    for scope in [invalid, internal, oom] {
        if !matches!(
            std::pin::pin!(scope.pop()).as_mut().poll(&mut cx),
            Poll::Ready(None)
        ) {
            return false;
        }
    }
    true
}

fn opaque() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent::REPLACE,
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

impl Bridge {
    fn register(&mut self, size: wgpu::Extent3d, lease: Lease) -> Image {
        let device = &self.render.device;
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Plug-in editor"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let id = self.render.renderer.write().register_native_texture(
            device,
            &view,
            wgpu::FilterMode::Linear,
        );
        let image = Image {
            id,
            size: [size.width, size.height],
            view,
            alive: Arc::new(()),
        };
        self.registered.push(Registration {
            id,
            alive: Arc::downgrade(&image.alive),
            lease,
        });
        image
    }

    fn copy(&mut self, reader: &mut Reader, channel: &Mailbox, image: &mut Option<Image>) {
        let [width, height] = channel.size();
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let first = reader.view.is_none();
        if first {
            *image = Some(self.register(size, reader.lease.clone()));
        }
        let target = &image.as_ref().unwrap().view;
        let device = &self.render.device;
        let source = reader
            .view
            .get_or_insert_with(|| dx12::import(device, &reader.resource, size));
        let blitter = self.blitter.get_or_insert_with(|| {
            wgpu::util::TextureBlitterBuilder::new(device, wgpu::TextureFormat::Rgba8Unorm)
                .blend_state(opaque())
                .build()
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        if first {
            // Match Color32::from_rgb on the CPU path. Keep alpha at one
            // even when the compositor supplies a partially transparent pixel.
            let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                ..Default::default()
            });
        }
        blitter.copy(device, &mut encoder, source, target);
        // Wgpu maps PRESENT to COMMON on DX12. Return the shared texture
        // to that state before giving the capture device another turn.
        encoder.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::TextureTransition {
                texture: source.texture(),
                selector: None,
                state: wgpu::TextureUses::PRESENT,
            }),
        );
        self.render.queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_texture_preserves_opaque_alpha_and_replaces_rgb() {
        let blend = opaque();
        assert_eq!(blend.color, wgpu::BlendComponent::REPLACE);
        assert_eq!(blend.alpha.src_factor, wgpu::BlendFactor::Zero);
        assert_eq!(blend.alpha.dst_factor, wgpu::BlendFactor::One);
        assert_eq!(blend.alpha.operation, wgpu::BlendOperation::Add);
    }
}

#[test]
fn shared_texture_unread_first_frame_after_pause_requires_a_fresh_cpu_stream() {
    for reading in [false, true] {
        let (nonce, desktop) = Mailbox::create([2, 2]).unwrap();
        let worker = Mailbox::connect(nonce, [2, 2], std::process::id()).unwrap();
        assert!(desktop.offer_texture(1));
        assert!(worker.accept_texture(1));
        assert!(worker.publish_texture());
        if reading {
            assert!(desktop.begin_texture_read());
        }
        worker.retire_texture();
        worker.cancel();
        assert!(!worker.reclaim_texture());
        assert!(!desktop.finish_texture_read());
        assert!(matches!(retired(&desktop), Update::Restart));
        assert!(worker.publish(&[19; 16], 8));
        assert!(matches!(retired(&desktop), Update::Cpu));
    }
}

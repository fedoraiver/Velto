//! Paint only the synthetic viewport's meshes to a private texture, without a surface.
use super::*;
use eframe::{
    egui_wgpu::{RenderState, RendererOptions, ScreenDescriptor},
    icon_data::IconDataExt,
    wgpu,
};
use std::{cell::RefCell, path::PathBuf, rc::Rc, task, time::Duration};

#[derive(Clone)]
pub(super) struct Pixels {
    dir: PathBuf,
    gpu: RenderState,
    pending_free: Rc<RefCell<Vec<TextureId>>>,
}

impl Pixels {
    pub(super) fn from_env() -> Option<Self> {
        let dir = std::env::var_os("VELTO_GUI_PIXELS").filter(|s| !s.is_empty())?;
        let mut init = std::pin::pin!(async {
            let config = eframe::WgpuConfiguration::default();
            let instance = config.wgpu_setup.new_instance().await;
            RenderState::create(&config, &instance, None, RendererOptions::PREDICTABLE).await
        });
        let start = Instant::now();
        let gpu = loop {
            let mut cx = task::Context::from_waker(task::Waker::noop());
            if let task::Poll::Ready(state) = init.as_mut().poll(&mut cx) {
                break state.expect("Offscreen checks need a working wgpu adapter");
            }
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "wgpu startup timed out"
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(gpu.target_format, wgpu::TextureFormat::Rgba8Unorm);
        Some(Self {
            dir: dir.into(),
            gpu,
            pending_free: Default::default(),
        })
    }

    // Root and immediate viewports share the atlas. Apply updates even during warmup.
    pub(super) fn upload(&self, delta: &TexturesDelta) {
        let mut renderer = self.gpu.renderer.write();
        for id in self
            .pending_free
            .replace(delta.free.iter().copied().collect())
        {
            renderer.free_texture(&id);
        }
        for (id, images) in &delta.set {
            for image in images {
                renderer.update_texture(&self.gpu.device, &self.gpu.queue, *id, image);
            }
        }
    }

    fn paint(&self, screen: &ScreenDescriptor, jobs: &[epaint::ClippedPrimitive]) -> IconData {
        let [width, height] = screen.size_in_pixels;
        let RenderState {
            device,
            queue,
            target_format,
            ..
        } = &self.gpu;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Synthetic studio"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: *target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut renderer = self.gpu.renderer.write();
            for job in jobs {
                let epaint::Primitive::Mesh(mesh) = &job.primitive else {
                    panic!("Unexpected paint callback");
                };
                assert!(
                    renderer.texture(&mesh.texture_id).is_some(),
                    "Missing GUI texture"
                );
            }
            assert!(
                renderer
                    .update_buffers(device, queue, &mut encoder, jobs, screen)
                    .is_empty()
            );
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.create_view(&Default::default()),
                    resolve_target: None,
                    ops: wgpu::Operations::default(),
                    depth_slice: None,
                })],
                ..Default::default()
            });
            renderer.render(&mut pass.forget_lifetime(), jobs, screen);
        }
        let stride = (4 * width).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    bytes_per_row: Some(stride),
                    ..Default::default()
                },
            },
            target.size(),
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(60)),
            })
            .unwrap();
        rx.try_recv().unwrap().unwrap();
        let rgba = slice
            .get_mapped_range()
            .unwrap()
            .chunks_exact(stride as usize)
            .flat_map(|row| &row[..(4 * width) as usize])
            .copied()
            .collect();
        IconData {
            width,
            height,
            rgba,
        }
    }

    pub(super) fn capture(
        &self,
        ctx: &Context,
        name: &str,
        mut output: FullOutput,
        size: Vec2,
        captions: &[String],
        meshes: &[epaint::ClippedPrimitive],
    ) -> Value {
        let dpi = output.pixels_per_point;
        let screen = ScreenDescriptor {
            size_in_pixels: [size.x, size.y].map(|v| (v * dpi).round() as u32),
            pixels_per_point: dpi,
        };
        let image = self.paint(&screen, meshes);
        let path = self.dir.join(format!("{name}.png"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, image.to_png_bytes().unwrap()).unwrap();

        // A second pass without the sampled text gives each covered pixel's own background.
        let mut probes = json!({});
        let mut bounds = Vec::new();
        for caption in captions {
            let (index, rect) = label_shape(&output, caption);
            let shape = &mut output.shapes[index];
            let Shape::Text(text) = &shape.shape else {
                unreachable!()
            };
            if text.galley.elided {
                assert!(
                    text.galley.rows.last().unwrap().text().ends_with('…'),
                    "Missing ellipsis for {caption:?} in {name}"
                );
            }
            bounds.push((caption, rect));
            probes[caption] = json!({
                "elided": text.galley.elided,
                "clipped": !shape.clip_rect.expand(0.5 / dpi).contains_rect(rect),
            });
            shape.shape = Shape::Noop;
        }
        let base = self.paint(&screen, &ctx.tessellate(output.shapes, dpi));
        for (caption, rect) in bounds {
            let mut ratios = Vec::new();
            for y in (dpi * rect.top()).floor() as u32..(dpi * rect.bottom()).ceil() as u32 {
                for x in (dpi * rect.left()).floor() as u32..(dpi * rect.right()).ceil() as u32 {
                    let offset = (4 * (y * image.width + x)) as usize;
                    let ink = &image.rgba[offset..offset + 3];
                    let bg = &base.rgba[offset..offset + 3];
                    if ink != bg {
                        let a = luminance(ink) + 0.05;
                        let b = luminance(bg) + 0.05;
                        ratios.push(a.max(b) / a.min(b));
                    }
                }
            }
            ratios.sort_unstable_by(f32::total_cmp);
            probes[caption]["ink_pixels"] = json!(ratios.len());
            probes[caption]["contrast_p95"] =
                json!(ratios.get((95 * ratios.len()).div_ceil(100).saturating_sub(1)));
        }
        json!({"size_px": screen.size_in_pixels, "probes": probes})
    }
}

fn luminance(rgb: &[u8]) -> f32 {
    let linear = |c: u8| {
        let v = f32::from(c) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
}

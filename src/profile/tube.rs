use crate::crt::Layers;
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Paint {
    area: [f32; 4],
    screen: [f32; 4], // dpi, tex_w, tex_h, has_panel
    pub layers: Layers,
}

impl Paint {
    pub fn new(area: egui::Rect, dpi: f32, layers: Layers) -> Self {
        Self {
            area: [area.left(), area.top(), area.width(), area.height()],
            screen: [dpi, 1., 1., 0.],
            layers,
        }
    }
}

pub(super) struct Target {
    pub size: [u32; 2],
    pub texture: wgpu::Texture,
    bindings: wgpu::BindGroup,
}

pub(super) struct Painter {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    uniform_ring: crate::gpu::StagingRing,
    atlas: wgpu::TextureView,
    sampler: wgpu::Sampler,
    empty_bindings: wgpu::BindGroup,
}

impl Painter {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        atlas: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Preferences CRT"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("tube.wgsl"), "\n", include_str!("../crt.wgsl")).into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Preferences CRT"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Preferences CRT frame"),
            size: std::mem::size_of::<Paint>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let empty = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Tube empty panel"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let empty_view = empty.create_view(&Default::default());
        let empty_bindings = Self::make_bind_group(device, &pipeline, &uniform, sampler, &empty_view, atlas);
        let uniform_ring = crate::gpu::StagingRing::new(
            device,
            std::mem::size_of::<Paint>() as u64,
            "Preferences CRT staging",
        );
        Self {
            format,
            pipeline,
            uniform,
            uniform_ring,
            atlas: atlas.clone(),
            sampler: sampler.clone(),
            empty_bindings,
        }
    }

    fn make_bind_group(
        device: &wgpu::Device,
        pipeline: &wgpu::RenderPipeline,
        uniform: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        panel: &wgpu::TextureView,
        atlas: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Preferences CRT resources"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(panel),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(atlas),
                },
            ],
        })
    }

    pub fn make_target(&self, device: &wgpu::Device, size: [u32; 2]) -> Target {
        let w = size[0].max(1);
        let h = size[1].max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Window animation panel"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bindings = Self::make_bind_group(
            device,
            &self.pipeline,
            &self.uniform,
            &self.sampler,
            &view,
            &self.atlas,
        );
        Target {
            size: [w, h],
            texture,
            bindings,
        }
    }

    pub fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        target: &wgpu::Texture,
        panel: Option<&Target>,
        mut paint: Paint,
    ) {
        let [x, y, w, h] = paint.area;
        let dpi = paint.screen[0];
        if let Some(panel) = panel {
            paint.screen[1] = panel.size[0] as f32;
            paint.screen[2] = panel.size[1] as f32;
            paint.screen[3] = 1.0;
        } else {
            paint.screen[3] = 0.0;
        }
        // Generous margin to cover 60deg rotation, warp overshoot, 3D perspective tilt, and CRT glow.
        let margin = (w.max(h) * 0.45).max(150.0);
        let left = ((x - margin) * dpi).floor().max(0.0) as u32;
        let top = ((y - margin) * dpi).floor().max(0.0) as u32;
        let right = (((x + w + margin) * dpi).ceil().max(0.0) as u32).min(target.width());
        let bottom = (((y + h + margin) * dpi).ceil().max(0.0) as u32).min(target.height());
        if left >= right || top >= bottom {
            return;
        }
        self.uniform_ring.stage(device, queue, encoder, &self.uniform, bytemuck::bytes_of(&paint));
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.format),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Preferences window animation"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(
            0,
            panel.map_or(&self.empty_bindings, |t| &t.bindings),
            &[],
        );
        pass.set_scissor_rect(left, top, right - left, bottom - top);
        pass.draw(0..3, 0..1);
    }

    pub fn remap_submitted(&mut self) {
        self.uniform_ring.remap_submitted();
    }
}

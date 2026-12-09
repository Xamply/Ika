//! The clock uses the same Overlay math as the audio bars. Only its bounding
//! box is copied, and its antialiased silhouette is cached across video frames.

pub(super) struct ClockBlend {
    pipeline: wgpu::RenderPipeline,
    region: Option<Region>,
}

struct Region {
    mask: wgpu::Texture,
    wallpaper: wgpu::Texture,
    bindings: wgpu::BindGroup,
}

impl ClockBlend {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Clock wallpaper overlay"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("../wallpaper_overlay.wgsl"),
                    include_str!("clock_blend.wgsl"),
                )
                .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Clock wallpaper overlay"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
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
        Self {
            pipeline,
            region: None,
        }
    }

    pub fn mask(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        size: wgpu::Extent3d,
    ) -> (&wgpu::Texture, bool) {
        let resized = self.region.as_ref().is_none_or(|r| r.mask.size() != size);
        if resized {
            let texture = |label, usage| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: usage | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            };
            let mask = texture("Clock silhouette", wgpu::TextureUsages::RENDER_ATTACHMENT);
            let wallpaper = texture("Wallpaper behind clock", wgpu::TextureUsages::COPY_DST);
            let mask_view = mask.create_view(&Default::default());
            let wallpaper_view = wallpaper.create_view(&Default::default());
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Clock blend textures"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&mask_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&wallpaper_view),
                    },
                ],
            });
            self.region = Some(Region {
                mask,
                wallpaper,
                bindings,
            });
        }
        (&self.region.as_ref().unwrap().mask, resized)
    }

    pub fn composite(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        [x, y]: [u32; 2],
    ) {
        let region = self.region.as_ref().unwrap();
        let size = region.mask.size();
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..target.as_image_copy()
            },
            region.wallpaper.as_image_copy(),
            size,
        );
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(target.format().remove_srgb_suffix()),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Blend clock with wallpaper"),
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
        pass.set_viewport(
            x as f32,
            y as f32,
            size.width as f32,
            size.height as f32,
            0.,
            1.,
        );
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &region.bindings, &[]);
        pass.draw(0..3, 0..1);
    }
}

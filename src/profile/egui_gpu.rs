//! Zero-staging-belt wgpu renderer for egui.
//!
//! `egui_wgpu::Renderer::update_buffers` calls `queue.write_buffer` and
//! `queue.write_buffer_with` on every UI repaint. On DX12 (`wgpu 29`), each
//! call allocates fresh `ID3D12Resource` staging blocks scattered across 4 MiB
//! host-visible upload heaps, faulting 4-16 MiB into Windows Private Working
//! Set during animations (sliding panels, Dino, Oneko, section switches,
//! carousel autohide, modals).
//!
//! This renderer keeps the exact shader, blend state, scissor math and
//! `egui_wgpu::CallbackTrait` / `CallbackResources` contract, while staging
//! uniforms, vertices, indices and small texture patches through fixed
//! `StagingRing` buffers so animations reuse the exact same mapped pages.

use crate::gpu::StagingRing;
use bytemuck::{Pod, Zeroable};
use egui::epaint::{self, Primitive, Vertex};
use std::{
    borrow::Cow,
    collections::HashMap,
    ops::Range,
    sync::Arc,
};

const VERTEX_RING_INIT: u64 = 16 * 1024;
const INDEX_RING_INIT: u64 = 8 * 1024;
const VERTEX_RING_IDLE_CAP: u64 = 128 * 1024;
const INDEX_RING_IDLE_CAP: u64 = 64 * 1024;
const TEX_RING_CAP: u64 = 32 * 1024;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct UniformBuffer {
    screen_size_in_points: [f32; 2],
    dithering: u32,
    predictable_texture_filtering: u32,
}

struct PaintCallbackWrapper(Box<dyn egui_wgpu::CallbackTrait>);

pub fn new_paint_callback(
    rect: egui::Rect,
    callback: impl egui_wgpu::CallbackTrait + 'static,
) -> egui::PaintCallback {
    egui::PaintCallback {
        rect,
        callback: Arc::new(PaintCallbackWrapper(Box::new(callback))),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub(super) enum PassSlot {
    Main = 0,
    Underlay = 1,
    Backdrop = 2,
    Tube = 3,
    Overlay = 4,
    Clock = 5,
}

struct MeshSlot {
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: u64,
    vertex_slices: Vec<Range<usize>>,
    index_buffer: wgpu::Buffer,
    index_capacity: u64,
    index_slices: Vec<Range<usize>>,
}

impl MeshSlot {
    fn new(device: &wgpu::Device) -> Self {
        let vertex_capacity = (std::mem::size_of::<Vertex>() * 1024) as u64;
        let index_capacity = (std::mem::size_of::<u32>() * 1024 * 3) as u64;
        Self {
            vertex_buffer: create_vertex_buffer(device, vertex_capacity),
            vertex_capacity,
            vertex_slices: Vec::with_capacity(32),
            index_buffer: create_index_buffer(device, index_capacity),
            index_capacity,
            index_slices: Vec::with_capacity(32),
        }
    }

    fn shrink_if_over(&mut self, device: &wgpu::Device) {
        if self.vertex_capacity > VERTEX_RING_IDLE_CAP {
            self.vertex_capacity = VERTEX_RING_INIT;
            self.vertex_buffer = create_vertex_buffer(device, self.vertex_capacity);
            self.vertex_slices.clear();
            self.vertex_slices.shrink_to_fit();
        }
        if self.index_capacity > INDEX_RING_IDLE_CAP {
            self.index_capacity = INDEX_RING_INIT;
            self.index_buffer = create_index_buffer(device, self.index_capacity);
            self.index_slices.clear();
            self.index_slices.shrink_to_fit();
        }
    }
}

struct TextureEntry {
    texture: Option<wgpu::Texture>,
    bind_group: wgpu::BindGroup,
    options: Option<epaint::textures::TextureOptions>,
}

struct PendingTexUpload {
    texture: wgpu::Texture,
    origin: wgpu::Origin3d,
    size: wgpu::Extent3d,
    padded_bpr: u32,
    data: Vec<u8>,
}

pub(super) struct EguiGpuRenderer {
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    uniform_ring: StagingRing,
    previous_uniform: UniformBuffer,
    uniform_bind_group: wgpu::BindGroup,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    vertex_ring: StagingRing,
    index_ring: StagingRing,
    tex_ring: StagingRing,
    slots: [Option<MeshSlot>; 6],
    textures: HashMap<epaint::TextureId, TextureEntry>,
    next_user_texture_id: u64,
    samplers: HashMap<epaint::textures::TextureOptions, wgpu::Sampler>,
    pending_tex_uploads: Vec<PendingTexUpload>,
    pub callback_resources: egui_wgpu::CallbackResources,
}

impl EguiGpuRenderer {
    pub fn new(device: &wgpu::Device, output_color_format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("egui"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("egui.wgsl"))),
        });

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("egui_uniform_buffer"),
            size: std::mem::size_of::<UniformBuffer>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("egui_uniform_bind_group_layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        has_dynamic_offset: false,
                        min_binding_size: std::num::NonZeroU64::new(
                            std::mem::size_of::<UniformBuffer>() as u64,
                        ),
                        ty: wgpu::BufferBindingType::Uniform,
                    },
                    count: None,
                }],
            });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui_uniform_bind_group"),
            layout: &uniform_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let texture_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("egui_texture_bind_group_layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            multisampled: false,
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("egui_pipeline_layout"),
            bind_group_layouts: &[
                Some(&uniform_bind_group_layout),
                Some(&texture_bind_group_layout),
            ],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("egui_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                entry_point: Some("vs_main"),
                module: &module,
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Uint32],
                }],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                unclipped_depth: false,
                conservative: false,
                cull_mode: None,
                front_face: wgpu::FrontFace::default(),
                polygon_mode: wgpu::PolygonMode::default(),
                strip_index_format: None,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                alpha_to_coverage_enabled: false,
                count: 1,
                mask: !0,
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(if output_color_format.is_srgb() {
                    "fs_main_linear_framebuffer"
                } else {
                    "fs_main_gamma_framebuffer"
                }),
                targets: &[Some(wgpu::ColorTargetState {
                    format: output_color_format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            uniform_buffer,
            uniform_ring: StagingRing::new(
                device,
                std::mem::size_of::<UniformBuffer>() as u64,
                "egui uniform staging",
            ),
            previous_uniform: UniformBuffer::zeroed(),
            uniform_bind_group,
            texture_bind_group_layout,
            vertex_ring: StagingRing::new(device, VERTEX_RING_INIT, "egui vertex staging"),
            index_ring: StagingRing::new(device, INDEX_RING_INIT, "egui index staging"),
            tex_ring: StagingRing::with_slots(device, TEX_RING_CAP, 2, "egui texture patch staging"),
            slots: std::array::from_fn(|_| None),
            textures: HashMap::default(),
            next_user_texture_id: 0,
            samplers: HashMap::default(),
            pending_tex_uploads: Vec::new(),
            callback_resources: egui_wgpu::CallbackResources::default(),
        }
    }

    pub fn update_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        id: epaint::TextureId,
        image_delta: &epaint::ImageDelta,
    ) {
        let width = image_delta.image.width() as u32;
        let height = image_delta.image.height() as u32;
        if width == 0 || height == 0 {
            return;
        }
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let data_bytes: &[u8] = match &image_delta.image {
            epaint::ImageData::Color(image) => {
                debug_assert_eq!(width as usize * height as usize, image.pixels.len());
                bytemuck::cast_slice(image.pixels.as_slice())
            }
        };

        let (texture, origin, bind_group) = if let Some(pos) = image_delta.pos {
            let Some(TextureEntry {
                texture: Some(texture),
                bind_group,
                options: Some(options),
            }) = self.textures.remove(&id)
            else {
                return;
            };
            let origin = wgpu::Origin3d {
                x: pos[0] as u32,
                y: pos[1] as u32,
                z: 0,
            };
            (
                texture,
                origin,
                if image_delta.options == options {
                    Some(bind_group)
                } else {
                    None
                },
            )
        } else {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("egui_texture"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
            });
            (texture, wgpu::Origin3d::ZERO, None)
        };

        let bind_group = bind_group.unwrap_or_else(|| {
            let sampler = self
                .samplers
                .entry(image_delta.options)
                .or_insert_with(|| create_sampler(image_delta.options, device));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("egui_texture_bind_group"),
                layout: &self.texture_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(
                            &texture.create_view(&wgpu::TextureViewDescriptor::default()),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        });

        let row_bytes = width * 4;
        let padded_bpr = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let padded_total = u64::from(padded_bpr) * u64::from(height);
        if padded_total <= TEX_RING_CAP {
            let mut padded = vec![0u8; padded_total as usize];
            if padded_bpr == row_bytes {
                padded.copy_from_slice(data_bytes);
            } else {
                for row in 0..height as usize {
                    let src = row * row_bytes as usize;
                    let dst = row * padded_bpr as usize;
                    padded[dst..dst + row_bytes as usize]
                        .copy_from_slice(&data_bytes[src..src + row_bytes as usize]);
                }
            }
            self.pending_tex_uploads.push(PendingTexUpload {
                texture: texture.clone(),
                origin,
                size,
                padded_bpr,
                data: padded,
            });
        } else {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin,
                    aspect: wgpu::TextureAspect::All,
                },
                data_bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row_bytes),
                    rows_per_image: Some(height),
                },
                size,
            );
            queue.submit([]);
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }

        self.textures.insert(
            id,
            TextureEntry {
                texture: Some(texture),
                bind_group,
                options: Some(image_delta.options),
            },
        );
    }

    pub fn free_texture(&mut self, id: &epaint::TextureId) {
        if let Some(texture) = self.textures.remove(id).and_then(|t| t.texture) {
            texture.destroy();
        }
    }

    pub fn register_native_texture(
        &mut self,
        device: &wgpu::Device,
        texture_view: &wgpu::TextureView,
        texture_filter: wgpu::FilterMode,
    ) -> epaint::TextureId {
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("egui_native_sampler"),
            mag_filter: texture_filter,
            min_filter: texture_filter,
            ..Default::default()
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("egui_native_texture_bind_group"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(texture_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let id = epaint::TextureId::User(self.next_user_texture_id);
        self.next_user_texture_id += 1;
        self.textures.insert(
            id,
            TextureEntry {
                texture: None,
                bind_group,
                options: None,
            },
        );
        id
    }

    pub fn clear_slot(&mut self, slot: PassSlot) {
        self.slots[slot as usize] = None;
    }

    pub fn flush_textures(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        if self.pending_tex_uploads.is_empty() {
            return;
        }
        for upload in self.pending_tex_uploads.drain(..) {
            let staged = self.tex_ring.stage_texture_copy(
                device,
                encoder,
                &upload.texture,
                upload.origin,
                upload.size,
                upload.padded_bpr,
                &upload.data,
            );
            if !staged {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &upload.texture,
                        mip_level: 0,
                        origin: upload.origin,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &upload.data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(upload.padded_bpr),
                        rows_per_image: Some(upload.size.height),
                    },
                    upload.size,
                );
            }
        }
        if self.pending_tex_uploads.capacity() > 16 {
            self.pending_tex_uploads.shrink_to_fit();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_slot(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        slot: PassSlot,
        paint_jobs: &[epaint::ClippedPrimitive],
        screen_descriptor: &egui_wgpu::ScreenDescriptor,
        upload_meshes: bool,
    ) {
        self.flush_textures(device, queue, encoder);

        let uniform = UniformBuffer {
            screen_size_in_points: [
                screen_descriptor.size_in_pixels[0] as f32 / screen_descriptor.pixels_per_point,
                screen_descriptor.size_in_pixels[1] as f32 / screen_descriptor.pixels_per_point,
            ],
            dithering: 1,
            predictable_texture_filtering: 0,
        };
        if uniform != self.previous_uniform {
            self.uniform_ring.stage(
                device,
                queue,
                encoder,
                &self.uniform_buffer,
                bytemuck::bytes_of(&uniform),
            );
            self.previous_uniform = uniform;
        }

        let mut callbacks: Vec<&dyn egui_wgpu::CallbackTrait> = Vec::new();
        let mut vertex_count = 0usize;
        let mut index_count = 0usize;
        for clipped in paint_jobs {
            match &clipped.primitive {
                Primitive::Mesh(mesh) => {
                    vertex_count += mesh.vertices.len();
                    index_count += mesh.indices.len();
                }
                Primitive::Callback(cb) => {
                    if let Some(wrapper) = cb.callback.downcast_ref::<PaintCallbackWrapper>() {
                        callbacks.push(wrapper.0.as_ref());
                    }
                }
            }
        }

        let slot_needs_init = self.slots[slot as usize].is_none();
        if (upload_meshes || slot_needs_init) && (vertex_count > 0 || index_count > 0) {
            let mesh_slot = self.slots[slot as usize].get_or_insert_with(|| MeshSlot::new(device));
            mesh_slot.index_slices.clear();
            mesh_slot.vertex_slices.clear();

            if index_count > 0 {
                let raw_size = (std::mem::size_of::<u32>() * index_count) as u64;
                let required = raw_size.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
                if mesh_slot.index_capacity < required {
                    mesh_slot.index_capacity = (mesh_slot.index_capacity * 2).max(required);
                    mesh_slot.index_buffer = create_index_buffer(device, mesh_slot.index_capacity);
                }
                self.index_ring
                    .ensure_capacity(device, required, "egui index staging");
                self.index_ring.stage_with(
                    device,
                    queue,
                    encoder,
                    &mesh_slot.index_buffer,
                    required,
                    |mut dst| {
                        let mut offset = 0usize;
                        for clipped in paint_jobs {
                            if let Primitive::Mesh(mesh) = &clipped.primitive {
                                let bytes: &[u8] = bytemuck::cast_slice(&mesh.indices);
                                let end = offset + bytes.len();
                                dst.slice(offset..end).copy_from_slice(bytes);
                                mesh_slot.index_slices.push(offset..end);
                                offset = end;
                            }
                        }
                        if offset < dst.len() {
                            dst.slice(offset..).fill(0);
                        }
                    },
                );
            }

            if vertex_count > 0 {
                let raw_size = (std::mem::size_of::<Vertex>() * vertex_count) as u64;
                let required = raw_size.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
                if mesh_slot.vertex_capacity < required {
                    mesh_slot.vertex_capacity = (mesh_slot.vertex_capacity * 2).max(required);
                    mesh_slot.vertex_buffer =
                        create_vertex_buffer(device, mesh_slot.vertex_capacity);
                }
                self.vertex_ring
                    .ensure_capacity(device, required, "egui vertex staging");
                self.vertex_ring.stage_with(
                    device,
                    queue,
                    encoder,
                    &mesh_slot.vertex_buffer,
                    required,
                    |mut dst| {
                        let mut offset = 0usize;
                        for clipped in paint_jobs {
                            if let Primitive::Mesh(mesh) = &clipped.primitive {
                                let bytes: &[u8] = bytemuck::cast_slice(&mesh.vertices);
                                let end = offset + bytes.len();
                                dst.slice(offset..end).copy_from_slice(bytes);
                                mesh_slot.vertex_slices.push(offset..end);
                                offset = end;
                            }
                        }
                        if offset < dst.len() {
                            dst.slice(offset..).fill(0);
                        }
                    },
                );
            }
        }

        let mut extra_cmds = Vec::new();
        for cb in &callbacks {
            extra_cmds.extend(cb.prepare(
                device,
                queue,
                screen_descriptor,
                encoder,
                &mut self.callback_resources,
            ));
        }
        for cb in &callbacks {
            extra_cmds.extend(cb.finish_prepare(
                device,
                queue,
                encoder,
                &mut self.callback_resources,
            ));
        }
        if !extra_cmds.is_empty() {
            queue.submit(extra_cmds);
        }
    }

    pub fn render_slot(
        &self,
        render_pass: &mut wgpu::RenderPass<'static>,
        slot: PassSlot,
        paint_jobs: &[epaint::ClippedPrimitive],
        screen_descriptor: &egui_wgpu::ScreenDescriptor,
    ) {
        let pixels_per_point = screen_descriptor.pixels_per_point;
        let size_in_pixels = screen_descriptor.size_in_pixels;
        let mesh_slot = self.slots[slot as usize].as_ref();
        let mut index_slices = mesh_slot.map(|s| s.index_slices.iter());
        let mut vertex_slices = mesh_slot.map(|s| s.vertex_slices.iter());
        let mut needs_reset = true;

        for epaint::ClippedPrimitive {
            clip_rect,
            primitive,
        } in paint_jobs
        {
            if needs_reset {
                render_pass.set_viewport(
                    0.0,
                    0.0,
                    size_in_pixels[0] as f32,
                    size_in_pixels[1] as f32,
                    0.0,
                    1.0,
                );
                render_pass.set_pipeline(&self.pipeline);
                render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                needs_reset = false;
            }

            let rect = ScissorRect::new(clip_rect, pixels_per_point, size_in_pixels);
            if rect.width == 0 || rect.height == 0 {
                if let Primitive::Mesh(_) = primitive {
                    if let Some(it) = index_slices.as_mut() {
                        let _ = it.next();
                    }
                    if let Some(it) = vertex_slices.as_mut() {
                        let _ = it.next();
                    }
                }
                continue;
            }
            render_pass.set_scissor_rect(rect.x, rect.y, rect.width, rect.height);

            match primitive {
                Primitive::Mesh(mesh) => {
                    let Some(ms) = mesh_slot else { continue };
                    let Some(idx_slice) = index_slices.as_mut().and_then(|it| it.next()) else {
                        continue;
                    };
                    let Some(vtx_slice) = vertex_slices.as_mut().and_then(|it| it.next()) else {
                        continue;
                    };
                    if let Some(TextureEntry { bind_group, .. }) = self.textures.get(&mesh.texture_id) {
                        render_pass.set_bind_group(1, bind_group, &[]);
                        render_pass.set_index_buffer(
                            ms.index_buffer.slice(idx_slice.start as u64..idx_slice.end as u64),
                            wgpu::IndexFormat::Uint32,
                        );
                        render_pass.set_vertex_buffer(
                            0,
                            ms.vertex_buffer.slice(vtx_slice.start as u64..vtx_slice.end as u64),
                        );
                        render_pass.draw_indexed(0..mesh.indices.len() as u32, 0, 0..1);
                    }
                }
                Primitive::Callback(callback) => {
                    let Some(wrapper) = callback.callback.downcast_ref::<PaintCallbackWrapper>()
                    else {
                        continue;
                    };
                    let info = egui::PaintCallbackInfo {
                        viewport: callback.rect,
                        clip_rect: *clip_rect,
                        pixels_per_point,
                        screen_size_px: size_in_pixels,
                    };
                    let viewport_px = info.viewport_in_pixels();
                    if viewport_px.width_px > 0 && viewport_px.height_px > 0 {
                        needs_reset = true;
                        render_pass.set_viewport(
                            viewport_px.left_px as f32,
                            viewport_px.top_px as f32,
                            viewport_px.width_px as f32,
                            viewport_px.height_px as f32,
                            0.0,
                            1.0,
                        );
                        wrapper.0.paint(info, render_pass, &self.callback_resources);
                    }
                }
            }
        }

        render_pass.set_scissor_rect(0, 0, size_in_pixels[0], size_in_pixels[1]);
    }

    pub fn remap_submitted(&mut self) {
        self.uniform_ring.remap_submitted();
        self.vertex_ring.remap_submitted();
        self.index_ring.remap_submitted();
        self.tex_ring.remap_submitted();
    }

    pub fn shrink_idle_buffers(&mut self, device: &wgpu::Device) {
        self.vertex_ring.shrink_if_over(
            device,
            VERTEX_RING_IDLE_CAP,
            VERTEX_RING_INIT,
            "egui vertex staging",
        );
        self.index_ring.shrink_if_over(
            device,
            INDEX_RING_IDLE_CAP,
            INDEX_RING_INIT,
            "egui index staging",
        );
        if let Some(main) = self.slots[PassSlot::Main as usize].as_mut() {
            main.shrink_if_over(device);
        }
        for slot in [PassSlot::Underlay, PassSlot::Backdrop, PassSlot::Tube, PassSlot::Overlay, PassSlot::Clock] {
            self.slots[slot as usize] = None;
        }
    }
}

fn create_sampler(
    options: epaint::textures::TextureOptions,
    device: &wgpu::Device,
) -> wgpu::Sampler {
    let mag_filter = match options.magnification {
        epaint::textures::TextureFilter::Nearest => wgpu::FilterMode::Nearest,
        epaint::textures::TextureFilter::Linear => wgpu::FilterMode::Linear,
    };
    let min_filter = match options.minification {
        epaint::textures::TextureFilter::Nearest => wgpu::FilterMode::Nearest,
        epaint::textures::TextureFilter::Linear => wgpu::FilterMode::Linear,
    };
    let address_mode = match options.wrap_mode {
        epaint::textures::TextureWrapMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        epaint::textures::TextureWrapMode::Repeat => wgpu::AddressMode::Repeat,
        epaint::textures::TextureWrapMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("egui sampler"),
        mag_filter,
        min_filter,
        address_mode_u: address_mode,
        address_mode_v: address_mode,
        ..Default::default()
    })
}

fn create_vertex_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("egui_vertex_buffer"),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        size,
        mapped_at_creation: false,
    })
}

fn create_index_buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("egui_index_buffer"),
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        size,
        mapped_at_creation: false,
    })
}

struct ScissorRect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl ScissorRect {
    fn new(clip_rect: &epaint::Rect, pixels_per_point: f32, target_size: [u32; 2]) -> Self {
        let clip_min_x = (pixels_per_point * clip_rect.min.x).round() as u32;
        let clip_min_y = (pixels_per_point * clip_rect.min.y).round() as u32;
        let clip_max_x = (pixels_per_point * clip_rect.max.x).round() as u32;
        let clip_max_y = (pixels_per_point * clip_rect.max.y).round() as u32;

        let clip_min_x = clip_min_x.clamp(0, target_size[0]);
        let clip_min_y = clip_min_y.clamp(0, target_size[1]);
        let clip_max_x = clip_max_x.clamp(clip_min_x, target_size[0]);
        let clip_max_y = clip_max_y.clamp(clip_min_y, target_size[1]);

        Self {
            x: clip_min_x,
            y: clip_min_y,
            width: clip_max_x - clip_min_x,
            height: clip_max_y - clip_min_y,
        }
    }
}

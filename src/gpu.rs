use crate::crt::Layers;
use crate::frame_cache::CachedFrame;
use crate::scene::Scene;
use crate::shared::{SharedFrames, Source};
use crate::startup::Paint;
use crate::catalog_clips::CatalogClips;
use crate::catalog_video::VideoClips;
use crate::wallpapers::{FAN_CACHE, POSTER_CACHE, PosterKey, ROWS};
use bytemuck::{Pod, Zeroable};
use image::ImageDecoder;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    error::Error,
    fs::File,
    hash::{DefaultHasher, Hasher},
    io::BufReader,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use wgpu::util::{DeviceExt, TextureDataOrder};
use winit::{dpi::PhysicalSize, window::Window};

#[path = "shader_source.rs"]
mod shader_source;
#[path = "video_planes.rs"]
mod video_planes;
#[path = "dock/texture.rs"]
pub mod dock_preview;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawOutcome {
    Skipped,
    VideoOnly,
    Full,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Params {
    pub screen: [f32; 4],
    pub frame: [f32; 4],
    pub button: [f32; 4],
    pub glass: [f32; 4],
    pub state: [f32; 4],
    pub glyphs: [[u32; 4]; 8],
    pub motion: [[f32; 4]; 8],
    pub next_button: [f32; 4],
    pub next_state: [f32; 4],
    pub next_glyphs: [[u32; 4]; 8],
    pub title_phase: [f32; 4],
    pub title_nav: [f32; 4],
    pub title_tabs: [[f32; 4]; 5],
    pub title_tints: [[f32; 4]; 2],
    pub title_glows: [[f32; 4]; 2],
    pub title_opacity: [[f32; 4]; 2],
    pub title_controls: [f32; 4],
    pub monitor_rect: [f32; 4],
    pub monitor_view: [f32; 4],
    pub monitor_crt: Layers,
    pub monitor_ui: [f32; 4],
    pub monitor_rows: [[u32; 4]; crate::titlebar::monitor::VISIBLE_ROWS],
    pub dock_view: [f32; 4],
    pub dock_phase: [f32; 4],
    pub dock_play: [f32; 4],
    pub dock_tip: [f32; 4],
    pub dock_hot: [[f32; 4]; 4],
    pub dock_scale: [[f32; 4]; 2],
    pub dock_fx: [f32; 4],
    pub dock_pulse: [f32; 4],
    /// Play label hover (letter spacing/scale), its own eased transition.
    pub dock_label: [f32; 4],
    pub play: crate::dock::play::Frame,
    pub audio_bar_view: [f32; 4], // Column pitch, highest visible y, tip feather, reserved.
    pub audio_bands: [[f32; 4]; crate::audio_bars::VECTORS],
    pub wall_rect: [f32; 4],
    pub wall_crt: Layers,
    pub wall_fade: [f32; 4],
    pub wall_state: [f32; 4],
    pub wall_grid: [f32; 4],
    pub wall_ui: [u32; 4],
    pub wall_catalog: [u32; 4],
    pub wall_details: [u32; 4],
    pub wall_glows: [u32; 4],
    pub wall_sources: [u32; 4],
    pub wall_scrollbar: [f32; 4],
    /// Contagion transition (bridge/wallfx.py maps): [t, on, glow, -],
    /// [ember rgb, seed], reserved.
    pub wall_fx: [[f32; 4]; 4],
    pub home_view: [f32; 4],
    pub home_state: [f32; 4],
    pub home_toolbar: [f32; 4],
    pub home_toolbar_view: [f32; 4],
    pub home_toolbar_rects: [[f32; 4]; 6],
    pub home_phase: [f32; 4],
    pub theme: [[f32; 4]; 2],
    pub home_rects: [[f32; 4]; 5],
    pub home_images: [[u32; 4]; 5],
    pub home_controls: [[f32; 4]; 10],
    pub home_text: [crate::home::Text; 18],
    pub wall_rows: [[u32; 4]; crate::wallpapers::LINES],
    pub wall_words: [[u32; 4]; 2 * crate::wallpapers::LINES],
    pub wall_advances: [[u32; 4]; 2 * crate::wallpapers::LINES],
    pub wall_sizes: [[u32; 4]; crate::wallpapers::ROWS.div_ceil(4)],
    pub skwd_meta: [u32; 4],
    pub skwd_chrome: [u32; 4],
    pub skwd_fx: [f32; 4],
    pub skwd_bar: [[f32; 4]; crate::wallpapers::SKWD_BAR_CELLS],
    pub skwd_rects: [[f32; 4]; crate::wallpapers::SKWD_CARDS],
    pub skwd_poses: [[f32; 4]; crate::wallpapers::SKWD_CARDS],
    pub skwd_art: [[u32; 4]; crate::wallpapers::SKWD_CARDS], // Outgoing poster, flags, mode; reel cut.
}

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn load_ui_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bytes: &[u8],
    name: &str,
) -> Result<wgpu::TextureView> {
    let data = std::io::Cursor::new(bytes);
    let mut reader = png::Decoder::new(data).read_info()?;
    let mut pixels = vec![0; reader.output_buffer_size().ok_or("Atlas inválido")?];
    let info = reader.next_frame(&mut pixels)?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err("El atlas de interfaz debe ser RGBA de 8 bits".into());
    }
    Ok(device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some(name),
                size: wgpu::Extent3d {
                    width: info.width,
                    height: info.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            &pixels[..info.buffer_size()],
        )
        .create_view(&Default::default()))
}

const DEFAULT_RING_SLOTS: usize = 4;

struct UniformStagingSlot {
    buffer: wgpu::Buffer,
    ready: Arc<AtomicBool>,
    pending_remap: bool,
}

/// Fixed mapped staging ring so uploads reuse the exact same host-visible pages
/// instead of allocating from wgpu's 4 MiB upload heap each frame.
pub(crate) struct StagingRing {
    slots: Vec<UniformStagingSlot>,
    next: usize,
    capacity: u64,
}

impl StagingRing {
    pub(crate) fn new(device: &wgpu::Device, size: u64, label_prefix: &'static str) -> Self {
        Self::with_slots(device, size, DEFAULT_RING_SLOTS, label_prefix)
    }

    pub(crate) fn with_slots(
        device: &wgpu::Device,
        size: u64,
        slot_count: usize,
        label_prefix: &'static str,
    ) -> Self {
        let count = slot_count.max(2);
        let size = size
            .max(wgpu::COPY_BUFFER_ALIGNMENT)
            .next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        let slots = (0..count)
            .map(|_| UniformStagingSlot {
                buffer: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label_prefix),
                    size,
                    usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: true,
                }),
                ready: Arc::new(AtomicBool::new(true)),
                pending_remap: false,
            })
            .collect();
        Self { slots, next: 0, capacity: size }
    }

    pub(crate) fn ensure_capacity(&mut self, device: &wgpu::Device, min_size: u64, label_prefix: &'static str) {
        let aligned = min_size
            .max(wgpu::COPY_BUFFER_ALIGNMENT)
            .next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        if aligned > self.capacity {
            *self = Self::with_slots(device, aligned.next_power_of_two(), self.slots.len(), label_prefix);
        }
    }

    pub(crate) fn shrink_if_over(
        &mut self,
        device: &wgpu::Device,
        max_keep: u64,
        reset_to: u64,
        label_prefix: &'static str,
    ) {
        if self.capacity > max_keep {
            *self = Self::with_slots(device, reset_to, self.slots.len(), label_prefix);
        }
    }

    fn pick_slot(&mut self, device: &wgpu::Device) -> Option<usize> {
        let n = self.slots.len();
        if self.slots[self.next].pending_remap
            || !self.slots[self.next].ready.load(Ordering::Acquire)
        {
            let _ = device.poll(wgpu::PollType::Poll);
        }
        (0..n)
            .map(|offset| (self.next + offset) % n)
            .find(|&idx| {
                let slot = &self.slots[idx];
                !slot.pending_remap && slot.ready.load(Ordering::Acquire)
            })
    }

    pub(crate) fn stage(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        dst: &wgpu::Buffer,
        data: &[u8],
    ) {
        if data.is_empty() {
            return;
        }
        let len = data.len() as u64;
        if !len.is_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT) || len > self.capacity {
            queue.write_buffer(dst, 0, data);
            return;
        }
        let Some(idx) = self.pick_slot(device) else {
            queue.write_buffer(dst, 0, data);
            return;
        };
        let slot = &mut self.slots[idx];
        {
            let mut view = slot.buffer.slice(..len).get_mapped_range_mut();
            view.copy_from_slice(data);
        }
        slot.buffer.unmap();
        slot.ready.store(false, Ordering::Release);
        slot.pending_remap = true;
        encoder.copy_buffer_to_buffer(&slot.buffer, 0, dst, 0, len);
        self.next = (idx + 1) % self.slots.len();
    }

    pub(crate) fn stage_with<F: FnOnce(wgpu::WriteOnly<'_, [u8]>)>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        dst: &wgpu::Buffer,
        byte_len: u64,
        fill: F,
    ) {
        if byte_len == 0 {
            return;
        }
        let aligned = byte_len.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        if aligned <= self.capacity
            && aligned <= dst.size()
            && let Some(idx) = self.pick_slot(device)
        {
            let slot = &mut self.slots[idx];
            {
                let mut view = slot.buffer.slice(..aligned).get_mapped_range_mut();
                fill(view.slice(..));
            }
            slot.buffer.unmap();
            slot.ready.store(false, Ordering::Release);
            slot.pending_remap = true;
            encoder.copy_buffer_to_buffer(&slot.buffer, 0, dst, 0, aligned);
            self.next = (idx + 1) % self.slots.len();
            return;
        }
        if let Some(mut staging) = std::num::NonZeroU64::new(aligned)
            .and_then(|sz| queue.write_buffer_with(dst, 0, sz))
        {
            fill(staging.slice(..));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn stage_texture_copy(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        origin: wgpu::Origin3d,
        size: wgpu::Extent3d,
        padded_bpr: u32,
        data: &[u8],
    ) -> bool {
        let len = data.len() as u64;
        if len == 0 || len > self.capacity {
            return false;
        }
        let aligned = len.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        if aligned > self.capacity {
            return false;
        }
        let Some(idx) = self.pick_slot(device) else {
            return false;
        };
        let slot = &mut self.slots[idx];
        {
            let mut view = slot.buffer.slice(..aligned).get_mapped_range_mut();
            view.slice(..data.len()).copy_from_slice(data);
        }
        slot.buffer.unmap();
        slot.ready.store(false, Ordering::Release);
        slot.pending_remap = true;
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(size.height),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin,
                aspect: wgpu::TextureAspect::All,
            },
            size,
        );
        self.next = (idx + 1) % self.slots.len();
        true
    }

    pub(crate) fn remap_submitted(&mut self) {
        for slot in &mut self.slots {
            if slot.pending_remap {
                slot.pending_remap = false;
                let ready = Arc::clone(&slot.ready);
                slot.buffer.slice(..).map_async(wgpu::MapMode::Write, move |res| {
                    if res.is_ok() {
                        ready.store(true, Ordering::Release);
                    }
                });
            }
        }
    }
}

pub struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    home_pipeline: wgpu::RenderPipeline,
    wallpaper_pipeline: wgpu::RenderPipeline,
    glass_capture_pipeline: wgpu::RenderPipeline,
    glass_blur: Option<GlassBlur>,
    last_blur: Option<(Instant, [f32; 4], [f32; 4])>,
    modal_blur: Option<ModalBlur>,
    ui_cache: Option<UiCache>,
    video_pipeline: Option<wgpu::RenderPipeline>,
    overlay_pipeline: Option<wgpu::RenderPipeline>,
    audio_bars_pipeline: wgpu::RenderPipeline,
    titlebar_overlay_pipeline: wgpu::RenderPipeline,
    dock_tip_overlay_pipeline: wgpu::RenderPipeline,
    wallpapers_overlay_pipeline: wgpu::RenderPipeline,
    modal_overlay_pipeline: wgpu::RenderPipeline,
    background_only: bool,
    present_copy: bool,
    present_copy_supported: bool,
    video_planes: Option<video_planes::VideoPlanes>,
    video_planes_layered: bool,
    video_planes_failed: bool,
    last_ui_present: Option<(Instant, u64)>,
    last_ui_crop: [f32; 4],
    last_video_uniform_hash: Option<u64>,
    pub dock_preview: dock_preview::Preview,
    pub profile: crate::profile::PaintGpu,
    source_size: [u32; 2],
    source_format: wgpu::TextureFormat,
    timings: Option<PassTimings>,
    layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    uniform_ring: StagingRing,
    bindings: Option<wgpu::BindGroup>,
    sampler: wgpu::Sampler,
    mask: wgpu::TextureView,
    title_atlas: wgpu::TextureView,
    dock_atlas: wgpu::TextureView,
    crt_atlas: wgpu::TextureView,
    home_atlas: wgpu::TextureView,
    source: wgpu::TextureView,
    source_texture: wgpu::Texture,
    shared_import: Option<wgpu::Texture>,
    empty_posters: wgpu::TextureView,
    posters: CatalogArt<POSTER_CACHE>,
    fan_previews: Option<CatalogArt<FAN_CACHE>>,
    /// Clips from before H.264 (`.ikc`), shown until their H.264 version exists.
    catalog_loops: Option<CatalogClips>,
    catalog_loops_idle_since: Option<Instant>,
    catalog_video: Option<VideoClips>,
    /// The GPU can't decode catalog clips; don't retry on every frame.
    catalog_video_failed: bool,
    frames: Option<SharedFrames>,
    outgoing: Option<wgpu::TextureView>,
    /// Transition maps (field, line) while a wallfx transition runs.
    fx_maps: Option<[wgpu::TextureView; 2]>,
    startup: Option<StartupPainter>,
}

struct StartupPainter {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    buffer: wgpu::Buffer,
    uniform_ring: StagingRing,
    bindings: wgpu::BindGroup,
}

struct GlassBlur {
    source: wgpu::TextureView,
    horizontal: wgpu::TextureView,
    filtered: wgpu::TextureView,
    passes: [(wgpu::RenderPipeline, wgpu::BindGroup); 2],
}

impl GlassBlur {
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

    fn new(device: &wgpu::Device, sampler: &wgpu::Sampler) -> Self {
        // The 544×158 panel plus 32 logical pixels of padding on each side,
        // rendered at half resolution. See glass_capture_rect in demo.wgsl.
        Self::with_size(device, sampler, [304, 111])
    }

    fn with_size(device: &wgpu::Device, sampler: &wgpu::Sampler, [width, height]: [u32; 2]) -> Self {
        let surface = |label| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: width.max(1),
                    height: height.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: Self::FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }).create_view(&Default::default())
        };
        let source = surface("Panel backdrop capture");
        let horizontal = surface("Panel backdrop horizontal blur");
        let filtered = surface("Panel backdrop finished blur");
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Panel backdrop Gaussian blur"),
            source: wgpu::ShaderSource::Wgsl(include_str!("glass_blur.wgsl").into()),
        });
        let make_pass = |entry, input| {
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Panel backdrop Gaussian blur"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(Self::FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Panel backdrop source and sampler"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(input),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            });
            (pipeline, bindings)
        };
        let passes = [make_pass("horizontal", &source), make_pass("vertical", &horizontal)];
        Self { source, horizontal, filtered, passes }
    }

    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        capture: &wgpu::RenderPipeline,
        wallpaper: &wgpu::BindGroup,
    ) {
        let [(horizontal, h_source), (vertical, v_source)] = &self.passes;
        for (target, pipeline, bindings) in [
            (&self.source, capture, wallpaper),
            (&self.horizontal, horizontal, h_source),
            (&self.filtered, vertical, v_source),
        ] {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Panel backdrop"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::DontCare(unsafe { wgpu::LoadOpDontCare::enabled() }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bindings, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

struct ModalBlur {
    scene_tex: wgpu::Texture,
    blur: GlassBlur,
    downsample_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    veil_pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    scene_bind: wgpu::BindGroup,
    blur_bind: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    uniform_ring: StagingRing,
    vertex_buf: wgpu::Buffer,
    vertex_ring: StagingRing,
    vertex_capacity: usize,
    size: [u32; 2],
    blur_size: [u32; 2],
    backdrop_stamp: Option<u64>,
}

impl ModalBlur {
    fn blur_dimensions(size: [u32; 2], dpi: f32) -> [u32; 2] {
        let d = dpi.max(0.5);
        let logical_w = size[0] as f32 / d;
        let logical_h = size[1] as f32 / d;
        [
            (logical_w * 0.75).round().clamp(64.0, size[0].max(1) as f32) as u32,
            (logical_h * 0.75).round().clamp(64.0, size[1].max(1) as f32) as u32,
        ]
    }

    fn make_scene_texture(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        [width, height]: [u32; 2],
    ) -> wgpu::Texture {
        let encoded = format.remove_srgb_suffix();
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Modal backdrop scene"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[encoded],
        })
    }

    fn make_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        uniform_buf: &wgpu::Buffer,
        label: &str,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform_buf.as_entire_binding(),
                },
            ],
        })
    }

    fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sampler: &wgpu::Sampler,
        size: [u32; 2],
        dpi: f32,
    ) -> Self {
        let blur_size = Self::blur_dimensions(size, dpi);
        let scene_tex = Self::make_scene_texture(device, format, size);
        let scene_view = scene_tex.create_view(&Default::default());
        let blur = GlassBlur::with_size(device, sampler, blur_size);
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Modal backdrop uniforms"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vertex_capacity = 96;
        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Modal backdrop strip vertices"),
            size: (vertex_capacity * 16) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Modal backdrop bind layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Modal backdrop pipeline layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Modal backdrop blur shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("modal_blur.wgsl").into()),
        });
        let make_fullscreen = |entry, target_format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_fullscreen"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_format,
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
            })
        };
        let veil_attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 8,
                shader_location: 1,
            },
        ];
        let veil_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Modal backdrop blur veil"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_veil"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &veil_attrs,
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_veil"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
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
        let scene_bind = Self::make_bind_group(
            device,
            &bind_layout,
            &scene_view,
            sampler,
            &uniform_buf,
            "Modal scene bind group",
        );
        let blur_bind = Self::make_bind_group(
            device,
            &bind_layout,
            &blur.filtered,
            sampler,
            &uniform_buf,
            "Modal blur bind group",
        );
        Self {
            scene_tex,
            blur,
            downsample_pipeline: make_fullscreen("fs_downsample", GlassBlur::FORMAT),
            blit_pipeline: make_fullscreen("fs_blit", format),
            veil_pipeline,
            bind_layout,
            scene_bind,
            blur_bind,
            uniform_buf,
            uniform_ring: StagingRing::new(device, 16, "Modal uniform staging"),
            vertex_buf,
            vertex_ring: StagingRing::new(device, (vertex_capacity * 16) as u64, "Modal vertex staging"),
            vertex_capacity,
            size,
            blur_size,
            backdrop_stamp: None,
        }
    }

    fn ensure_size(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sampler: &wgpu::Sampler,
        size: [u32; 2],
        dpi: f32,
    ) {
        let blur_size = Self::blur_dimensions(size, dpi);
        if self.size != size {
            self.scene_tex = Self::make_scene_texture(device, format, size);
            let scene_view = self.scene_tex.create_view(&Default::default());
            self.scene_bind = Self::make_bind_group(
                device,
                &self.bind_layout,
                &scene_view,
                sampler,
                &self.uniform_buf,
                "Modal scene bind group",
            );
            self.size = size;
            self.backdrop_stamp = None;
        }
        if self.blur_size != blur_size {
            self.blur = GlassBlur::with_size(device, sampler, blur_size);
            self.blur_bind = Self::make_bind_group(
                device,
                &self.bind_layout,
                &self.blur.filtered,
                sampler,
                &self.uniform_buf,
                "Modal blur bind group",
            );
            self.blur_size = blur_size;
            self.backdrop_stamp = None;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        target: &wgpu::Texture,
        format: wgpu::TextureFormat,
        window: &Window,
        alpha: f32,
        top_y: f32,
        update_blur: bool,
    ) {
        let dpi = crate::ui_scale(window);
        let [w, h] = [self.size[0].max(1) as f32, self.size[1].max(1) as f32];
        let [logical_w, logical_h] = [w / dpi, h / dpi];
        let uniform_data = [
            alpha.clamp(0.0, 1.0),
            (top_y.max(52.0) * dpi / h).clamp(0.0, 1.0),
            0.35 / w,
            0.35 / h,
        ];
        self.uniform_ring.stage(device, queue, encoder, &self.uniform_buf, bytemuck::cast_slice(&uniform_data));

        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(logical_w, logical_h));
        let columns = crate::dock::backdrop_strip_columns(bounds, window, top_y);
        let mut verts: Vec<[f32; 4]> = Vec::with_capacity(columns.len().saturating_sub(1) * 6);
        let to_vert = |p: egui::Pos2| -> [f32; 4] {
            let u = (p.x / logical_w).clamp(0.0, 1.0);
            let v = (p.y / logical_h).clamp(0.0, 1.0);
            [u * 2.0 - 1.0, 1.0 - v * 2.0, u, v]
        };
        for pair in columns.windows(2) {
            let (t0, b0) = pair[0];
            let (t1, b1) = pair[1];
            let (vt0, vb0, vt1, vb1) = (to_vert(t0), to_vert(b0), to_vert(t1), to_vert(b1));
            verts.extend_from_slice(&[vt0, vb0, vt1, vb0, vb1, vt1]);
        }
        if verts.len() > self.vertex_capacity {
            self.vertex_capacity = verts.len().next_power_of_two();
            self.vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Modal backdrop strip vertices"),
                size: (self.vertex_capacity * 16) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if !verts.is_empty() {
            let vbytes: &[u8] = bytemuck::cast_slice(&verts);
            self.vertex_ring.ensure_capacity(device, vbytes.len() as u64, "Modal vertex staging");
            self.vertex_ring.stage(device, queue, encoder, &self.vertex_buf, vbytes);
        }

        if update_blur {
            self.blur.encode(encoder, &self.downsample_pipeline, &self.scene_bind);
        }

        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Modal backdrop composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::DontCare(unsafe { wgpu::LoadOpDontCare::enabled() }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.blit_pipeline);
        pass.set_bind_group(0, &self.scene_bind, &[]);
        pass.draw(0..3, 0..1);
        if !verts.is_empty() {
            pass.set_pipeline(&self.veil_pipeline);
            pass.set_bind_group(0, &self.blur_bind, &[]);
            pass.set_vertex_buffer(0, self.vertex_buf.slice(0..(verts.len() * 16) as u64));
            pass.draw(0..verts.len() as u32, 0..1);
        }
    }

    fn remap_submitted(&mut self) {
        self.uniform_ring.remap_submitted();
        self.vertex_ring.remap_submitted();
    }
}

struct UiCache {
    pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    size: [u32; 2],
}

impl UiCache {
    fn make_target(device: &wgpu::Device, format: wgpu::TextureFormat, size: [u32; 2]) -> wgpu::Texture {
        let encoded = format.remove_srgb_suffix();
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Cached UI overlay"),
            size: wgpu::Extent3d {
                width: size[0].max(1),
                height: size[1].max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[encoded],
        })
    }

    fn make_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        texture: &wgpu::Texture,
        format: wgpu::TextureFormat,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format.remove_srgb_suffix()),
            ..Default::default()
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("UI cache bind group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sampler: &wgpu::Sampler,
        size: [u32; 2],
    ) -> Self {
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("UI cache bind layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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
            label: Some("UI cache pipeline layout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("UI cache composite shader"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@fragment fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / vec2<f32>(textureDimensions(tex));
    return textureSampleLevel(tex, samp, uv, 0.0);
}
"#
                .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("UI cache composite"),
            layout: Some(&pipeline_layout),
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
                    format: format.remove_srgb_suffix(),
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
        let texture = Self::make_target(device, format, size);
        let bind_group = Self::make_bind_group(device, &bind_layout, &texture, format, sampler);
        Self {
            pipeline,
            bind_layout,
            texture,
            bind_group,
            size,
        }
    }

    fn ensure_size(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        sampler: &wgpu::Sampler,
        size: [u32; 2],
    ) -> bool {
        if self.size == size {
            return false;
        }
        self.texture = Self::make_target(device, format, size);
        self.bind_group = Self::make_bind_group(device, &self.bind_layout, &self.texture, format, sampler);
        self.size = size;
        true
    }

    fn composite(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        view_format: wgpu::TextureFormat,
    ) {
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(view_format),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("UI cache composite"),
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
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

// Benchmark adjacent real frames on the same GPU clock, alternating which
// path goes first. Normal playback allocates no queries or readback buffers.
struct PassTimings {
    query: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    count: Cell<u32>,
}

impl StartupPainter {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Startup transition"),
            source: wgpu::ShaderSource::Wgsl(include_str!("startup.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Startup transition"),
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
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Startup geometry"),
            size: std::mem::size_of::<Paint>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let uniform_ring = StagingRing::new(
            device,
            std::mem::size_of::<Paint>() as u64,
            "Startup uniform staging",
        );
        Self {
            format,
            pipeline,
            buffer,
            uniform_ring,
            bindings,
        }
    }

    fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        target: &wgpu::Texture,
        paint: &Paint,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        self.uniform_ring.stage(device, queue, encoder, &self.buffer, bytemuck::bytes_of(paint));
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.format),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Startup transition"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bindings, &[]);
        pass.draw(0..3, 0..1);
    }

    fn remap_submitted(&mut self) {
        self.uniform_ring.remap_submitted();
    }
}

// Window-thread uploads are capped; disk reads and image decoding stay on
// the worker. Keep layers by key so scroll never reuploads an existing card.
struct CatalogArt<const N: usize> {
    texture: Option<(wgpu::Texture, wgpu::TextureView)>,
    keys: [PosterKey; N],
    used: [u64; N],
    epoch: u64,
    wanted: [PosterKey; N],
    last_fast_scrolling: bool,
    loader: Option<ArtLoader>,
    idle_since: Option<Instant>,
    retry_at: Instant,
    size: [u32; 2],
}

struct ArtLoader {
    tx: mpsc::Sender<(PosterKey, PathBuf)>,
    rx: mpsc::Receiver<(PosterKey, Option<Vec<u8>>)>,
    recycle: mpsc::SyncSender<Vec<u8>>,
    pending: HashSet<PosterKey>,
    retry: HashMap<PosterKey, Instant>,
}

impl ArtLoader {
    fn new([width, height]: [u32; 2]) -> Self {
        let workers = if width >= 1024 { 4 } else { 1 };
        let (tx, requests) = mpsc::channel::<(PosterKey, PathBuf)>();
        let requests = Arc::new(std::sync::Mutex::new(requests));
        let (results, rx) = mpsc::channel();
        let (recycle, recycled) = mpsc::sync_channel::<Vec<u8>>(if workers > 1 { 8 } else { 1 });
        let recycled = Arc::new(std::sync::Mutex::new(recycled));
        for worker in 0..workers {
            let requests = Arc::clone(&requests);
            let results = results.clone();
            let recycled = Arc::clone(&recycled);
            let _ = std::thread::Builder::new()
                .name(format!("ika-poster-decode-{worker}"))
                .spawn(move || {
                    let mut rgb = Vec::new();
                    loop {
                        let Ok((key, path)) = requests.lock().unwrap().recv() else { break };
                        let pixels = (|| {
                            let ikfn = path.with_extension("ikfn");
                            if let Ok(bytes) = std::fs::read(&ikfn)
                                && bytes.len() > 12
                                && &bytes[..4] == b"IKFN"
                            {
                                let w = u16::from_le_bytes([bytes[4], bytes[5]]) as u32;
                                let h = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
                                let cam = bytes[8];
                                if (1..=width).contains(&w) && (1..height).contains(&h) {
                                    let dec = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(&bytes[12..])).ok()?;
                                    if dec.dimensions() == (w, h) {
                                        rgb.resize(dec.total_bytes() as usize, 0);
                                        dec.read_image(&mut rgb).ok()?;
                                        let mut buf = recycled.lock().unwrap().try_recv().unwrap_or_default();
                                        let total = (width * height * 4) as usize;
                                        buf.resize(total, 0);
                                        if w < width || h < height - 1 {
                                            buf.fill(0);
                                        } else {
                                            let row_start = ((height - 1) * width * 4) as usize;
                                            buf[row_start..].fill(0);
                                        }
                                        let src_stride = (w * 3) as usize;
                                        let dst_stride = (width * 4) as usize;
                                        for y in 0..h as usize {
                                            let srow = &rgb[y * src_stride..(y + 1) * src_stride];
                                            let drow = &mut buf[y * dst_stride..y * dst_stride + (w as usize) * 4];
                                            for (s, d) in srow.chunks_exact(3).zip(drow.chunks_exact_mut(4)) {
                                                d[0] = s[0];
                                                d[1] = s[1];
                                                d[2] = s[2];
                                                d[3] = 255;
                                            }
                                        }
                                        let meta = ((height - 1) * width * 4) as usize;
                                        buf[meta] = (w & 0xff) as u8;
                                        buf[meta + 1] = (w >> 8) as u8;
                                        buf[meta + 2] = (h & 0xff) as u8;
                                        buf[meta + 3] = (h >> 8) as u8;
                                        buf[meta + 4] = cam;
                                        buf[meta + 5] = 0;
                                        buf[meta + 6] = 0;
                                        buf[meta + 7] = 255;
                                        return Some(buf);
                                    }
                                }
                            }
                            let file = BufReader::new(File::open(path).ok()?);
                            let png = image::codecs::png::PngDecoder::new(file).ok()?;
                            if png.dimensions() != (width, height) || png.color_type() != image::ColorType::Rgba8 {
                                return None;
                            }
                            let mut buf = recycled.lock().unwrap().try_recv().unwrap_or_default();
                            buf.resize(png.total_bytes() as usize, 0);
                            png.read_image(&mut buf).ok()?;
                            Some(buf)
                        })();
                        if results.send((key, pixels)).is_err() {
                            break;
                        }
                    }
                });
        }
        Self { tx, rx, recycle, pending: HashSet::new(), retry: HashMap::new() }
    }
}

impl<const N: usize> CatalogArt<N> {
    fn new(size: [u32; 2]) -> Self {
        Self {
            texture: None,
            keys: [PosterKey::EMPTY; N],
            used: [0; N],
            epoch: 0,
            wanted: [PosterKey::EMPTY; N],
            last_fast_scrolling: false,
            loader: None,
            idle_since: None,
            retry_at: Instant::now(),
            size,
        }
    }

    fn layer(&self, key: PosterKey) -> Option<u32> {
        if key == PosterKey::EMPTY { return None; }
        self.keys.iter().position(|&id| id == key).map(|i| i as u32)
    }

    fn view<'a>(&'a self, empty: &'a wgpu::TextureView) -> &'a wgpu::TextureView {
        self.texture.as_ref().map_or(empty, |(_, view)| view)
    }

    fn deadline(&self) -> Option<Instant> {
        (self.wanted.iter().any(|&key| key != PosterKey::EMPTY && !self.keys.contains(&key)))
            .then_some(self.retry_at)
    }

    fn tick(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cache: &Path,
        wanted: &[PosterKey; N],
        now: Instant,
        fast_scrolling: bool,
        max_uploads: usize,
    ) -> (bool, bool) {
        let changed = self.wanted != *wanted;
        let settled_scroll = self.last_fast_scrolling && !fast_scrolling;
        self.last_fast_scrolling = fast_scrolling;
        if !changed && !settled_scroll && now < self.retry_at {
            return (false, false);
        }
        self.wanted = *wanted;
        if changed || self.epoch == 0 {
            self.epoch = self.epoch.wrapping_add(1).max(1);
            for (i, key) in self.keys.iter().enumerate() {
                if *key != PosterKey::EMPTY && wanted.contains(key) {
                    self.used[i] = self.epoch;
                }
            }
        }
        if self.loader.is_none() && wanted.iter().all(|&key| key == PosterKey::EMPTY) {
            self.idle_since = None;
            return (false, false);
        }
        let size = self.size;
        let loader = self.loader.get_or_insert_with(|| ArtLoader::new(size));
        if changed {
            loader.retry.retain(|key, _| wanted.contains(key));
        }
        let mut uploaded = false;
        let mut created = false;
        // Bound uploads per tick and limit pending work even on a scrollbar jump.
        let mut budget = max_uploads;
        while budget > 0 {
            let Ok((key, result)) = loader.rx.try_recv() else { break };
            loader.pending.remove(&key);
            if !wanted.contains(&key) || self.keys.contains(&key) {
                if let Some(bytes) = result {
                    let _ = loader.recycle.try_send(bytes);
                }
                continue;
            }
            let Some(bytes) = result else {
                loader.retry.insert(key, now + Duration::from_millis(200));
                continue;
            };
            let Some(layer) = self.keys.iter().position(|&id| id == PosterKey::EMPTY)
                .or_else(|| {
                    self.keys
                        .iter()
                        .enumerate()
                        .filter(|(_, id)| !wanted.contains(id))
                        .min_by_key(|&(i, _)| self.used[i])
                        .map(|(i, _)| i)
                }) else {
                let _ = loader.recycle.try_send(bytes);
                continue;
            };
            let (texture, _) = self.texture.get_or_insert_with(|| {
                created = true;
                catalog_texture(device, size, N as u32)
            });
            let [width, height] = size;
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer as u32 },
                    aspect: wgpu::TextureAspect::All,
                },
                &bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
            let _ = loader.recycle.try_send(bytes);
            self.keys[layer] = key;
            self.used[layer] = self.epoch;
            loader.retry.remove(&key);
            uploaded = true;
            budget -= 1;
        }
        let mut missing = false;
        let mut next = now + Duration::from_secs(60);
        for &key in wanted {
            let Some(id) = key.as_str() else { continue };
            if self.keys.contains(&key) { continue; }
            missing = true;
            if fast_scrolling { continue; }
            if loader.pending.contains(&key) { continue; }
            if let Some(&at) = loader.retry.get(&key) && now < at {
                next = next.min(at);
                continue;
            }
            if loader.pending.len() >= if max_uploads > 2 { 12 } else { 2 } { break; }
            if loader.tx.send((key, cache.join(format!("{id}.png")))).is_ok() {
                loader.pending.insert(key);
            }
        }
        if !loader.pending.is_empty() {
            self.idle_since = None;
            next = next.min(now + Duration::from_millis(16));
        } else if fast_scrolling && missing {
            self.idle_since = None;
            next = next.min(now + Duration::from_millis(32));
        } else if missing {
            self.idle_since = None;
        } else {
            // Release decoder thread, stack, and recycled RGBA buffer once settled.
            let since = *self.idle_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= Duration::from_millis(1200) {
                self.loader = None;
                self.idle_since = None;
            } else {
                next = next.min(since + Duration::from_millis(1200));
            }
        }
        self.retry_at = next;
        (created, uploaded)
    }
}

/// Matches `WP_VIDEO_LAYER` in `wallpapers.wgsl`.
const VIDEO_LAYER: u32 = 64;

fn catalog_texture(device: &wgpu::Device, [width, height]: [u32; 2], layers: u32)
    -> (wgpu::Texture, wgpu::TextureView)
{
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Wallpapers catalog art"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: layers },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (texture, view)
}

impl Gpu {
    pub async fn new(
        window: Arc<Window>,
        scene: &Scene,
        proof: bool,
        source: Option<Source>,
    ) -> Result<Self> {
        let mut options = wgpu::InstanceDescriptor::new_without_display_handle();
        options.backends = wgpu::Backends::DX12;
        // On the RTX 4070 SUPER, FXC executes this WGSL composition much
        // faster than the SDK's DXC with the same pixels and frame rate.
        let compiler = wgpu::Dx12Compiler::Fxc.with_env();
        options.backend_options.dx12.shader_compiler = compiler.clone();
        let instance = wgpu::Instance::new(options);
        let present_copy = std::env::var("IKA_PRESENT_COPY").as_deref() == Ok("1");
        let prefer_video_planes = present_copy
            && !proof
            && std::env::var("IKA_DCOMP_VIDEO").as_deref() != Ok("0")
            && std::env::var_os("IKA_COMPARE_HOME_GPU").is_none()
            && std::env::var_os("IKA_GPU_TEST_MODE").is_none();
        let video_planes_layered = std::env::var("IKA_DCOMP_VIDEO").as_deref() == Ok("force");
        let (mut video_planes, surface) = if prefer_video_planes {
            match video_planes::VideoPlanes::new(&instance, &window) {
                Ok((planes, overlay)) => (Some(planes), overlay),
                Err(err) => {
                    eprintln!("Video composition unavailable: {err}");
                    (None, instance.create_surface(window.clone())?)
                }
            }
        } else {
            (None, instance.create_surface(window.clone())?)
        };
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await?;
        let info = adapter.get_info();
        // Video producers publish BGRA8 shared textures.  Pick that surface
        // format before the source arrives (`--await-source`) so attaching a
        // video later can use a raw texture copy instead of a fullscreen
        // sampling pass.  The copy path keeps native resolution/cadence and
        // leaves only the small UI overlay on the 3D engine.
        let format = if std::env::var("IKA_PRESENT_COPY").as_deref() == Ok("1") {
            wgpu::TextureFormat::Bgra8UnormSrgb
        } else if scene.motion.is_some() {
            wgpu::TextureFormat::Bc3RgbaUnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8UnormSrgb
        };
        let background_only =
            source.is_some() && std::env::var("IKA_GPU_TEST_MODE").as_deref() == Ok("background");
        // Keep the copy-capable surface even while the initial source is
        // pending. A later MPV source can then use the direct path without
        // rebuilding the winit surface.
        let source_size = source.map_or(scene.size, |source| source.size);
        let source_format = source.map_or(format, |source| source.format);
        let precompiled = matches!(compiler, wgpu::Dx12Compiler::Fxc)
            && !background_only
            && !cfg!(debug_assertions)
            && adapter
                .features()
                .contains(wgpu::Features::PASSTHROUGH_SHADERS);
        let mut required_features = wgpu::Features::TEXTURE_COMPRESSION_BC;
        let measure = std::env::var_os("IKA_COMPARE_HOME_GPU").is_some();
        if measure {
            required_features |= wgpu::Features::TIMESTAMP_QUERY;
        }
        if precompiled {
            required_features |= wgpu::Features::PASSTHROUGH_SHADERS;
        }
        // Catalog clips are decoded into NV12 surfaces the panel samples.
        required_features |= adapter.features() & wgpu::Features::TEXTURE_FORMAT_NV12;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features,
                // Cap gpu-allocator device blocks at 8 MiB so wgpu-hal halves host upload
                // blocks to 4 MiB instead of doubling up to 32 MiB and keeping a 16-32 MiB
                // D3D12 upload heap permanently resident in CPU RAM.
                memory_hints: wgpu::MemoryHints::Manual {
                    suballocated_device_memory_block_size: (8 * 1024 * 1024)..(8 * 1024 * 1024),
                },
                ..Default::default()
            })
            .await?;
        let size = window.inner_size();
        let timings = measure.then(|| {
            let buffer = |usage| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Frame benchmark"),
                    size: 16,
                    usage,
                    mapped_at_creation: false,
                })
            };
            PassTimings {
                query: device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: None,
                    ty: wgpu::QueryType::Timestamp,
                    count: 2,
                }),
                resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
                read: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
                count: Cell::new(0),
            }
        });
        let caps = surface.get_capabilities(&adapter);
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("La GPU no tiene un formato de presentación compatible")?;
        // DX12 uses latency + 1 swapchain buffers. Two are sufficient for
        // this single presented pass and avoid a third full-size 1440p image.
        config.desired_maximum_frame_latency = 2;
        if video_planes.is_some() {
            config.alpha_mode = wgpu::CompositeAlphaMode::PreMultiplied;
        }
        let preferred_format = match source_format {
            wgpu::TextureFormat::Rgba8Unorm => wgpu::TextureFormat::Rgba8UnormSrgb,
            _ => wgpu::TextureFormat::Bgra8UnormSrgb,
        };
        config.format = if present_copy {
            caps.formats
                .iter()
                .copied()
                .find(|format| *format == preferred_format)
                .or_else(|| {
                    caps.formats.iter().copied().find(|format| {
                        matches!(
                            format,
                            wgpu::TextureFormat::Bgra8UnormSrgb
                                | wgpu::TextureFormat::Rgba8UnormSrgb
                        )
                    })
                })
        } else {
            caps.formats.iter().copied().find(|format| {
                matches!(
                    format,
                    wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
                )
            })
        }
        .ok_or("La GPU no ofrece una superficie sRGB de 8 bits")?;
        let present_copy_supported = caps.usages.contains(wgpu::TextureUsages::COPY_DST);
        if present_copy && present_copy_supported {
            config.usage |= wgpu::TextureUsages::COPY_DST;
        }
        if caps.usages.contains(wgpu::TextureUsages::COPY_SRC) {
            config.usage |= wgpu::TextureUsages::COPY_SRC;
        } else if proof {
            return Err("La GPU no permite leer la superficie en modo de prueba".into());
        }
        let encoded = config.format.remove_srgb_suffix();
        config.view_formats.push(encoded);
        surface.configure(&device, &config);
        if let Some(planes) = &mut video_planes {
            planes.resize([config.width, config.height])?;
        }
        let startup = (!proof).then(|| StartupPainter::new(&device, config.view_formats[0]));
        let texture_binding = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let d2 = wgpu::TextureViewDimension::D2;
        let array = wgpu::TextureViewDimension::D2Array;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Frame and UI resources"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<Params>() as u64
                        ),
                    },
                    count: None,
                },
                texture_binding(1, d2),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_binding(3, array),
                texture_binding(4, d2),
                texture_binding(5, d2),
                texture_binding(6, array),
                texture_binding(7, d2),
                texture_binding(8, d2),
                texture_binding(9, d2),
                texture_binding(10, d2),
                texture_binding(11, d2),
                texture_binding(12, array),
                texture_binding(13, d2),
                texture_binding(14, d2),
                texture_binding(15, d2),
                texture_binding(16, array),
                texture_binding(17, array),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Shared wallpaper and UI layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make_pipeline = |vertex: &wgpu::ShaderModule,
                             pixel: &wgpu::ShaderModule,
                             entry,
                             format: wgpu::TextureFormat,
                             blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Wallpaper and effects"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: vertex,
                    entry_point: Some(if entry == "wallpapers_overlay" { "wall_picker_vertex" } else { "vertex" }),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: pixel,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let shared_overlay = present_copy || source.is_some();
        let overlay_blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let pipeline = if precompiled {
            let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let load = |bytes: &'static [u8]| {
                // SAFETY: The build validates our WGSL and compiles it with
                // FXC using the register assignments for the layout above.
                unsafe {
                    device.create_shader_module_passthrough(
                        wgpu::ShaderModuleDescriptorPassthrough {
                            dxil: Some(bytes.into()),
                            ..Default::default()
                        },
                    )
                }
            };
            let vertex = load(include_bytes!(concat!(env!("OUT_DIR"), "/vertex.cso")));
            let pixel = load(include_bytes!(concat!(env!("OUT_DIR"), "/fragment.cso")));
            let home = load(include_bytes!(concat!(env!("OUT_DIR"), "/home.cso")));
            let wallpaper = load(include_bytes!(concat!(env!("OUT_DIR"), "/wallpaper.cso")));
            let glass = load(include_bytes!(concat!(env!("OUT_DIR"), "/glass_capture.cso")));
            let titlebar_ol = load(include_bytes!(concat!(env!("OUT_DIR"), "/titlebar_overlay.cso")));
            let dock_tip = load(include_bytes!(concat!(env!("OUT_DIR"), "/dock_tip.cso")));
            let wallpapers = load(include_bytes!(concat!(env!("OUT_DIR"), "/wallpapers.cso")));
            let wall_vertex = load(include_bytes!(concat!(env!("OUT_DIR"), "/wall_picker_vertex.cso")));
            let modal = load(include_bytes!(concat!(env!("OUT_DIR"), "/modal.cso")));
            let pipeline = (
                make_pipeline(&vertex, &pixel, "fragment", config.format, None),
                make_pipeline(&vertex, &home, "shared_home", encoded, None),
                make_pipeline(&vertex, &wallpaper, "wallpaper_only", encoded, None),
                make_pipeline(&vertex, &glass, "glass_capture", GlassBlur::FORMAT, None),
                shared_overlay.then(|| {
                    let video = load(include_bytes!(concat!(env!("OUT_DIR"), "/video.cso")));
                    make_pipeline(&vertex, &video, "shared_video_fragment", encoded, None)
                }),
                shared_overlay.then(|| {
                    let overlay = load(include_bytes!(concat!(env!("OUT_DIR"), "/overlay.cso")));
                    make_pipeline(&vertex, &overlay, "overlay", encoded, overlay_blend)
                }),
                {
                    let bars = load(include_bytes!(concat!(env!("OUT_DIR"), "/audio_bars.cso")));
                    make_pipeline(&vertex, &bars, "audio_bars_overlay", encoded, overlay_blend)
                },
                make_pipeline(&vertex, &titlebar_ol, "titlebar_overlay", encoded, overlay_blend),
                make_pipeline(&vertex, &dock_tip, "dock_tip_overlay", encoded, overlay_blend),
                make_pipeline(&wall_vertex, &wallpapers, "wallpapers_overlay", encoded, overlay_blend),
                make_pipeline(&vertex, &modal, "modal_overlay", encoded, overlay_blend),
            );
            match validation.pop().await {
                None => Some(pipeline),
                Some(error) => {
                    eprintln!("Precompiled shaders rejected; compiling WGSL: {error}");
                    None
                }
            }
        } else {
            None
        };
        let precompiled = pipeline.is_some();
        let (pipeline, home_pipeline, wallpaper_pipeline, glass_capture_pipeline, video_pipeline, overlay_pipeline, audio_bars_pipeline, titlebar_overlay_pipeline, dock_tip_overlay_pipeline, wallpapers_overlay_pipeline, modal_overlay_pipeline) =
            pipeline.unwrap_or_else(|| {
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("scene and titlebar"),
                    source: wgpu::ShaderSource::Wgsl(shader_source::WGSL.into()),
                });
                let entry = if background_only {
                    "shared_wallpaper_fragment"
                } else {
                    "fragment"
                };
                (
                    make_pipeline(&shader, &shader, entry, config.format, None),
                    make_pipeline(&shader, &shader, "shared_home", encoded, None),
                    make_pipeline(&shader, &shader, "wallpaper_only", encoded, None),
                    make_pipeline(&shader, &shader, "glass_capture", GlassBlur::FORMAT, None),
                    shared_overlay.then(|| {
                        make_pipeline(&shader, &shader, "shared_video_fragment", encoded, None)
                    }),
                    shared_overlay.then(|| {
                        make_pipeline(&shader, &shader, "overlay", encoded, overlay_blend)
                    }),
                    make_pipeline(&shader, &shader, "audio_bars_overlay", encoded, overlay_blend),
                    make_pipeline(&shader, &shader, "titlebar_overlay", encoded, overlay_blend),
                    make_pipeline(&shader, &shader, "dock_tip_overlay", encoded, overlay_blend),
                    make_pipeline(&shader, &shader, "wallpapers_overlay", encoded, overlay_blend),
                    make_pipeline(&shader, &shader, "modal_overlay", encoded, overlay_blend),
                )
            });
        let (texture, frames, shared_import) = if let Some(source) = source {
            let (texture, frames) = source.open(&device)?;
            let (texture, shared_import) = Self::shared_frame_storage(&device, source, texture);
            (texture, Some(frames), shared_import)
        } else {
            (
                device.create_texture_with_data(
                    &queue,
                    &wgpu::TextureDescriptor {
                        label: Some("original Wallpaper Engine image"),
                        size: wgpu::Extent3d {
                            width: scene.size[0],
                            height: scene.size[1],
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: scene.mip_count,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    TextureDataOrder::LayerMajor,
                    &scene.texture,
                ),
                None,
                None,
            )
        };
        let texture_view = texture.create_view(&Default::default());
        let (mask_size, layers, masks) = scene
            .motion
            .as_ref()
            .map_or(([1, 1], 9, &[0; 18][..]), |effects| {
                (effects.mask_size, 9, effects.masks.as_slice())
            });
        let mask_texture = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("Original Chisa effect masks"),
                size: wgpu::Extent3d {
                    width: mask_size[0],
                    height: mask_size[1],
                    depth_or_array_layers: layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rg8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            masks,
        );
        let mask_view = mask_texture.create_view(&Default::default());
        let title_atlas = load_ui_atlas(
            &device,
            &queue,
            include_bytes!("titlebar/atlas.png"),
            "Titlebar atlas",
        )?;
        let dock_atlas = load_ui_atlas(
            &device,
            &queue,
            include_bytes!("dock/atlas.png"),
            "Dock atlas",
        )?;
        let crt_atlas = load_ui_atlas(
            &device,
            &queue,
            include_bytes!("crt-atlas.png"),
            "CRT phosphor sprites",
        )?;
        let home_atlas = load_ui_atlas(&device, &queue, crate::home::TOOLBAR_LABELS, "Home toolbar labels")?;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("one frame and button state"),
            contents: bytemuck::bytes_of(&Params::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let uniform_ring = StagingRing::with_slots(&device, std::mem::size_of::<Params>() as u64, 6, "Uniform staging");
        let (_, empty_posters) = catalog_texture(&device, [1, 1], 1);
        let dock_preview = dock_preview::Preview::new(&device, &sampler, &texture_view);
        let bindings = Self::binding(
            &device,
            &layout,
            &uniforms,
            &sampler,
            [
                &mask_view,
                &title_atlas,
                &dock_atlas,
                &empty_posters,
                &texture_view,
                &crt_atlas,
                &home_atlas,
                &dock_preview.view,
                &dock_preview.previous_view,
                &empty_posters,
                &crt_atlas,
                &crt_atlas,
                &crt_atlas,
                &empty_posters,
                &empty_posters,
            ],
            &texture_view,
        );
        if present_copy {
            println!(
                "GPU: {} ({:?}); compiler={compiler:?}; precompiled={precompiled}; present_copy={present_copy}/{present_copy_supported}; DirectComposition={}; source={source_size:?}",
                info.name,
                info.backend,
                video_planes.is_some(),
            );
        } else {
            println!(
                "GPU: {} ({:?}); compiler={compiler:?}; precompiled={precompiled}; 1 winit window, 1 surface",
                info.name, info.backend,
            );
        }
        let profile = crate::profile::PaintGpu::new(
            &device,
            &queue,
            config.format.remove_srgb_suffix(),
            &crt_atlas,
            &sampler,
        );
        Ok(Self {
            surface,
            device,
            queue,
            config,
            pipeline,
            home_pipeline,
            wallpaper_pipeline,
            glass_capture_pipeline,
            glass_blur: None,
            last_blur: None,
            modal_blur: None,
            ui_cache: None,
            video_pipeline,
            overlay_pipeline,
            audio_bars_pipeline,
            titlebar_overlay_pipeline,
            dock_tip_overlay_pipeline,
            wallpapers_overlay_pipeline,
            modal_overlay_pipeline,
            background_only,
            present_copy,
            present_copy_supported,
            video_planes,
            video_planes_layered,
            video_planes_failed: false,
            last_ui_present: None,
            last_ui_crop: [0.0; 4],
            last_video_uniform_hash: None,
            dock_preview,
            profile,
            source_size,
            source_format,
            timings,
            layout,
            uniforms,
            uniform_ring,
            bindings: Some(bindings),
            sampler,
            mask: mask_view,
            title_atlas,
            dock_atlas,
            crt_atlas,
            home_atlas,
            source: texture_view,
            source_texture: texture,
            shared_import,
            empty_posters,
            posters: CatalogArt::new([464, 360]),
            fan_previews: None,
            catalog_loops: None,
            catalog_loops_idle_since: None,
            catalog_video: None,
            catalog_video_failed: false,
            frames,
            outgoing: None,
            fx_maps: None,
            startup,
        })
    }

    fn binding(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniforms: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        [
            mask,
            title_atlas,
            dock_atlas,
            posters,
            outgoing,
            crt_atlas,
            home_atlas,
            dock_preview,
            dock_previous,
            catalog_loops,
            glass_blurred,
            fx_field,
            fx_line,
            video_luma,
            video_chroma,
        ]: [&wgpu::TextureView; 15],
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(mask),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(title_atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(dock_atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(posters),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(outgoing),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: wgpu::BindingResource::TextureView(crt_atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::TextureView(home_atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: wgpu::BindingResource::TextureView(dock_preview),
                },
                wgpu::BindGroupEntry {
                    binding: 11,
                    resource: wgpu::BindingResource::TextureView(dock_previous),
                },
                wgpu::BindGroupEntry {
                    binding: 12,
                    resource: wgpu::BindingResource::TextureView(catalog_loops),
                },
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: wgpu::BindingResource::TextureView(glass_blurred),
                },
                wgpu::BindGroupEntry {
                    binding: 14,
                    resource: wgpu::BindingResource::TextureView(fx_field),
                },
                wgpu::BindGroupEntry {
                    binding: 15,
                    resource: wgpu::BindingResource::TextureView(fx_line),
                },
                wgpu::BindGroupEntry {
                    binding: 16,
                    resource: wgpu::BindingResource::TextureView(video_luma),
                },
                wgpu::BindGroupEntry {
                    binding: 17,
                    resource: wgpu::BindingResource::TextureView(video_chroma),
                },
            ],
        })
    }

    pub fn detach(&mut self) {
        self.bindings = None;
        self.frames = None;
        self.shared_import = None;
    }

    pub fn finish(&mut self) -> Result<()> {
        self.wait_for_draw()?;
        self.detach();
        self.device.poll(wgpu::PollType::Poll)?;
        Ok(())
    }

    pub fn wait_for_draw(&self) -> Result<()> {
        self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(1)),
        })?;
        Ok(())
    }

    /// Returns whether a live shared producer has published a new frame.
    /// `None` means the current source is a cached still image.
    pub fn shared_frame_ready(&self) -> Result<Option<bool>> {
        self.frames
            .as_ref()
            .map_or(Ok(None), |frames| frames.has_new_frame().map(Some))
    }

    pub fn wake_for_shared_frame(&self, wake: &crate::bridge_signal::FrameWake) -> bool {
        self.frames.as_ref().is_some_and(|frames| frames.wake_for_next(wake.handle()))
    }

    pub fn attach(&mut self, source: Source) -> Result<()> {
        self.attach_with_fade(source, false)
    }

    pub fn attach_with_fade(&mut self, source: Source, fade: bool) -> Result<()> {
        let (texture, frames) = source.open(&self.device)?;
        // Switch::Waiting guarantees the old texture is pinned and its
        // producer has exited. Keep that allocation for the fade.
        self.outgoing = fade.then(|| self.source.clone());
        self.source_size = source.size;
        self.source_format = source.format;
        (self.source_texture, self.shared_import) =
            Self::shared_frame_storage(&self.device, source, texture);
        self.source = self.source_texture.create_view(&Default::default());
        self.bind_source();
        self.frames = Some(frames);
        Ok(())
    }

    pub fn show_cached_frame(&mut self, frame: &CachedFrame, fade: bool) {
        let texture = self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some("Cached first wallpaper frame"),
                size: frame.size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: frame.format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            &frame.pixels,
        );
        self.outgoing = fade.then(|| self.source.clone());
        self.source_size = [frame.size.width, frame.size.height];
        self.source_format = frame.format;
        self.source_texture = texture;
        self.source = self.source_texture.create_view(&Default::default());
        self.frames = None;
        self.shared_import = None;
        self.bind_source();
    }

    pub fn resume_live_frame(&mut self, source: Source) -> Result<()> {
        let (texture, frames) = source.open(&self.device)?;
        self.source_size = source.size;
        self.source_format = source.format;
        (self.source_texture, self.shared_import) =
            Self::shared_frame_storage(&self.device, source, texture);
        self.source = self.source_texture.create_view(&Default::default());
        self.frames = Some(frames);
        self.bind_source();
        Ok(())
    }

    pub fn finish_wallpaper_fade(&mut self) {
        let outgoing = self.outgoing.take().is_some();
        let maps = self.fx_maps.take().is_some();
        if outgoing || maps {
            self.bind_source();
        }
    }

    /// Uploads the maps of a wallfx transition; they live until the fade ends.
    pub fn set_wallpaper_fx(&mut self, maps: [&image::RgbaImage; 2]) {
        let views = maps.map(|map| {
            self.device
                .create_texture_with_data(
                    &self.queue,
                    &wgpu::TextureDescriptor {
                        label: Some("Wallpaper transition map"),
                        size: wgpu::Extent3d {
                            width: map.width(),
                            height: map.height(),
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        // Numbers, not colours: no sRGB decoding.
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    TextureDataOrder::LayerMajor,
                    map.as_raw(),
                )
                .create_view(&Default::default())
        });
        self.fx_maps = Some(views);
        self.bind_source();
    }

    fn shared_frame_storage(
        device: &wgpu::Device,
        source: Source,
        imported: wgpu::Texture,
    ) -> (wgpu::Texture, Option<wgpu::Texture>) {
        if !source.animated {
            return (imported, None);
        }
        let stable = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Last complete shared wallpaper frame"),
            size: imported.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: source.format,
            usage: wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        (stable, Some(imported))
    }

    fn copy_fresh_shared_frame(&self, encoder: &mut wgpu::CommandEncoder, fresh: bool) {
        // Once we signal used, libmpv or Wallpaper Engine (direct_alias) may
        // clear and draw the next frame directly into the shared texture.
        // UI-only presents, blur, previews and fades must sample our copy.
        if fresh && let Some(imported) = &self.shared_import {
            encoder.copy_texture_to_texture(
                imported.as_image_copy(),
                self.source_texture.as_image_copy(),
                imported.size(),
            );
        }
    }

    fn bind_source(&mut self) {
        self.last_ui_present = None;
        self.last_video_uniform_hash = None;
        if let Some(modal) = &mut self.modal_blur {
            modal.backdrop_stamp = None;
        }
        self.dock_preview.bind_main(&self.device, &self.sampler, &self.source);
        self.bindings = Some(Self::binding(
            &self.device,
            &self.layout,
            &self.uniforms,
            &self.sampler,
            [
                &self.mask,
                &self.title_atlas,
                &self.dock_atlas,
                self.fan_previews.as_ref().map_or_else(
                    || self.posters.view(&self.empty_posters),
                    |fan| fan.view(&self.empty_posters),
                ),
                self.outgoing.as_ref().unwrap_or(&self.source),
                &self.crt_atlas,
                &self.home_atlas,
                &self.dock_preview.view,
                &self.dock_preview.previous_view,
                self.catalog_loops.as_ref().map_or(&self.empty_posters, |clips| &clips.view),
                self.glass_blur.as_ref().map_or(&self.crt_atlas, |blur| &blur.filtered),
                self.fx_maps.as_ref().map_or(&self.crt_atlas, |maps| &maps[0]),
                self.fx_maps.as_ref().map_or(&self.crt_atlas, |maps| &maps[1]),
                self.catalog_video.as_ref().map_or(&self.empty_posters, |video| &video.luma),
                self.catalog_video.as_ref().map_or(&self.empty_posters, |video| &video.chroma),
            ],
            &self.source,
        ));
    }

    pub fn attach_dock_preview(&mut self, source: Source, fade: bool) -> Result<()> {
        self.dock_preview.attach(&self.device, &self.sampler, source, fade)
    }

    pub fn load_home_atlas(&mut self, atlas: image::RgbaImage) {
        self.home_atlas =
            self.device
                .create_texture_with_data(
                    &self.queue,
                    &wgpu::TextureDescriptor {
                        label: Some("Home covers, icons and toolbar labels"),
                        size: wgpu::Extent3d {
                            width: atlas.width(),
                            height: atlas.height(),
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    TextureDataOrder::LayerMajor,
                    atlas.as_raw(),
                )
                .create_view(&Default::default());
        self.profile.register_collection_art(&self.home_atlas, [atlas.width(), atlas.height()]);
        if self.bindings.is_some() {
            self.bind_source();
        }
    }

    pub fn release_posters(&mut self) {
        let clips = self.catalog_loops.take().is_some() | self.catalog_video.take().is_some();
        self.catalog_loops_idle_since = None;
        let posters = self.posters.texture.is_some();
        let fan = self.fan_previews.take().is_some();
        self.posters = CatalogArt::new([464, 360]);
        if clips || posters || fan {
            self.bind_source();
            self.queue.submit([]);
            let _ = self.device.poll(wgpu::PollType::Poll);
        }
    }

    pub fn catalog_video_warmed(&self) -> bool {
        self.catalog_video.as_ref().is_some_and(VideoClips::warmed)
    }

    pub fn catalog_art_deadline(&self, fan: bool) -> Option<Instant> {
        if fan {
            self.fan_previews.as_ref().and_then(CatalogArt::deadline)
        } else {
            self.posters.deadline()
        }
    }

    pub fn load_fan_previews(&mut self, cache: &Path, keys: &[PosterKey; POSTER_CACHE], now: Instant) {
        if self.bindings.is_none() { return; }
        let entering = self.fan_previews.is_none();
        if entering {
            self.catalog_loops = None;
            self.catalog_video = None;
            self.catalog_loops_idle_since = None;
        }
        // The fan replaces the poster binding while active. Its fixed-size
        // stills have one extra PNG row for the unpadded image dimensions.
        let fan = self.fan_previews.get_or_insert_with(|| CatalogArt::new([1920, 1081]));
        let (created, uploaded) = fan.tick(
            &self.device, &self.queue, &cache.with_file_name("fan-previews-v3"),
            keys.first_chunk::<FAN_CACHE>().unwrap(), now, false, 12,
        );
        if entering || created { self.bind_source(); }
        if uploaded { self.last_ui_present = None; }
    }

    pub fn fan_preview_layer(&self, key: PosterKey) -> Option<u32> {
        self.fan_previews.as_ref()?.layer(key)
    }

    pub fn load_catalog_art(
        &mut self,
        cache: &Path,
        posters: &[PosterKey; POSTER_CACHE],
        loops: [PosterKey; ROWS],
        now: Instant,
        tick: u64,
        scrolling: bool,
        fast_scrolling: bool,
    ) {
        if self.bindings.is_none() {
            return;
        }
        let folder = cache.with_file_name("clips-hd-v1");
        let wanted = loops.iter().any(|&key| key != PosterKey::EMPTY);
        let mut new_clips = self.fan_previews.take().is_some();
        if wanted && self.catalog_video.is_none() && !self.catalog_video_failed {
            match VideoClips::open(&self.device, folder.clone()) {
                Ok(video) => {
                    self.catalog_video = Some(video);
                    new_clips = true;
                }
                Err(error) => {
                    eprintln!("Clips del catálogo sin decodificación por GPU: {error}");
                    self.catalog_video_failed = true;
                }
            }
        }
        if let Some(video) = &mut self.catalog_video
            && !video.upload(&loops, tick, fast_scrolling)
        {
            // The decoder stopped (device error): keep the static posters.
            self.catalog_video = None;
            self.catalog_video_failed = true;
            new_clips = true;
        }
        // Cards without an H.264 clip yet keep playing their older `.ikc`.
        let mut legacy = loops;
        if let Some(video) = &self.catalog_video {
            for key in &mut legacy {
                if !video.absent(*key) {
                    *key = PosterKey::EMPTY;
                }
            }
        }
        let mut legacy_uploaded = false;
        let has_legacy = legacy.iter().any(|&key| key != PosterKey::EMPTY);
        if has_legacy {
            self.catalog_loops_idle_since = None;
            if self.catalog_loops.is_none() {
                self.catalog_loops = CatalogClips::open(&self.device, folder);
                new_clips |= self.catalog_loops.is_some();
            }
            if let Some(clips) = &mut self.catalog_loops {
                legacy_uploaded = clips.upload(&self.device, &self.queue, &legacy, tick, scrolling);
            }
        } else if let Some(clips) = &mut self.catalog_loops {
            legacy_uploaded = clips.upload(&self.device, &self.queue, &legacy, tick, scrolling);
            let idle_since = *self.catalog_loops_idle_since.get_or_insert(now);
            if now.saturating_duration_since(idle_since) >= Duration::from_secs(1) {
                self.catalog_loops = None;
                self.catalog_loops_idle_since = None;
                new_clips = true;
            }
        }
        let (new_posters, upload_posters) = self.posters.tick(
            &self.device,
            &self.queue,
            cache,
            posters,
            now,
            fast_scrolling,
            if legacy_uploaded { 0 } else { 1 },
        );
        if new_posters || new_clips {
            self.bind_source();
        }
        if upload_posters {
            self.last_ui_present = None;
        }
    }

    pub fn poster_layer(&self, key: PosterKey) -> Option<u32> {
        self.posters.layer(key)
    }

    /// Shader code for a card clip: `1 + layer` for an `.ikc` clip,
    /// `VIDEO_LAYER + layer` for a GPU-decoded H.264 surface.
    pub fn catalog_loop_layer(&self, key: PosterKey) -> Option<u32> {
        if let Some(layer) = self.catalog_video.as_ref().and_then(|video| video.layer(key)) {
            return Some(VIDEO_LAYER + layer);
        }
        self.catalog_loops.as_ref()?.layer(key).map(|layer| layer + 1)
    }

    pub fn catalog_clip_frame(&self) -> Option<u64> {
        self.catalog_video
            .as_ref()
            .and_then(VideoClips::frame)
            .or_else(|| self.catalog_loops.as_ref()?.frame())
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width > 0
            && size.height > 0
            && (size.width, size.height) != (self.config.width, self.config.height)
        {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
            self.last_ui_present = None;
            self.last_video_uniform_hash = None;
            if let Some(planes) = &mut self.video_planes
                && let Err(error) = planes.resize([size.width, size.height])
            {
                eprintln!("Video composition resize: {error}");
            }
        }
    }

    fn acquire(&self) -> Result<Option<wgpu::SurfaceTexture>> {
        Ok(match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(swap)
            | wgpu::CurrentSurfaceTexture::Suboptimal(swap) => Some(swap),
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => None,
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                None
            }
            _ => return Err("Se perdió la superficie wgpu".into()),
        })
    }

    pub fn draw_loading(&mut self, window: &Window, paint: &Paint) -> Result<bool> {
        if self.startup.is_none() {
            return Ok(false);
        }
        let Some(swap) = self.acquire()? else {
            return Ok(false);
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        if let Some(startup) = self.startup.as_mut() {
            startup.encode(
                &self.device,
                &mut encoder,
                &self.queue,
                &swap.texture,
                paint,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
        }
        self.queue.submit([encoder.finish()]);
        if let Some(startup) = self.startup.as_mut() {
            startup.remap_submitted();
        }
        window.pre_present_notify();
        swap.present();
        Ok(true)
    }

    pub fn release_occluded_caches(&mut self) -> bool {
        let mut released = false;
        if self.ui_cache.take().is_some() {
            self.last_ui_present = None;
            released = true;
        }
        if self.modal_blur.take().is_some() {
            released = true;
        }
        if self.glass_blur.take().is_some() {
            self.last_blur = None;
            self.bind_source();
            released = true;
        }
        self.profile.shrink_idle_buffers();
        released
    }

    pub fn finish_startup(&mut self) {
        self.startup = None;
    }

    pub fn startup_dock_ready(&self) -> bool {
        self.background_only || self.dock_preview.has_thumbnail()
    }

    fn stage_uniforms(&mut self, encoder: &mut wgpu::CommandEncoder, params: &Params) {
        let bytes = bytemuck::bytes_of(params);
        let end = if params.wall_rect[2] > 0.0 {
            bytes.len()
        } else if params.home_view[2] > 0.0 {
            std::mem::offset_of!(Params, wall_rows)
        } else {
            std::mem::offset_of!(Params, home_rects)
        };
        self.uniform_ring.stage(
            &self.device,
            &self.queue,
            encoder,
            &self.uniforms,
            &bytes[..end],
        );
    }

    fn video_uniform_hash(params: &Params) -> u64 {
        let mut h = DefaultHasher::new();
        h.write(bytemuck::bytes_of(&params.screen));
        h.write(bytemuck::cast_slice(&params.motion[5..=7]));
        h.write_u32(params.wall_state[3].to_bits());
        h.write(bytemuck::bytes_of(&params.glass));
        h.write_u32(params.state[0].to_bits());
        h.write_u32(params.next_state[3].to_bits());
        h.write(bytemuck::bytes_of(&params.audio_bar_view));
        if params.audio_bar_view[0] > 0.0 {
            h.write(bytemuck::cast_slice(&params.audio_bands));
        }
        h.finish()
    }

    fn ui_stamp(&self, params: &Params) -> (u64, usize) {
        let end = if params.wall_rect[2] > 0.0 {
            std::mem::size_of::<Params>()
        } else {
            std::mem::offset_of!(Params, wall_rows)
        };
        // Ambient clocks don't force every decoded frame to repaint the UI.
        // Changes in controls and animations still redraw without waiting.
        let mut ui = *params;
        ui.title_phase[..2].fill(0.0);
        ui.dock_phase = [0.0; 4];
        ui.dock_play[..3].fill(0.0);
        ui.dock_pulse[..3].fill(0.0);
        ui.play = crate::dock::play::Frame::zeroed();
        ui.home_phase = [0.0; 4];
        // Pure video framing/parallax changes are applied without blocking on
        // UI overlay/blur repaints every vblank; glass blur refreshes on the
        // 62 ms cadence below when console glass is visible.
        ui.motion[6] = [0.0; 4];
        // On a single swapchain the bars are drawn between video and the
        // cached UI. A change in audio doesn't invalidate the dock or egui.
        ui.audio_bar_view = [0.0; 4];
        ui.audio_bands = [[0.0; 4]; crate::audio_bars::VECTORS];
        let mut hash = DefaultHasher::new();
        hash.write(&bytemuck::bytes_of(&ui)[..end]);
        hash.write_u64(self.profile.ui_stamp());
        (hash.finish(), end)
    }

    fn should_update_ui(
        &self,
        now: Instant,
        active_ui: bool,
        ui_due: bool,
        thumbnail: &dock_preview::Frame,
        stamp: u64,
        refresh_blur: bool,
        catalog_open: bool,
    ) -> bool {
        ui_due
            && (active_ui
                || thumbnail.sample.is_some()
                || self.profile.cover_ready()
                || self.last_ui_present.is_none_or(|(at, previous)| {
                    stamp != previous
                        || (refresh_blur
                            && !catalog_open
                            && !self.profile.dragging_model()
                            && now - at >= Duration::from_millis(62))
                }))
    }

    fn encode_ui_passes(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        params: &Params,
    ) {
        self.draw_overlay(
            encoder,
            target,
            params,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        if self.profile.has_tube_capture() {
            self.profile.encode_tube_capture(
                encoder,
                [target.width(), target.height()],
            );
        }
        self.profile.encode(encoder, target);
        if params.dock_tip[3] > 0.0 {
            self.draw_dock_tip_pass(encoder, target, params);
        }
        if params.wall_rect[2] > 0.0 {
            self.draw_wallpapers_pass(encoder, target, params);
        }
        if params.skwd_meta[0] == 0 {
            self.profile.encode_overlay(encoder, target);
            if params.title_phase[3] > 0.0 || params.monitor_ui[3] > 0.0 {
                self.draw_modal_pass(encoder, target, params);
            }
        }
    }

    fn draw_video_planes(
        &mut self,
        window: &Window,
        params: &Params,
        frame: u64,
        active_ui: bool,
        ui_due: bool,
        thumbnail: dock_preview::Frame,
    ) -> Result<DrawOutcome> {
        let now = Instant::now();
        let (stamp, end) = self.ui_stamp(params);
        let catalog_open = params.wall_rect[2] > 0.0;
        let new_video = self.frames.as_ref().expect("video frames").is_new(frame);
        let glass_moved = params.next_state[3] > 0.5 && params.motion[6] != self.last_ui_crop;
        let (shown, crop_changed) = {
            let planes = self.video_planes.as_mut().expect("video planes");
            let shown = planes.show_video()?;
            planes.configure(&self.device, &self.config, self.source_size)?;
            let crop_changed = planes.set_crop(params.motion[6])?;
            (shown, crop_changed)
        };
        if shown {
            // Returning from single-swapchain presentation leaves opaque video
            // pixels in the UI surface until we repaint it with transparent clear.
            self.last_ui_present = None;
        }
        let update_ui = shown
            || self.should_update_ui(
                now,
                active_ui,
                ui_due,
                &thumbnail,
                stamp,
                new_video || glass_moved,
                catalog_open,
            );
        let ui_swap = if update_ui { self.acquire()? } else { None };
        let planes = self.video_planes.as_mut().expect("video planes");
        let video_swap = if new_video || self.last_ui_present.is_none() || shown {
            match planes.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(swap)
                | wgpu::CurrentSurfaceTexture::Suboptimal(swap) => Some(swap),
                wgpu::CurrentSurfaceTexture::Occluded | wgpu::CurrentSurfaceTexture::Timeout => None,
                _ => return Err("Se perdió la capa de vídeo".into()),
            }
        } else {
            None
        };
        // Present only the preview itself on a drag. The rest of the profile
        // remains in the window overlay, which does not depend on the pose.
        let profile_region = self.profile.model_region(self.config.width, self.config.height);
        let profile_stamp = self.profile.stamp();
        let profile_swap = if let Some(region) = profile_region {
            planes.acquire_profile(
                &self.device, &self.config, region, profile_stamp,
            )?
        } else {
            planes.hide_profile()?;
            None
        };
        if ui_swap.is_none() && video_swap.is_none() && profile_swap.is_none() {
            if crop_changed || shown {
                planes.flush_commit()?;
                return Ok(DrawOutcome::VideoOnly);
            }
            return Ok(DrawOutcome::Skipped);
        }
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.copy_fresh_shared_frame(&mut encoder, new_video);
        if let Some(swap) = &video_swap {
            encoder.copy_texture_to_texture(
                self.source_texture.as_image_copy(),
                swap.texture.as_image_copy(),
                wgpu::Extent3d {
                    width: self.source_size[0],
                    height: self.source_size[1],
                    depth_or_array_layers: 1,
                },
            );
        }
        if let Some(swap) = &ui_swap {
            self.dock_preview.encode(&self.device, &mut encoder, &self.queue, thumbnail, self.source_size, false);
            self.uniform_ring.stage(
                &self.device,
                &self.queue,
                &mut encoder,
                &self.uniforms,
                &bytemuck::bytes_of(params)[..end],
            );
            if params.next_state[3] > 0.5 {
                self.glass_blur.as_ref().expect("console glass").encode(
                    &mut encoder, &self.glass_capture_pipeline, self.bindings.as_ref().expect("render bindings"),
                );
            }
            self.encode_ui_passes(&mut encoder, &swap.texture, params);
        }
        if let (Some(swap), Some([x, y, _, _])) = (&profile_swap, profile_region) {
            if ui_swap.is_some() {
                // The base and cropped passes use different egui projections.
                // Submit before changing the renderer's shared vertex buffers.
                self.queue.submit([encoder.finish()]);
                encoder = self.device.create_command_encoder(&Default::default());
            }
            self.profile.encode_region(
                &mut encoder, &swap.texture, [x, y], wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            );
        }
        self.queue.submit([encoder.finish()]);
        self.uniform_ring.remap_submitted();
        self.profile.presented()?;
        if video_swap.is_some() {
            self.frames.as_ref().expect("video frames").release(frame)?;
        }
        window.pre_present_notify();
        if let Some(swap) = video_swap {
            swap.present();
        }
        let presented_ui = ui_swap.is_some() || profile_swap.is_some();
        if let Some(swap) = ui_swap {
            swap.present();
            self.last_ui_present = Some((now, stamp));
            self.last_ui_crop = params.motion[6];
            self.dock_preview.presented(thumbnail);
        }
        if let (Some(swap), Some(region)) = (profile_swap, profile_region) {
            self.video_planes
                .as_mut()
                .expect("video planes")
                .present_profile(swap, region, profile_stamp)?;
        }
        if crop_changed || shown {
            self.video_planes
                .as_ref()
                .expect("video planes")
                .flush_commit()?;
        }
        Ok(if presented_ui {
            DrawOutcome::Full
        } else {
            DrawOutcome::VideoOnly
        })
    }

    fn draw_overlay(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        params: &Params,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        let [w, h] = [self.config.width, self.config.height];
        let dpi = params.screen[3];
        let dock_top = h.saturating_sub((251.0 * params.dock_view[2]).ceil() as u32);
        let center = w as f32 * 0.5;
        let mut regions = vec![
            [0, 0, w, (66.0 * dpi).ceil() as u32],
            [
                (center - 484.0 * dpi).floor() as u32,
                0,
                (center + 484.0 * dpi).ceil() as u32,
                (116.0 * dpi).ceil() as u32,
            ],
            [0, dock_top, w, h],
        ];
        for [x, y, width, height] in [params.glass, params.button, params.next_button] {
            if width > 0.0 {
                regions.push([
                    x.floor() as u32,
                    y.floor() as u32,
                    (x + width).ceil() as u32,
                    (y + height).ceil() as u32,
                ]);
            }
        }
        if params.home_controls[2][3] > 0.5 {
            // Section change: Home slides sideways across the whole width.
            let [_, y, scale, _] = params.home_view;
            let [_, ty0, _, ty1] = crate::home::toolbar_bounds(params.home_toolbar_view);
            regions.push([
                0,
                ((y - 134.0 * scale).min(ty0).floor().max(0.0)) as u32,
                w,
                ((y + 134.0 * scale).max(ty1).ceil()) as u32,
            ]);
        } else if params.home_view[2] > 0.0 {
            let [x, y, scale, _] = params.home_view;
            let half_w = match params.home_state[0] as u32 {
                0 => 170.0,
                // Arrows slide out on hover and ripple on click.
                1..=4 => 615.0,
                _ => 860.0,
            };
            regions.push([
                (x - half_w * scale).floor() as u32,
                (y - 134.0 * scale).floor() as u32,
                (x + half_w * scale).ceil() as u32,
                (y + 134.0 * scale).ceil() as u32,
            ]);
        }
        if params.home_toolbar_view[2] > 0.0 && params.home_controls[2][3] <= 0.5 {
            let [x0, y0, x1, y1] = crate::home::toolbar_bounds(params.home_toolbar_view);
            regions.push([
                x0.floor() as u32,
                y0.floor() as u32,
                x1.ceil() as u32,
                y1.ceil() as u32,
            ]);
        }
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.config.format.remove_srgb_suffix()),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("wallpaper UI overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(
            self.overlay_pipeline
                .as_ref()
                .expect("wallpaper overlay pipeline"),
        );
        pass.set_bind_group(0, self.bindings.as_ref().unwrap(), &[]);
        if params.skwd_meta[0] == crate::wallpapers::SKWD_RADIAL_MODE {
            // The fan fills this surface beneath the chrome. Scissoring to the
            // ordinary UI bands would expose the video in the center.
            pass.draw(0..3, 0..1);
            return;
        }
        // Merge overlapping UI regions in each horizontal band so
        // translucent pixels are blended exactly once.
        let mut edges: Vec<_> = regions
            .iter()
            .flat_map(|r| [r[1].min(h), r[3].min(h)])
            .collect();
        edges.sort_unstable();
        edges.dedup();
        regions.sort_unstable_by_key(|r| r[0]);
        for band in edges.windows(2) {
            let (top, bottom) = (band[0], band[1]);
            let mut span = None;
            for &[left, y, right, end] in &regions {
                let right = right.min(w);
                if y > top || end < bottom || left >= right {
                    continue;
                }
                match span {
                    Some((l, r)) if left <= r => span = Some((l, r.max(right))),
                    old => {
                        if let Some((l, r)) = old {
                            pass.set_scissor_rect(l, top, r - l, bottom - top);
                            pass.draw(0..3, 0..1);
                        }
                        span = Some((left, right));
                    }
                }
            }
            if let Some((l, r)) = span {
                pass.set_scissor_rect(l, top, r - l, bottom - top);
                pass.draw(0..3, 0..1);
            }
        }
    }

    fn draw_post_egui_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        label: &'static str,
        pipeline: &wgpu::RenderPipeline,
        [left, top, right, bottom]: [u32; 4],
    ) {
        self.draw_ui_pass(encoder, target, label, pipeline, [left, top, right, bottom], 3, 1);
    }

    fn draw_ui_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        label: &'static str,
        pipeline: &wgpu::RenderPipeline,
        [left, top, right, bottom]: [u32; 4],
        vertices: u32,
        instances: u32,
    ) {
        if left >= right || top >= bottom {
            return;
        }
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.config.format.remove_srgb_suffix()),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, self.bindings.as_ref().unwrap(), &[]);
        pass.set_scissor_rect(left, top, right - left, bottom - top);
        pass.draw(0..vertices, 0..instances);
    }

    fn draw_dock_tip_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        params: &Params,
    ) {
        let [w, h] = [self.config.width, self.config.height];
        let s = params.dock_view[2];
        let base_y = params.dock_view[1] - 340.0;
        let [tx, ty, _, _] = params.dock_tip;
        let rect = [
            ((tx - 115.0) * s).floor().max(0.0) as u32,
            ((ty - 52.0 + base_y) * s).floor().max(0.0) as u32,
            (((tx + 115.0) * s).ceil().max(0.0) as u32).min(w),
            (((ty + 28.0 + base_y) * s).ceil().max(0.0) as u32).min(h),
        ];
        self.draw_post_egui_pass(
            encoder,
            target,
            "dock tip overlay",
            &self.dock_tip_overlay_pipeline,
            rect,
        );
    }

    fn draw_titlebar_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        params: &Params,
    ) {
        let [w, h] = [self.config.width, self.config.height];
        let dpi = params.screen[3];
        let bottom = ((116.0 * dpi).ceil() as u32).min(h);
        self.draw_post_egui_pass(
            encoder,
            target,
            "titlebar modal overlay",
            &self.titlebar_overlay_pipeline,
            [0, 0, w, bottom],
        );
    }

    fn draw_wallpapers_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        params: &Params,
    ) {
        let [w, h] = [self.config.width, self.config.height];
        if params.skwd_meta[0] == crate::wallpapers::SKWD_RADIAL_MODE {
            // The fullscreen fan is composed behind the launcher chrome.
            return;
        }
        if params.skwd_meta[0] != 0 {
            // The regular launcher already drew the wallpaper and its bars.
            // Draw the cards and controls only inside the selector's canvas.
            let [_, y, scale, height] = params.wall_rect;
            let top = (y as u32).min(h);
            let bottom = ((y + scale * height).round() as u32).min(h);
            self.draw_ui_pass(encoder, target, "Skwd wallpaper picker", &self.wallpapers_overlay_pipeline,
                [0, top, w, bottom], 6, params.skwd_meta[1] + 1);
            return;
        }
        let [x, y, scale, height] = params.wall_rect;
        // Include the falloff outside the panel and the tube's glow.
        let (mx, my) = (
            (1260.0 * 0.02 + 125.0) * scale,
            (height * 0.02 + 150.0) * scale,
        );
        let rect = [
            ((x - mx).floor().max(0.0) as u32).min(w),
            ((y - my).floor().max(0.0) as u32).min(h),
            ((x + 1260.0 * scale + mx).ceil().max(0.0) as u32).min(w),
            ((y + height * scale + my).ceil().max(0.0) as u32).min(h),
        ];
        self.draw_post_egui_pass(
            encoder,
            target,
            "wallpapers modal overlay",
            &self.wallpapers_overlay_pipeline,
            rect,
        );
    }

    fn draw_modal_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        params: &Params,
    ) {
        let [w, h] = [self.config.width, self.config.height];
        let rect = if params.monitor_ui[3] > 0.0 {
            [0, 0, w, h]
        } else {
            let dpi = params.screen[3];
            [
                w.saturating_sub((484.0 * dpi).ceil() as u32),
                (30.0 * dpi).floor() as u32,
                w,
                ((284.0 * dpi).ceil() as u32).min(h),
            ]
        };
        self.draw_post_egui_pass(
            encoder,
            target,
            "notifications and monitor modal overlay",
            &self.modal_overlay_pipeline,
            rect,
        );
    }

    fn should_use_video_planes(
        layered_enabled: bool,
        fast_video: bool,
        hold_shared_frame: bool,
        background_only: bool,
        camera_parallax_active: bool,
        wall_dim: f32,
        wall_rect_scale: f32,
        source_size: [u32; 2],
        view_size: [u32; 2],
        crop: [f32; 4],
    ) -> bool {
        // Keep the window surface on the PreMultiplied DirectComposition visual
        // (preventing VRR/MPO cursor lag on high-refresh displays), while
        // compositing video + ui_cache into that single swapchain by default.
        // Presenting two concurrent Fifo swapchains (video + animated Home/Dino
        // UI) contends on the DX12 queue and drops web wallpapers to ~40 FPS,
        // and a static 1.0x opaque video plane triggers Windows VRR/MPO lag.
        // Opt in with IKA_DCOMP_VIDEO=force only for A/B diagnostics.
        layered_enabled
            && fast_video
            && !hold_shared_frame
            && !background_only
            && camera_parallax_active
            && wall_dim == 0.0
            && wall_rect_scale <= 0.0
            && video_planes::VideoPlanes::can_present(source_size, view_size, crop)
    }

    pub fn draw(
        &mut self,
        window: &Window,
        params: &mut Params,
        snapshot: Option<&Path>,
        hold_shared_frame: bool,
        paint: Option<&Paint>,
        active_ui: bool,
        ui_due: bool,
        audio_due: bool,
        camera_parallax_active: bool,
        dock_playback: dock_preview::Playback,
    ) -> Result<DrawOutcome> {
        if self.bindings.is_none() {
            return Ok(DrawOutcome::Skipped);
        }
        let blur_active = !self.background_only && params.glass[2] > 0.0 && params.state[0] > 0.5;
        if blur_active && self.glass_blur.is_none() {
            self.glass_blur = Some(GlassBlur::new(&self.device, &self.sampler));
            self.last_blur = None;
            self.bind_source();
        }
        if !blur_active {
            self.last_blur = None;
            if self.glass_blur.take().is_some() {
                self.bind_source();
            }
        }
        let (modal_blur_alpha, modal_blur_top_y) = if self.background_only {
            (0.0, 0.0)
        } else {
            self.profile.modal_blur()
        };
        let modal_blur_active = modal_blur_alpha > 0.0;
        if modal_blur_active {
            let dpi = crate::ui_scale(window);
            let size = [self.config.width.max(1), self.config.height.max(1)];
            let format = self.config.format;
            let modal = self.modal_blur.get_or_insert_with(|| {
                ModalBlur::new(&self.device, format, &self.sampler, size, dpi)
            });
            modal.ensure_size(&self.device, format, &self.sampler, size, dpi);
        } else if self.modal_blur.is_some() {
            self.modal_blur = None;
        }
        let shared_frame = if let Some(frames) = &self.frames {
            let Some(frame) = frames.frame()? else {
                return Ok(DrawOutcome::Skipped);
            };
            Some(frame)
        } else {
            None
        };
        let shared_color = params.motion[7][3] > 0.5;
        let source_size = [self.source_texture.width(), self.source_texture.height()];
        let dock_rect = if shared_color {
            [0.0, 0.0, source_size[0] as f32, source_size[1] as f32]
        } else {
            params.frame
        };
        let main_new = self.frames.as_ref().zip(shared_frame).is_some_and(|(frames, frame)| frames.is_new(frame));
        let now = Instant::now();
        // Seed stills immediately. Give shared video a short preroll under
        // the loading cover before freezing its first dock thumbnail.
        let can_seed = !self.background_only
            && (self.frames.is_none() || self.dock_preview.seed_due(now));
        let thumbnail = self.dock_preview.frame(now, dock_playback, main_new, dock_rect, can_seed);
        params.dock_view[3] = thumbnail.previous_weight;
        let fast_copy = self.present_copy
            && self.present_copy_supported
            && self.config.alpha_mode == wgpu::CompositeAlphaMode::Opaque
            && snapshot.is_none()
            && paint.is_none()
            && self.frames.is_some()
            && params.motion[7][0] <= 0.0001
            && params.motion[7][2] <= 1.0001
            && params.wall_state[3] <= 0.0001
            && params.state[0] <= 0.5
            && params.monitor_ui[3] <= 0.0
            && params.wall_rect[2] <= 0.0
            && !modal_blur_active
            && self.source_size[0] == self.config.width
            && self.source_size[1] == self.config.height
            && self.source_format == self.config.format.remove_srgb_suffix();
        // MP4s normally have a 2560x1440 shared texture while the maximized
        // client area is a few pixels shorter. A simple encoded-color sample
        // avoids the expensive linear/sRGB conversion and branch-heavy scene
        // shader while keeping the native video resolution and UI overlay.
        let video_compatible = self.video_pipeline.is_some()
            && self.frames.is_some()
            && matches!(
                self.source_format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
            )
            && snapshot.is_none()
            && paint.is_none()
            && params.motion[7][0] <= 0.0001
            && params.monitor_ui[3] <= 0.0;
        let fast_video =
            video_compatible && (!blur_active || params.next_state[3] > 0.5) && !modal_blur_active;
        // Overlay needs the wallpaper's pixels on the same surface as the
        // bars. Keep the optional detached video plane for silent frames.
        if self.video_planes.is_some()
            && !self.video_planes_failed
            && params.audio_bar_view[0] == 0.0
            && !self.profile.has_clock_blend()
            && !audio_due
            // The console glass must be blurred and drawn with each frame.
            && !(blur_active && params.next_state[3] > 0.5)
            && self.source_format == wgpu::TextureFormat::Bgra8Unorm
            && Self::should_use_video_planes(
                self.video_planes_layered,
                fast_video,
                hold_shared_frame,
                self.background_only,
                camera_parallax_active,
                params.wall_state[3],
                params.wall_rect[2],
                self.source_size,
                [self.config.width, self.config.height],
                params.motion[6],
            )
            && let Some(frame) = shared_frame
        {
            match self.draw_video_planes(window, params, frame, active_ui, ui_due, thumbnail) {
                Ok(outcome) => return Ok(outcome),
                Err(error) => {
                    self.video_planes_failed = true;
                    eprintln!("Native video surface failed; using the wgpu compositor: {error}");
                }
            }
        }
        let bindings = self.bindings.as_ref().expect("render bindings").clone();
        let use_ui_cache = (fast_copy || fast_video) && !self.background_only;
        if !use_ui_cache {
            self.last_ui_present = None;
        }
        let Some(swap) = self.acquire()? else {
            return Ok(DrawOutcome::Skipped);
        };
        // Crossfades, dimming, blur tools and modal panels keep their original
        // linear-space math. No intermediate image or extra pass for Home.
        let home = !self.background_only
            && !blur_active
            && params.home_view[2] > 0.0
            && params.motion[7][3] > 0.5
            && params.motion[7][0] == 0.0
            && params.wall_state[3] == 0.0
            && params.monitor_ui[3] == 0.0
            && params.wall_rect[2] == 0.0;
        let sample_optimized = self
            .timings
            .as_ref()
            .filter(|_| home && paint.is_none())
            .map(|t| {
                let count = t.count.get().wrapping_add(1);
                t.count.set(count);
                (count % 32 < 2).then_some(count % 2 == count / 32 % 2)
            })
            .flatten();
        let home = home && sample_optimized.is_none_or(|optimized| optimized);
        let was_video_planes = self
            .video_planes
            .as_ref()
            .is_some_and(video_planes::VideoPlanes::is_video_attached);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        self.copy_fresh_shared_frame(&mut encoder, main_new);
        let mut ui_updated = !use_ui_cache;
        if fast_copy || fast_video {
            if use_ui_cache {
                let ui_size = [self.config.width.max(1), self.config.height.max(1)];
                let format = self.config.format;
                let (target, resized) = match self.ui_cache.as_mut() {
                    Some(cache) => {
                        let resized = cache.ensure_size(&self.device, format, &self.sampler, ui_size);
                        (cache.texture.clone(), resized)
                    }
                    None => {
                        let cache = self.ui_cache.insert(UiCache::new(&self.device, format, &self.sampler, ui_size));
                        (cache.texture.clone(), true)
                    }
                };
                let (stamp, _) = self.ui_stamp(params);
                let catalog_open = params.wall_rect[2] > 0.0;
                let update_ui = resized
                    || was_video_planes
                    || self.last_ui_present.is_none()
                    || self.should_update_ui(
                        now,
                        active_ui,
                        ui_due,
                        &thumbnail,
                        stamp,
                        blur_active && fast_copy && main_new,
                        catalog_open,
                    );
                let vhash = (!fast_copy).then(|| Self::video_uniform_hash(params));
                let need_uniforms = if fast_copy {
                    update_ui || (!self.background_only && params.audio_bar_view[0] > 0.0)
                } else {
                    update_ui || self.last_video_uniform_hash != vhash
                };
                if need_uniforms {
                    self.stage_uniforms(&mut encoder, params);
                    self.last_video_uniform_hash = vhash;
                }
                if update_ui {
                    self.dock_preview.encode(&self.device, &mut encoder, &self.queue, thumbnail, source_size, !shared_color);
                    if blur_active
                        && fast_copy
                        && self.last_blur.is_none_or(|(at, prev_glass, prev_crop)| {
                            params.glass != prev_glass
                                || ((main_new || params.motion[6] != prev_crop)
                                    && now - at >= Duration::from_millis(62))
                        })
                    {
                        self.glass_blur.as_ref().unwrap().encode(&mut encoder, &self.glass_capture_pipeline, &bindings);
                        self.last_blur = Some((now, params.glass, params.motion[6]));
                    }
                    self.encode_ui_passes(&mut encoder, &target, params);
                    self.last_ui_present = Some((now, stamp));
                    self.last_ui_crop = params.motion[6];
                    ui_updated = true;
                }
            } else if !self.background_only {
                let vhash = (!fast_copy).then(|| Self::video_uniform_hash(params));
                if fast_copy || self.last_video_uniform_hash != vhash {
                    self.stage_uniforms(&mut encoder, params);
                    self.last_video_uniform_hash = vhash;
                }
            }
            if fast_copy {
                let source_aspect = self.source_size[0] as f32 / self.source_size[1] as f32;
                let target_aspect = self.config.width as f32 / self.config.height as f32;
                let mut origin = wgpu::Origin3d::ZERO;
                if source_aspect > target_aspect {
                    let visible = (self.source_size[1] as f32 * target_aspect)
                        .round()
                        .clamp(1.0, self.source_size[0] as f32)
                        as u32;
                    origin.x = (self.source_size[0] - visible) / 2;
                } else if source_aspect < target_aspect {
                    let visible = (self.source_size[0] as f32 / target_aspect)
                        .round()
                        .clamp(1.0, self.source_size[1] as f32)
                        as u32;
                    origin.y = (self.source_size[1] - visible) / 2;
                }
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.source_texture,
                        mip_level: 0,
                        origin,
                        aspect: wgpu::TextureAspect::All,
                    },
                    swap.texture.as_image_copy(),
                    wgpu::Extent3d {
                        width: self.config.width,
                        height: self.config.height,
                        depth_or_array_layers: 1,
                    },
                );
                if !self.background_only && params.audio_bar_view[0] > 0.0 {
                    let top = params.audio_bar_view[1].floor() as u32;
                    self.draw_post_egui_pass(
                        &mut encoder, &swap.texture, "audio bars over copied wallpaper",
                        &self.audio_bars_pipeline, [0, top, self.config.width, self.config.height],
                    );
                }
            } else {
                if blur_active {
                    // Same frame as the video pass below, so the glass never lags.
                    self.glass_blur.as_ref().unwrap().encode(&mut encoder, &self.glass_capture_pipeline, &bindings);
                }
                let view = swap.texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(self.config.format.remove_srgb_suffix()),
                    ..Default::default()
                });
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("native-rate shared video"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::DontCare(unsafe {
                                wgpu::LoadOpDontCare::enabled()
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(self.video_pipeline.as_ref().expect("video pipeline"));
                pass.set_bind_group(0, &bindings, &[]);
                pass.draw(0..3, 0..1);
            }
            if !self.background_only {
                self.profile.encode_clock_blend(&mut encoder, &swap.texture);
            }
            if let Some(cache) = self.ui_cache.as_ref().filter(|_| use_ui_cache) {
                cache.composite(&mut encoder, &swap.texture, self.config.format.remove_srgb_suffix());
            }
        } else {
        self.stage_uniforms(&mut encoder, params);
        self.last_video_uniform_hash = None;
        self.dock_preview.encode(&self.device, &mut encoder, &self.queue, thumbnail, source_size, !shared_color);
        if blur_active {
            self.glass_blur.as_ref().unwrap().encode(&mut encoder, &self.glass_capture_pipeline, &bindings);
        }
            let mut modal_backdrop_stamp = None;
            let update_modal_blur = if modal_blur_active {
                let mut h = DefaultHasher::new();
                h.write(bytemuck::bytes_of(&params.screen));
                h.write(bytemuck::bytes_of(&params.frame));
                h.write(bytemuck::bytes_of(&params.button));
                h.write(bytemuck::bytes_of(&params.glass));
                h.write(bytemuck::bytes_of(&params.state));
                h.write(bytemuck::cast_slice(&params.motion[5..=7]));
                h.write_u32(params.wall_state[3].to_bits());
                h.write(bytemuck::bytes_of(&params.home_view));
                h.write(bytemuck::bytes_of(&params.home_controls));
                h.write(bytemuck::bytes_of(&params.home_rects));
                h.write(bytemuck::bytes_of(&params.home_phase));
                h.write(bytemuck::bytes_of(&params.dock_view));
                h.write(bytemuck::bytes_of(&params.dock_phase));
                h.write(bytemuck::bytes_of(&params.audio_bar_view));
                h.write(bytemuck::cast_slice(&params.audio_bands));
                h.write(bytemuck::bytes_of(&params.title_phase));
                h.write(bytemuck::bytes_of(&params.theme));
                h.write_u64(shared_frame.unwrap_or(0));
                if self.profile.has_clock_blend() {
                    h.write_u64(self.profile.stamp());
                }
                let stamp = h.finish();
                let changed = self.profile.has_underlay()
                    || main_new
                    || self.modal_blur.as_ref().unwrap().backdrop_stamp != Some(stamp);
                modal_backdrop_stamp = (!self.profile.has_underlay()).then_some(stamp);
                changed
            } else {
                true
            };
            if update_modal_blur {
                let scene_target = if modal_blur_active {
                    &self.modal_blur.as_ref().unwrap().scene_tex
                } else {
                    &swap.texture
                };
                let view = scene_target.create_view(&wgpu::TextureViewDescriptor {
                    format: home.then(|| self.config.format.remove_srgb_suffix()),
                    ..Default::default()
                });
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("one swapchain target"),
                    timestamp_writes: sample_optimized
                        .and_then(|_| self.timings.as_ref())
                        .map(|t| wgpu::RenderPassTimestampWrites {
                            query_set: &t.query,
                            beginning_of_pass_write_index: Some(0),
                            end_of_pass_write_index: Some(1),
                        }),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            // All paths cover every pixel with opaque, unblended
                            // writes before storing or drawing the loading overlay.
                            load: wgpu::LoadOp::DontCare(unsafe { wgpu::LoadOpDontCare::enabled() }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_bind_group(0, &bindings, &[]);
                if home {
                    let (w, h) = (self.config.width, self.config.height);
                    let dpi = params.screen[3];
                    let [_, center, scale, _] = params.home_view;
                    let title_end = 116.0 * dpi;
                    // Outside the title, home controls and dock this fragment costs a
                    // texture sample. Disjoint scissors write every pixel once.
                    let top = (title_end.ceil() as u32).min(h);
                    let toolbar_top = crate::home::toolbar_bounds(params.home_toolbar_view)[1];
                    let bottom = ((center - 134.0 * scale)
                        .min(toolbar_top)
                        .min(h as f32 - 251.0 * params.dock_view[2])
                        .floor() as u32)
                        .clamp(top, h);
                    for (start, end, pipeline) in [
                        (0, top, &self.home_pipeline),
                        (top, bottom, &self.wallpaper_pipeline),
                        (bottom, h, &self.home_pipeline),
                    ] {
                        if start < end {
                            pass.set_pipeline(pipeline);
                            pass.set_scissor_rect(0, start, w, end - start);
                            pass.draw(0..3, 0..1);
                        }
                    }
                } else {
                    pass.set_pipeline(&self.pipeline);
                    pass.draw(0..3, 0..1);
                }
                drop(pass);
                if !self.background_only {
                    self.profile.encode_clock_blend(&mut encoder, scene_target);
                }
            }
            if modal_blur_active {
                if update_modal_blur && self.profile.has_underlay() {
                    self.profile.encode_underlay(
                        &mut encoder,
                        &self.modal_blur.as_ref().unwrap().scene_tex,
                    );
                }
                let modal = self.modal_blur.as_mut().unwrap();
                modal.encode(
                    &self.device,
                    &mut encoder,
                    &self.queue,
                    &swap.texture,
                    self.config.format,
                    window,
                    modal_blur_alpha,
                    modal_blur_top_y,
                    update_modal_blur,
                );
                modal.backdrop_stamp = modal_backdrop_stamp;
                if self.profile.has_backdrop() {
                    self.profile.encode_backdrop(&mut encoder, &swap.texture);
                }
                self.draw_titlebar_pass(&mut encoder, &swap.texture, params);
            }
        }
        if !self.background_only && !use_ui_cache {
            if self.profile.has_tube_capture() {
                self.profile.encode_tube_capture(
                    &mut encoder,
                    [swap.texture.width(), swap.texture.height()],
                );
            }
            self.profile.encode(&mut encoder, &swap.texture);
            if params.dock_tip[3] > 0.0 {
                self.draw_dock_tip_pass(&mut encoder, &swap.texture, params);
            }
            if params.wall_rect[2] > 0.0 {
                self.draw_wallpapers_pass(&mut encoder, &swap.texture, params);
            }
            if params.skwd_meta[0] == 0 {
                self.profile.encode_overlay(&mut encoder, &swap.texture);
                if params.title_phase[3] > 0.0 || params.monitor_ui[3] > 0.0 {
                    self.draw_modal_pass(&mut encoder, &swap.texture, params);
                }
            }
        }
        if let (Some(startup), Some(paint)) = (self.startup.as_mut(), paint) {
            startup.encode(
                &self.device,
                &mut encoder,
                &self.queue,
                &swap.texture,
                paint,
                wgpu::LoadOp::Load,
            );
        }
        // Verification alone copies the finished swapchain image to a CPU buffer.
        let stride = (self.config.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = snapshot.map(|_| {
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("test screenshot only"),
                size: u64::from(stride) * u64::from(self.config.height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                swap.texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(stride),
                        rows_per_image: None,
                    },
                },
                wgpu::Extent3d {
                    width: self.config.width,
                    height: self.config.height,
                    depth_or_array_layers: 1,
                },
            );
            buffer
        });
        if let Some(t) = sample_optimized.and_then(|_| self.timings.as_ref()) {
            encoder.resolve_query_set(&t.query, 0..2, &t.resolve, 0);
            encoder.copy_buffer_to_buffer(&t.resolve, 0, &t.read, 0, 16);
        }
        let submission = self.queue.submit([encoder.finish()]);
        self.uniform_ring.remap_submitted();
        if let Some(modal) = self.modal_blur.as_mut() {
            modal.remap_submitted();
        }
        if let Some(startup) = self.startup.as_mut() {
            startup.remap_submitted();
        }
        self.dock_preview.remap_submitted();
        self.profile.presented()?;
        if let (Some(frames), Some(frame)) = (&self.frames, shared_frame) {
            if hold_shared_frame {
                frames.hold(frame);
            } else {
                frames.release(frame)?;
            }
        }
        window.pre_present_notify();
        swap.present();
        if let Some(planes) = &mut self.video_planes {
            planes.hide_profile()?;
            planes.hide_video()?;
        }
        if ui_updated {
            self.dock_preview.presented(thumbnail);
        }
        if let (Some(optimized), Some(t)) = (sample_optimized, self.timings.as_ref()) {
            let (tx, rx) = std::sync::mpsc::channel();
            t.read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            self.device.poll(wgpu::PollType::Wait {
                submission_index: Some(submission.clone()),
                timeout: Some(Duration::from_secs(2)),
            })?;
            rx.recv_timeout(Duration::from_secs(2))??;
            let bytes = t.read.slice(..).get_mapped_range();
            let ticks: &[u64] = bytemuck::cast_slice(&bytes);
            let us = ticks[1].saturating_sub(ticks[0]) as f64
                * f64::from(self.queue.get_timestamp_period())
                / 1000.0;
            drop(bytes);
            t.read.unmap();
            println!(
                "GPU pass us {} {us:.2}",
                if optimized { "home" } else { "reference" }
            );
        }
        if let (Some(buffer), Some(file)) = (readback, snapshot) {
            let (tx, rx) = std::sync::mpsc::channel();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = tx.send(result);
                });
            self.device.poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(5)),
            })?;
            rx.recv_timeout(Duration::from_secs(1))??;
            let pixels = buffer.slice(..).get_mapped_range();
            let width = self.config.width * 4;
            let mut rgba = Vec::with_capacity((width * self.config.height) as usize);
            for row in pixels.chunks_exact(stride as usize) {
                rgba.extend_from_slice(&row[..width as usize]);
            }
            if self.config.format == wgpu::TextureFormat::Bgra8UnormSrgb {
                for pixel in rgba.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
            }
            let mut png =
                png::Encoder::new(File::create(file)?, self.config.width, self.config.height);
            png.set_color(png::ColorType::Rgba);
            png.set_depth(png::BitDepth::Eight);
            png.write_header()?.write_image_data(&rgba)?;
        }
        Ok(if ui_updated {
            DrawOutcome::Full
        } else {
            DrawOutcome::VideoOnly
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Gpu;

    #[test]
    fn video_planes_disabled_when_parallax_is_inactive() {
        let crop_1x = [1.0 / 2560.0, 1.0 / 1440.0, 0.0, 29.0 / 1440.0];
        let crop_1_1x = [1.0 / (2560.0 * 1.1), 1.0 / (1440.0 * 1.1), 0.0, 0.0];

        // Default mode stays on the single PreMultiplied swapchain + ui_cache
        // to avoid 2-swapchain contention on Home/Dino and VRR/MPO mouse lag.
        assert!(!Gpu::should_use_video_planes(
            false,
            true,
            false,
            false,
            true,
            0.0,
            0.0,
            [2560, 1440],
            [2560, 1382],
            crop_1_1x,
        ));

        // Even when explicitly forced for diagnostics, layered planes still
        // require active parallax, no dimming, and closed Wallpapers panel.
        assert!(Gpu::should_use_video_planes(
            true,
            true,
            false,
            false,
            true,
            0.0,
            0.0,
            [2560, 1440],
            [2560, 1382],
            crop_1_1x,
        ));
        assert!(!Gpu::should_use_video_planes(
            true,
            true,
            false,
            false,
            false,
            0.0,
            0.0,
            [2560, 1440],
            [2560, 1382],
            crop_1x,
        ));
        assert!(!Gpu::should_use_video_planes(
            true,
            true,
            false,
            false,
            true,
            0.1,
            0.0,
            [2560, 1440],
            [2560, 1382],
            crop_1_1x,
        ));
        assert!(!Gpu::should_use_video_planes(
            true,
            true,
            false,
            false,
            true,
            0.0,
            1.0,
            [2560, 1440],
            [2560, 1382],
            crop_1_1x,
        ));
    }

    #[test]
    fn video_uniform_hash_ignores_ui_clocks_and_tracks_video_state() {
        use bytemuck::Zeroable;
        let mut a = super::Params::zeroed();
        a.screen = [2560.0, 1440.0, 1.0, 1.0];
        a.motion[6] = [0.0, 0.0, 1.0, 1.0];
        let mut b = a;
        b.title_phase = [123.0, 456.0, 1.0, 0.0];
        b.dock_phase = [1.0, 2.0, 3.0, 4.0];
        b.home_phase = [5.0, 6.0, 7.0, 8.0];
        assert_eq!(Gpu::video_uniform_hash(&a), Gpu::video_uniform_hash(&b));

        b.motion[6] = [0.1, 0.0, 0.9, 1.0];
        assert_ne!(Gpu::video_uniform_hash(&a), Gpu::video_uniform_hash(&b));

        let mut c = a;
        c.audio_bar_view = [1.0, 0.0, 100.0, 20.0];
        c.audio_bands[0] = [0.5, 0.2, 0.1, 0.0];
        assert_ne!(Gpu::video_uniform_hash(&a), Gpu::video_uniform_hash(&c));
    }

    #[test]
    fn params_uniform_slices_match_copy_alignment() {
        let align = wgpu::COPY_BUFFER_ALIGNMENT as usize;
        assert_eq!(std::mem::size_of::<super::Params>() % align, 0);
        assert_eq!(std::mem::offset_of!(super::Params, wall_rows) % align, 0);
        assert_eq!(std::mem::offset_of!(super::Params, home_rects) % align, 0);
    }
}

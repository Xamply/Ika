//! The Gestor's island and plates on the GPU (stage.wgsl), as an egui paint callback.
//! Textures are decoded on a background thread the first time the section is drawn.

use bytemuck::{Pod, Zeroable};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

const ISLAND: &[u8] = include_bytes!("assets/island.png");
const SCENE: &str = include_str!("assets/island-scene.json");
const FACES: [&[u8]; 4] = [
    include_bytes!("assets/plate-face-0.png"),
    include_bytes!("assets/plate-face-1.png"),
    include_bytes!("assets/plate-face-2.png"),
    include_bytes!("assets/plate-face-3.png"),
];
// RGB = glow masks, A = lip mask.
const GLOWS: [&[u8]; 2] = [
    include_bytes!("assets/plate-glow-0.png"),
    include_bytes!("assets/plate-glow-1.png"),
];
const GRAD: &[u8] = include_bytes!("assets/plate-gradients.png");
const GRAD_ALPHA: &[u8] = include_bytes!("assets/plate-gradients-alpha.png");

#[derive(serde::Deserialize)]
struct Scene {
    region: [f32; 4],
    #[serde(rename = "viewProj")]
    view_proj: [f32; 16],
    view: [f32; 3],
    ext: f32,
    lights: Vec<[f32; 4]>,
    flames: Vec<[[f32; 3]; 2]>,
    fireflies: Vec<[f32; 4]>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    square: [f32; 4],
    screen: [f32; 4],
    lift: [f32; 4],
    offs: [f32; 4],
    offs2: [f32; 4],
    state: [f32; 4],
    region: [f32; 4],
    vp: [[f32; 4]; 4],
    view: [f32; 4],
    dock: [f32; 4],
    lights: [[f32; 4]; 8],
}

/// rng() of manager-plates.js (mulberry32), so stars and waves come out the same.
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x6d2b79f5);
        let a = self.0;
        let mut t = (a ^ (a >> 15)).wrapping_mul(1 | a);
        t = t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t)) ^ t;
        ((t ^ (t >> 14)) as f64 / 4294967296.0) as f32
    }
}

fn hex(c: &str) -> [f32; 3] {
    let v = |i: usize| u8::from_str_radix(&c[i..i + 2], 16).unwrap_or(0) as f32 / 255.0;
    [v(1), v(3), v(5)]
}

/// PLATES of manager-plates.js: glow, edge and peak colours, seed.
const PLATES: [(&str, &str, &[&str], u32); 4] = [
    ("#7dff2a", "#d4ff8a", &["#c8ff4d", "#e6ffb0", "#9cff3a"], 3),
    ("#ff3b2f", "#ff9a3c", &["#ff7a1f", "#ffb347", "#ff3d6e", "#c13cff"], 11),
    ("#8a2cff", "#2f6bff", &["#b04dff", "#3f7dff", "#9a45ff", "#2a5cff"], 23),
    ("#5cd2ff", "#bff0ff", &["#d6f7ff", "#9ee6ff", "#e9fbff"], 41),
];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Wave {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    col: [f32; 4],
    s: [f32; 12],
}

/// The waves of every plate (WAVES of manager-plates.js), glow layer then core layer.
fn waves() -> Vec<Wave> {
    let mut base = Vec::new();
    for (i, (glow, edge, peaks, seed)) in PLATES.iter().enumerate() {
        let mut cols = vec![*glow, *edge];
        cols.extend(peaks.iter());
        for k in 0..5u32 {
            let c = cols[k as usize % cols.len()];
            let mut r = Rng(seed * 13 + k);
            let mut stops = [0.0f32; 12];
            for q in 0..10 {
                let v = r.next();
                let a = if v < 0.4 { 0.03 + r.next() * 0.07 } else if v < 0.8 { 0.18 + r.next() * 0.15 } else { 0.45 + r.next() * 0.15 };
                stops[q] = (a * 100.0).round() / 100.0;
            }
            let drift = (8.0 + r.next() * 10.0) * if k % 2 == 1 { -1.0 } else { 1.0 };
            let amp = 5.0 + r.next() * 4.0;
            let fine = 0.3 + r.next() * 0.3;
            let jag = 0.7 + r.next() * 0.5;
            let spike = 1.2 + r.next() * 1.0;
            let speed = 0.18 + r.next() * 0.12;
            let ph = r.next() * 100.0;
            let rgb = hex(if k == 0 { edge } else { c });
            base.push((i, k, drift, amp, fine, jag, spike, speed, ph, rgb, stops));
        }
    }
    let mut out = Vec::new();
    // the glow (wide, sigma 4, .6) of every wave, then the cores (sigma .9, .55)
    for core in [false, true] {
        for &(i, k, drift, amp, fine, jag, spike, speed, ph, rgb, stops) in &base {
            let half = if core { if k == 0 { 1.0 } else { 0.8 } } else if k == 0 { 2.5 } else { 2.0 };
            let (blur, op) = if core { (0.9, 0.55) } else { (4.0, 0.6) };
            out.push(Wave {
                a: [i as f32, k as f32, drift, 2.0 + k as f32 * 1.8],
                b: [amp, fine, jag, spike],
                c: [speed, ph, half, blur],
                col: [rgb[0], rgb[1], rgb[2], op],
                s: stops,
            });
        }
    }
    out
}

fn stars() -> Vec<[f32; 4]> {
    let mut r = Rng(7);
    (0..90)
        .map(|_| {
            let cx = r.next() * 1000.0;
            let cy = r.next() * 1000.0;
            let rad = r.next() * 1.1 + 0.2;
            let op = ((0.15 + r.next() * 0.5) * 100.0).round() / 100.0;
            [cx, cy, rad, op]
        })
        .collect()
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Fx {
    a: [f32; 4],
    b: [f32; 4],
}

fn premultiply(mut img: image::RgbaImage) -> image::RgbaImage {
    for p in img.pixels_mut() {
        let a = u16::from(p[3]);
        for c in 0..3 {
            p[c] = ((u16::from(p[c]) * a + 127) / 255) as u8;
        }
    }
    img
}

/// The section's GPU objects, loaded on demand when entering Gestor and released when leaving.
pub fn shared() -> Assets {
    static A: std::sync::OnceLock<Assets> = std::sync::OnceLock::new();
    A.get_or_init(Assets::default).clone()
}

#[derive(Clone, Default)]
pub struct Assets {
    slot: Arc<Mutex<Option<Gpu>>>,
    pipelines: Arc<Mutex<Option<Arc<Pipelines>>>>,
    ready: Arc<AtomicBool>,
    loading: Arc<AtomicBool>,
    epoch: Arc<AtomicU64>,
}

impl Assets {
    pub fn ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
    pub fn is_loading(&self) -> bool {
        self.loading.load(Ordering::Acquire)
    }
    fn take(&self) -> Option<Gpu> {
        self.slot.try_lock().ok()?.take()
    }
    pub fn clear(&self) -> bool {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        let was_loading = self.loading.swap(false, Ordering::AcqRel);
        let was_ready = self.ready.swap(false, Ordering::AcqRel);
        let had_queued = self
            .slot
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .is_some();
        was_loading || was_ready || had_queued
    }
}

/// Decodes and uploads Gestor's GPU resources on demand without blocking the UI thread.
pub fn start_load(
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    assets: Assets,
    wake: winit::event_loop::EventLoopProxy<()>,
) {
    if assets.ready() || assets.loading.swap(true, Ordering::AcqRel) {
        return;
    }
    let my_gen = assets.epoch.load(Ordering::Acquire);
    let cached_pipelines = assets.pipelines.lock().ok().and_then(|g| g.clone());
    std::thread::spawn(move || {
        let Some(gpu) = Gpu::new(&device, &queue, format, cached_pipelines) else {
            if assets.epoch.load(Ordering::Acquire) == my_gen {
                assets.loading.store(false, Ordering::Release);
            }
            crate::resident_memory::collect_heap();
            return;
        };
        if let Ok(mut p) = assets.pipelines.lock()
            && p.is_none()
        {
            *p = Some(gpu.pipelines.clone());
        }
        if assets.epoch.load(Ordering::Acquire) != my_gen {
            drop(gpu);
            crate::resident_memory::collect_heap();
            return;
        }
        if let Ok(mut g) = assets.slot.lock() {
            if assets.epoch.load(Ordering::Acquire) != my_gen {
                drop(gpu);
                crate::resident_memory::collect_heap();
                return;
            }
            *g = Some(gpu);
        }
        assets.ready.store(true, Ordering::Release);
        assets.loading.store(false, Ordering::Release);
        crate::resident_memory::collect_heap();
        let _ = wake.send_event(());
    });
}

struct Pipelines {
    island: wgpu::RenderPipeline,
    fx: wgpu::RenderPipeline,
    face: wgpu::RenderPipeline,
    light: wgpu::RenderPipeline,
    wave: wgpu::RenderPipeline,
    star: wgpu::RenderPipeline,
    veil: wgpu::RenderPipeline,
    shade: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

pub struct Gpu {
    pipelines: Arc<Pipelines>,
    wave_buf: wgpu::Buffer,
    wave_count: u32,
    star_buf: wgpu::Buffer,
    uniforms: wgpu::Buffer,
    uniform_ring: crate::gpu::StagingRing,
    fx_buf: wgpu::Buffer,
    fx_count: u32,
    bind: wgpu::BindGroup,
    scene: Scene,
    last_seq: u64,
}

impl Gpu {
    pub fn remap_staging(&mut self) {
        self.uniform_ring.remap_submitted();
    }
}

fn upload_single_2d(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    img: &image::RgbaImage,
    label: &str,
) -> wgpu::TextureView {
    let (w, h) = img.dimensions();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        img.as_raw(),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([]);
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
    tex.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        ..Default::default()
    })
}

fn upload_array_2d(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    slices: &[&[u8]],
    premul: bool,
    label: &str,
) -> Option<wgpu::TextureView> {
    let decode_slice = |b: &[u8]| -> Option<image::RgbaImage> {
        let img = image::load_from_memory(b).ok()?.to_rgba8();
        Some(if premul { premultiply(img) } else { img })
    };
    let first = decode_slice(slices.first()?)?;
    let (w, h) = first.dimensions();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: slices.len() as u32 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let write_layer = |layer: u32, img: &image::RgbaImage| {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                aspect: wgpu::TextureAspect::All,
            },
            img.as_raw(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
    };
    write_layer(0, &first);
    drop(first);
    for (i, bytes) in slices.iter().enumerate().skip(1) {
        let img = decode_slice(bytes)?;
        write_layer(i as u32, &img);
    }
    Some(tex.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    }))
}

impl Pipelines {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Arc<Self> {
        let passthrough = |bytes: &'static [u8]| unsafe {
            device.create_shader_module_passthrough(wgpu::ShaderModuleDescriptorPassthrough {
                dxil: Some(bytes.into()),
                ..Default::default()
            })
        };
        let modules = if device.features().contains(wgpu::Features::PASSTHROUGH_SHADERS) {
            [
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_vs_island.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_fs_island.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_vs_fx.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_fs_fx.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_vs_plate.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_fs_face.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_fs_light.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_vs_wave.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_fs_wave.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_vs_star.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_fs_star.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_vs_veil.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_fs_veil.cso"))),
                passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/gestor_fs_shade.cso"))),
            ]
        } else {
            let s = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Gestor stage"),
                source: wgpu::ShaderSource::Wgsl(include_str!("stage.wgsl").into()),
            });
            std::array::from_fn(|_| s.clone())
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gestor linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let tex_entry = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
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
        let arr = wgpu::TextureViewDimension::D2Array;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gestor stage"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex_entry(1, d2),
                tex_entry(2, arr),
                tex_entry(3, arr),
                tex_entry(4, d2),
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gestor stage"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let premul = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        // mix-blend-mode: screen on colour, coverage on alpha
        let screen = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrc, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha, operation: wgpu::BlendOperation::Add },
        };
        let fx_layout = [wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Fx>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
        }];
        let pipeline = |vs_m: &wgpu::ShaderModule, vs: &str, fs_m: &wgpu::ShaderModule, fs: &str, blend, buffers: &[wgpu::VertexBufferLayout]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pl),
                vertex: wgpu::VertexState { module: vs_m, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                fragment: Some(wgpu::FragmentState {
                    module: fs_m,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend: Some(blend), write_mask: wgpu::ColorWrites::ALL })],
                }),
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let island = pipeline(&modules[0], "vs_island", &modules[1], "fs_island", premul, &[]);
        let fx = pipeline(&modules[2], "vs_fx", &modules[3], "fs_fx", premul, &fx_layout);
        let face = pipeline(&modules[4], "vs_plate", &modules[5], "fs_face", premul, &[]);
        let light = pipeline(&modules[4], "vs_plate", &modules[6], "fs_light", screen, &[]);
        let wave_layout = [wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Wave>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4],
        }];
        let star_layout = [wgpu::VertexBufferLayout {
            array_stride: 16,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4],
        }];
        let wave = pipeline(&modules[7], "vs_wave", &modules[8], "fs_wave", screen, &wave_layout);
        let star = pipeline(&modules[9], "vs_star", &modules[10], "fs_star", premul, &star_layout);
        let veil = pipeline(&modules[11], "vs_veil", &modules[12], "fs_veil", premul, &[]);
        let shade = pipeline(&modules[11], "vs_veil", &modules[13], "fs_shade", premul, &[]);
        Arc::new(Self { island, fx, face, light, wave, star, veil, shade, bind_layout: layout, sampler })
    }
}

impl Gpu {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat, cached: Option<Arc<Pipelines>>) -> Option<Self> {
        let scene: Scene = serde_json::from_str(SCENE).expect("island-scene.json");
        let pipelines = cached.unwrap_or_else(|| Pipelines::new(device, format));
        let island_img = premultiply(image::load_from_memory(ISLAND).ok()?.to_rgba8());
        let island = upload_single_2d(device, queue, &island_img, "gestor island");
        drop(island_img);
        let faces = upload_array_2d(device, queue, &FACES, true, "gestor faces[]")?;
        let glows = upload_array_2d(device, queue, &GLOWS, false, "gestor glows[]")?;
        let mut grad_img = image::load_from_memory(GRAD).ok()?.to_rgba8();
        let alpha_img = image::load_from_memory(GRAD_ALPHA).ok()?.to_rgba8();
        for (p, a) in grad_img.pixels_mut().zip(alpha_img.pixels()) {
            p[3] = a[0];
        }
        let grad = upload_single_2d(device, queue, &grad_img, "gestor gradients");
        drop(grad_img);
        drop(alpha_img);
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gestor uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_ring = crate::gpu::StagingRing::new(device, std::mem::size_of::<Uniforms>() as u64, "Gestor uniform staging");
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gestor stage"),
            layout: &pipelines.bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&island) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&faces) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&glows) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&grad) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::Sampler(&pipelines.sampler) },
            ],
        });
        let wave_data = waves();
        let wave_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gestor waves"),
            size: (wave_data.len() * std::mem::size_of::<Wave>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&wave_buf, 0, bytemuck::cast_slice(&wave_data));
        let star_data = stars();
        let star_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gestor stars"),
            size: (star_data.len() * 16) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&star_buf, 0, bytemuck::cast_slice(&star_data));
        let mut fx: Vec<Fx> = scene
            .flames
            .iter()
            .map(|[lo, hi]| Fx { a: [lo[0], lo[1], lo[2], 0.0], b: [hi[0], hi[1], hi[2], 0.0] })
            .collect();
        fx.extend(scene.fireflies.iter().map(|f| Fx { a: [f[0], f[1], f[2], 1.0], b: [f[3], 0.0, 0.0, 0.0] }));
        let fx_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gestor fx"),
            size: (fx.len().max(1) * std::mem::size_of::<Fx>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&fx_buf, 0, bytemuck::cast_slice(&fx));
        Some(Self { pipelines, wave_count: wave_data.len() as u32, wave_buf, star_buf, uniforms, uniform_ring, fx_buf, fx_count: fx.len() as u32, bind, scene, last_seq: 0 })
    }
}

/// What the section asks to draw this frame.
#[derive(Clone, Copy)]
pub struct Frame {
    /// The 1000x1000 plate square in points.
    pub square: egui::Rect,
    pub time: f32,
    pub opacity: f32,
    pub island: f32,
    pub lift: [f32; 4],
    pub offs: [f32; 4],
    pub offs2: [f32; 4],
    /// The veil's opacity and the section's top and bottom, in points.
    pub veil: [f32; 3],
    /// dock::scale_logical: where the dock's silhouette is
    pub dock_scale: f32,
    pub seq: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Shade,
    Veil,
    Island,
    Plates,
}

struct Callback {
    layer: Layer,
    frame: Frame,
    assets: Assets,
}

impl egui_wgpu::CallbackTrait for Callback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if !resources.contains::<Gpu>() {
            let Some(g) = self.assets.take() else { return Vec::new() };
            resources.insert(g);
        }
        let gpu = resources.get_mut::<Gpu>().unwrap();
        if gpu.last_seq == self.frame.seq {
            return Vec::new();
        }
        gpu.last_seq = self.frame.seq;
        let f = &self.frame;
        let ppp = screen.pixels_per_point;
        let s = &gpu.scene;
        let mut lights = [[0.0, -50.0, 0.0, 0.0]; 8];
        for (dst, src) in lights.iter_mut().zip(&s.lights) {
            *dst = *src;
        }
        let vp = &s.view_proj;
        let u = Uniforms {
            square: [f.square.left() * ppp, f.square.top() * ppp, f.square.width() * ppp, f.time],
            screen: [screen.size_in_pixels[0] as f32, screen.size_in_pixels[1] as f32, f.opacity, f.island],
            lift: f.lift,
            offs: f.offs,
            offs2: f.offs2,
            state: [f.veil[0], f.veil[1] * ppp, f.veil[2] * ppp, 0.0],
            region: s.region,
            vp: [[vp[0], vp[1], vp[2], vp[3]], [vp[4], vp[5], vp[6], vp[7]], [vp[8], vp[9], vp[10], vp[11]], [vp[12], vp[13], vp[14], vp[15]]],
            view: [s.view[0], s.view[1], s.view[2], s.ext],
            dock: [f.dock_scale, ppp, 0.0, 0.0],
            lights,
        };
        gpu.uniform_ring.stage(device, queue, encoder, &gpu.uniforms, bytemuck::bytes_of(&u));
        Vec::new()
    }

    fn paint(&self, info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &egui_wgpu::CallbackResources) {
        let Some(gpu) = resources.get::<Gpu>() else { return };
        pass.set_viewport(0.0, 0.0, info.screen_size_px[0] as f32, info.screen_size_px[1] as f32, 0.0, 1.0);
        pass.set_bind_group(0, &gpu.bind, &[]);
        match self.layer {
            Layer::Shade => {
                pass.set_pipeline(&gpu.pipelines.shade);
                pass.draw(0..4, 0..1);
            }
            Layer::Veil => {
                pass.set_pipeline(&gpu.pipelines.veil);
                pass.draw(0..4, 0..1);
            }
            Layer::Island => {
                pass.set_pipeline(&gpu.pipelines.island);
                pass.draw(0..4, 0..1);
                pass.set_pipeline(&gpu.pipelines.fx);
                pass.set_vertex_buffer(0, gpu.fx_buf.slice(..));
                pass.draw(0..4, 0..gpu.fx_count);
            }
            Layer::Plates => {
                pass.set_pipeline(&gpu.pipelines.star);
                pass.set_vertex_buffer(0, gpu.star_buf.slice(..));
                pass.draw(0..4, 0..90);
                // bottom to top, every plate's face and then its light
                for i in 0..4 {
                    pass.set_pipeline(&gpu.pipelines.face);
                    pass.draw(0..4, i..i + 1);
                    pass.set_pipeline(&gpu.pipelines.light);
                    pass.draw(0..4, i..i + 1);
                }
                pass.set_pipeline(&gpu.pipelines.wave);
                pass.set_vertex_buffer(0, gpu.wave_buf.slice(..));
                pass.draw(0..602, 0..gpu.wave_count);
            }
        }
    }
}

pub fn callback(rect: egui::Rect, layer: Layer, frame: Frame, assets: &Assets) -> egui::PaintCallback {
    crate::profile::egui_gpu::new_paint_callback(rect, Callback { layer, frame, assets: assets.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_gestor_assets_match_packed_dimensions() {
        let island = image::load_from_memory(ISLAND).expect("island.png").to_rgba8();
        assert_eq!(island.dimensions(), (1024, 832));

        for bytes in FACES {
            let face = image::load_from_memory(bytes).expect("plate-face").to_rgba8();
            assert_eq!(face.dimensions(), (960, 532));
        }

        assert_eq!(GLOWS.len(), 2);
        for bytes in GLOWS {
            let glow = image::load_from_memory(bytes).expect("plate-glow").to_rgba8();
            assert_eq!(glow.dimensions(), (960, 532));
            let mut min_a = 255u8;
            let mut max_a = 0u8;
            for p in glow.pixels() {
                min_a = min_a.min(p[3]);
                max_a = max_a.max(p[3]);
            }
            assert!(max_a > min_a, "packed lip alpha should vary across the plate");
        }
    }

    #[test]
    fn assets_clear_invalidates_ready_and_bumps_generation() {
        let a = Assets::default();
        assert!(!a.ready());
        a.ready.store(true, Ordering::Release);
        a.loading.store(true, Ordering::Release);
        let g0 = a.epoch.load(Ordering::Acquire);
        assert!(a.clear());
        assert!(!a.ready());
        assert!(!a.is_loading());
        assert_ne!(a.epoch.load(Ordering::Acquire), g0);
    }
}

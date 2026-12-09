use super::{
    clock_blend::ClockBlend,
    egui_gpu::{EguiGpuRenderer, PassSlot},
    tube,
};
use crate::{
    bridge_signal::FrameWake,
    shared::{SharedFrames, Source},
};
use std::error::Error;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

pub(super) struct CoverTexture {
    source: wgpu::Texture,
    cached: wgpu::Texture,
    frames: SharedFrames,
    pub(super) id: egui::TextureId,
    pub(super) width: u32,
    pub(super) height: u32,
}

fn meshes_equal(left: &[egui::ClippedPrimitive], right: &[egui::ClippedPrimitive]) -> bool {
    use egui::epaint::Primitive::{Callback, Mesh};
    left.len() == right.len()
        && left.iter().zip(right).all(|(old, new)| {
            old.clip_rect == new.clip_rect
                && match (&old.primitive, &new.primitive) {
                    (Mesh(a), Mesh(b)) => a == b,
                    (Callback(a), Callback(b)) => a.rect == b.rect,
                    _ => false,
                }
        })
}

fn has_callbacks(jobs: &[egui::ClippedPrimitive]) -> bool {
    jobs.iter()
        .any(|j| matches!(j.primitive, egui::epaint::Primitive::Callback(_)))
}

pub struct PaintGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    renderer: Option<EguiGpuRenderer>,
    overlay_renderer: Option<EguiGpuRenderer>,
    jobs: Vec<egui::ClippedPrimitive>,
    underlay_jobs: Vec<egui::ClippedPrimitive>,
    backdrop_jobs: Vec<egui::ClippedPrimitive>,
    clock_jobs: Vec<egui::ClippedPrimitive>,
    clock_blend: Option<ClockBlend>,
    clock_mask_region: Option<[u32; 4]>,
    overlay_jobs: Vec<egui::ClippedPrimitive>,
    modal_blur_alpha: f32,
    modal_blur_top_y: f32,
    model: Option<egui::TextureId>,
    model_bounds: egui::Rect,
    dragging_model: bool,
    local_jobs: Vec<egui::ClippedPrimitive>,
    uploaded_main_region: Option<[u32; 4]>,
    main_dirty: bool,
    underlay_dirty: bool,
    backdrop_dirty: bool,
    tube_dirty: bool,
    overlay_dirty: bool,
    pixels_per_point: f32,
    stamp: u64,
    ui_stamp: u64,
    crt_atlas: wgpu::TextureView,
    crt_sampler: wgpu::Sampler,
    tube_jobs: Vec<egui::ClippedPrimitive>,
    tube_paint: Option<tube::Paint>,
    tube_target: Option<tube::Target>,
    tube_painter: Option<tube::Painter>,
    pub(super) cover: Option<CoverTexture>,
    pub(super) collection_art: Option<crate::home::CollectionArt>,
    frame_to_release: Option<u64>,
}

impl PaintGpu {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        crt_atlas: &wgpu::TextureView,
        crt_sampler: &wgpu::Sampler,
    ) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            format,
            renderer: None,
            overlay_renderer: None,
            jobs: Vec::new(),
            underlay_jobs: Vec::new(),
            backdrop_jobs: Vec::new(),
            clock_jobs: Vec::new(),
            clock_blend: None,
            clock_mask_region: None,
            overlay_jobs: Vec::new(),
            modal_blur_alpha: 0.,
            modal_blur_top_y: 0.,
            model: None,
            model_bounds: egui::Rect::NOTHING,
            dragging_model: false,
            local_jobs: Vec::new(),
            uploaded_main_region: None,
            main_dirty: true,
            underlay_dirty: true,
            backdrop_dirty: true,
            tube_dirty: true,
            overlay_dirty: true,
            pixels_per_point: 1.,
            stamp: 0,
            ui_stamp: 0,
            crt_atlas: crt_atlas.clone(),
            crt_sampler: crt_sampler.clone(),
            tube_jobs: Vec::new(),
            tube_paint: None,
            tube_target: None,
            tube_painter: None,
            cover: None,
            collection_art: None,
            frame_to_release: None,
        }
    }

    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    pub fn ui_stamp(&self) -> u64 {
        self.ui_stamp
    }

    pub fn dragging_model(&self) -> bool {
        self.dragging_model
    }

    pub(super) fn set_dragging_model(&mut self, dragging: bool) {
        self.dragging_model = dragging;
    }

    fn renderer(&mut self) -> &mut EguiGpuRenderer {
        let format = self.format;
        self.renderer.get_or_insert_with(|| {
            let mut r = EguiGpuRenderer::new(&self.device, format);
            r.callback_resources
                .insert(crate::comparador::stage_gpu::TargetFormat(format));
            r
        })
    }

    pub(super) fn ensure_gestor_loaded(&mut self, wake: &winit::event_loop::EventLoopProxy<()>) {
        if self
            .renderer
            .as_ref()
            .is_some_and(|r| r.callback_resources.contains::<crate::gestor::stage::Gpu>())
        {
            return;
        }
        crate::gestor::stage::start_load(
            self.device.clone(),
            self.queue.clone(),
            self.format,
            crate::gestor::stage::shared(),
            wake.clone(),
        );
    }

    pub(super) fn release_comparador(&mut self) -> bool {
        self.renderer
            .as_mut()
            .and_then(|r| {
                r.callback_resources
                    .remove::<crate::comparador::stage_gpu::GpuResources>()
            })
            .is_some()
    }

    pub(super) fn release_gestor(&mut self) -> bool {
        let cleared = crate::gestor::stage::shared().clear();
        let removed = self
            .renderer
            .as_mut()
            .and_then(|r| r.callback_resources.remove::<crate::gestor::stage::Gpu>())
            .is_some();
        cleared || removed
    }

    pub(crate) fn shrink_idle_buffers(&mut self) {
        if self.local_jobs.is_empty() {
            self.local_jobs.shrink_to_fit();
        }
        if self.underlay_jobs.is_empty() {
            self.underlay_jobs.shrink_to_fit();
        }
        if self.backdrop_jobs.is_empty() {
            self.backdrop_jobs.shrink_to_fit();
        }
        if self.overlay_jobs.is_empty() {
            self.overlay_jobs.shrink_to_fit();
            self.overlay_renderer = None;
        }
        if self.tube_jobs.is_empty() {
            self.tube_jobs.shrink_to_fit();
        }
        if let Some(r) = self.renderer.as_mut() {
            r.shrink_idle_buffers(&self.device);
            self.main_dirty = true;
            self.underlay_dirty = true;
            self.backdrop_dirty = true;
            self.tube_dirty = true;
            self.clock_mask_region = None;
            self.uploaded_main_region = None;
        }
    }

    fn overlay_renderer(&mut self) -> &mut EguiGpuRenderer {
        self.overlay_renderer
            .get_or_insert_with(|| EguiGpuRenderer::new(&self.device, self.format))
    }

    pub fn register_collection_art(&mut self, view: &wgpu::TextureView, size: [u32; 2]) {
        if let Some(old) = self.collection_art.take() {
            self.renderer().free_texture(&old.id);
        }
        let device = self.device.clone();
        let id = self
            .renderer()
            .register_native_texture(&device, view, wgpu::FilterMode::Nearest);
        self.collection_art = Some(crate::home::CollectionArt { id, size });
    }

    pub(super) fn attach_cover(&mut self, source: Source) -> Result<()> {
        self.clear_cover();
        let [width, height] = source.size;
        let (texture, frames) = source.open(&self.device)?;
        let cached = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("cached profile cover frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: source.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = cached.create_view(&Default::default());
        let device = self.device.clone();
        let id = self
            .renderer()
            .register_native_texture(&device, &view, wgpu::FilterMode::Linear);
        self.cover = Some(CoverTexture {
            source: texture,
            cached,
            frames,
            id,
            width,
            height,
        });
        Ok(())
    }

    pub fn cover_ready(&self) -> bool {
        self.cover
            .as_ref()
            .is_some_and(|c| c.frames.has_new_frame().unwrap_or(false))
    }

    pub fn wake_for_cover(&self, wake: &FrameWake) {
        if let Some(c) = &self.cover {
            c.frames.wake_for_next(wake.handle());
        }
    }

    pub(super) fn clear_cover(&mut self) {
        if let Some(c) = self.cover.take() {
            self.renderer().free_texture(&c.id);
            self.frame_to_release = None;
        }
    }

    pub fn modal_blur(&self) -> (f32, f32) {
        (self.modal_blur_alpha, self.modal_blur_top_y)
    }

    pub fn has_underlay(&self) -> bool {
        !self.underlay_jobs.is_empty()
    }

    pub fn has_backdrop(&self) -> bool {
        !self.backdrop_jobs.is_empty()
    }

    pub(super) fn set_overlay(
        &mut self,
        overlay_jobs: Vec<egui::ClippedPrimitive>,
        textures: egui::TexturesDelta,
    ) {
        if overlay_jobs.is_empty() {
            let had = !self.overlay_jobs.is_empty() || self.overlay_renderer.is_some();
            self.overlay_jobs.clear();
            self.overlay_jobs.shrink_to_fit();
            self.overlay_renderer = None;
            self.overlay_dirty = true;
            if had {
                self.stamp = self.stamp.wrapping_add(1);
                self.ui_stamp = self.ui_stamp.wrapping_add(1);
            }
            return;
        }
        let has_textures = !textures.is_empty();
        if has_textures {
            let (device, queue) = (self.device.clone(), self.queue.clone());
            let renderer = self.overlay_renderer();
            for (id, data) in textures.set {
                renderer.update_texture(&device, &queue, id, &data);
            }
            for id in textures.free {
                renderer.free_texture(&id);
            }
        }
        let changed = !meshes_equal(&self.overlay_jobs, &overlay_jobs) || has_callbacks(&overlay_jobs);
        if has_textures || changed {
            self.overlay_dirty = self.overlay_dirty || !meshes_equal(&self.overlay_jobs, &overlay_jobs);
            self.overlay_jobs = overlay_jobs;
            self.stamp = self.stamp.wrapping_add(1);
            self.ui_stamp = self.ui_stamp.wrapping_add(1);
        }
    }

    pub fn encode_overlay(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture) {
        let jobs = std::mem::take(&mut self.overlay_jobs);
        if !jobs.is_empty() {
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [target.width(), target.height()],
                pixels_per_point: self.pixels_per_point,
            };
            let _ = self.overlay_renderer();
            let renderer = self.overlay_renderer.as_mut().unwrap();
            renderer.prepare_slot(
                &self.device,
                &self.queue,
                encoder,
                PassSlot::Overlay,
                &jobs,
                &screen,
                self.overlay_dirty,
            );
            self.overlay_dirty = false;
            let view = target.create_view(&wgpu::TextureViewDescriptor {
                format: Some(self.format),
                ..Default::default()
            });
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Ika wallpaper menu overlay"),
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
                })
                .forget_lifetime();
            renderer.render_slot(&mut pass, PassSlot::Overlay, &jobs, &screen);
            self.overlay_jobs = jobs;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn update(
        &mut self,
        jobs: Vec<egui::ClippedPrimitive>,
        underlay_jobs: Vec<egui::ClippedPrimitive>,
        backdrop_jobs: Vec<egui::ClippedPrimitive>,
        modal_blur_alpha: f32,
        modal_blur_top_y: f32,
        textures: egui::TexturesDelta,
        scale: f32,
        model: Option<egui::TextureId>,
    ) {
        use egui::epaint::Primitive::Mesh;
        let main_meshes_same = meshes_equal(&self.jobs, &jobs);
        let underlay_meshes_same = meshes_equal(&self.underlay_jobs, &underlay_jobs);
        let backdrop_meshes_same = meshes_equal(&self.backdrop_jobs, &backdrop_jobs);
        let any_callbacks =
            has_callbacks(&jobs) || has_callbacks(&underlay_jobs) || has_callbacks(&backdrop_jobs);
        let meta_changed = model != self.model
            || scale != self.pixels_per_point
            || modal_blur_alpha != self.modal_blur_alpha
            || modal_blur_top_y != self.modal_blur_top_y;
        let mesh_changed =
            meta_changed || !main_meshes_same || !underlay_meshes_same || !backdrop_meshes_same;

        if !mesh_changed && !any_callbacks && textures.is_empty() {
            return;
        }
        if mesh_changed
            || any_callbacks
            || textures.set.iter().any(|(id, _)| Some(*id) != model)
            || !textures.free.is_empty()
        {
            self.ui_stamp = self.ui_stamp.wrapping_add(1);
        }
        let (device, queue) = (self.device.clone(), self.queue.clone());
        let scale_changed = scale != self.pixels_per_point;
        if scale_changed {
            self.clock_mask_region = None;
        }
        {
            let renderer = self.renderer();
            for (id, data) in textures.set {
                renderer.update_texture(&device, &queue, id, &data);
            }
            for id in textures.free {
                renderer.free_texture(&id);
            }
            if (!underlay_meshes_same || scale_changed) && underlay_jobs.is_empty() {
                renderer.clear_slot(PassSlot::Underlay);
            }
            if (!backdrop_meshes_same || scale_changed) && backdrop_jobs.is_empty() {
                renderer.clear_slot(PassSlot::Backdrop);
            }
        }
        if !main_meshes_same || scale_changed {
            self.main_dirty = true;
            self.uploaded_main_region = None;
        }
        if !underlay_meshes_same || scale_changed {
            self.underlay_dirty = true;
        }
        if !backdrop_meshes_same || scale_changed {
            self.backdrop_dirty = true;
        }
        if mesh_changed || any_callbacks {
            if mesh_changed {
                self.model = model;
                self.model_bounds = jobs.iter().fold(egui::Rect::NOTHING, |bounds, job| {
                    if let Mesh(mesh) = &job.primitive
                        && Some(mesh.texture_id) == model
                    {
                        let clipped = mesh.calc_bounds().intersect(job.clip_rect);
                        if clipped.is_positive() {
                            return bounds.union(clipped);
                        }
                    }
                    bounds
                });
            }
            self.jobs = jobs;
            self.underlay_jobs = underlay_jobs;
            self.backdrop_jobs = backdrop_jobs;
            self.modal_blur_alpha = modal_blur_alpha;
            self.modal_blur_top_y = modal_blur_top_y;
            self.pixels_per_point = scale;
        }
        self.stamp = self.stamp.wrapping_add(1);
    }

    pub(super) fn set_tube(
        &mut self,
        paint: Option<tube::Paint>,
        jobs: Vec<egui::ClippedPrimitive>,
    ) {
        if paint.is_some() {
            self.tube_painter.get_or_insert_with(|| {
                tube::Painter::new(&self.device, self.format, &self.crt_atlas, &self.crt_sampler)
            });
        } else {
            self.tube_target = None;
            self.tube_painter = None;
            if let Some(r) = self.renderer.as_mut() {
                r.clear_slot(PassSlot::Tube);
            }
        }
        if self.tube_paint.is_some() || paint.is_some() {
            self.stamp = self.stamp.wrapping_add(1);
            self.ui_stamp = self.ui_stamp.wrapping_add(1);
        }
        self.tube_paint = paint;
        let next_jobs = if paint.is_some() { jobs } else { Vec::new() };
        if !meshes_equal(&self.tube_jobs, &next_jobs) {
            self.tube_dirty = true;
        }
        self.tube_jobs = next_jobs;
    }

    pub fn has_tube_capture(&self) -> bool {
        self.tube_paint.is_some_and(|p| p.layers.panel[2] > 0.0) && !self.tube_jobs.is_empty()
    }

    pub fn encode_tube_capture(&mut self, encoder: &mut wgpu::CommandEncoder, size: [u32; 2]) {
        if !self.has_tube_capture() {
            return;
        }
        self.renderer();
        let target_size = [size[0].max(1), size[1].max(1)];
        let needs_new = self
            .tube_target
            .as_ref()
            .is_none_or(|t| t.size != target_size);
        if needs_new {
            let device = self.device.clone();
            let painter = self.tube_painter.get_or_insert_with(|| {
                tube::Painter::new(&device, self.format, &self.crt_atlas, &self.crt_sampler)
            });
            self.tube_target = Some(painter.make_target(&device, target_size));
        }
        let jobs = std::mem::take(&mut self.tube_jobs);
        let target = self.tube_target.take().unwrap();
        let upload = self.tube_dirty;
        self.render_jobs(
            encoder,
            &target.texture,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            PassSlot::Tube,
            &jobs,
            upload,
        );
        self.tube_dirty = false;
        self.tube_target = Some(target);
        self.tube_jobs = jobs;
    }

    pub(super) fn clear(&mut self) {
        self.set_clock_blend(Vec::new());
        self.set_tube(None, Vec::new());
        self.dragging_model = false;
        self.overlay_renderer = None;
        if !self.jobs.is_empty()
            || !self.underlay_jobs.is_empty()
            || !self.backdrop_jobs.is_empty()
            || !self.overlay_jobs.is_empty()
            || self.modal_blur_alpha != 0.
        {
            self.jobs.clear();
            self.underlay_jobs.clear();
            self.backdrop_jobs.clear();
            self.overlay_jobs.clear();
            self.modal_blur_alpha = 0.;
            self.modal_blur_top_y = 0.;
            self.model = None;
            self.model_bounds = egui::Rect::NOTHING;
            self.local_jobs.clear();
            self.uploaded_main_region = None;
            self.main_dirty = true;
            self.underlay_dirty = true;
            self.backdrop_dirty = true;
            self.tube_dirty = true;
            self.overlay_dirty = true;
            self.stamp = self.stamp.wrapping_add(1);
            self.ui_stamp = self.ui_stamp.wrapping_add(1);
        }
    }

    pub fn encode(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture) {
        self.encode_region(encoder, target, [0, 0], wgpu::LoadOp::Load);
        if let (Some(paint), Some(painter)) = (self.tube_paint, self.tube_painter.as_mut()) {
            let panel = (paint.layers.panel[2] > 0.0 && !self.tube_jobs.is_empty())
                .then_some(self.tube_target.as_ref())
                .flatten();
            painter.encode(&self.device, encoder, &self.queue, target, panel, paint);
        }
    }

    pub(super) fn set_clock_blend(&mut self, jobs: Vec<egui::ClippedPrimitive>) {
        if meshes_equal(&self.clock_jobs, &jobs) {
            return;
        }
        self.clock_jobs = jobs;
        self.clock_mask_region = None;
        self.stamp = self.stamp.wrapping_add(1);
        if self.clock_jobs.is_empty() {
            self.clock_blend = None;
            if let Some(renderer) = &mut self.renderer {
                renderer.clear_slot(PassSlot::Clock);
            }
        }
    }

    pub fn has_clock_blend(&self) -> bool {
        !self.clock_jobs.is_empty()
    }

    pub fn encode_clock_blend(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture) {
        if !self.has_clock_blend() {
            return;
        }
        if !target.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            let jobs = std::mem::take(&mut self.clock_jobs);
            self.render_jobs(encoder, target, wgpu::LoadOp::Load, PassSlot::Clock, &jobs, true);
            self.clock_jobs = jobs;
            return;
        }
        let bounds = self.clock_jobs.iter().fold(egui::Rect::NOTHING, |acc, j| {
            if let egui::epaint::Primitive::Mesh(mesh) = &j.primitive {
                let rect = mesh.calc_bounds().intersect(j.clip_rect);
                if rect.is_positive() {
                    return acc.union(rect);
                }
            }
            acc
        });
        if !bounds.is_positive() {
            return;
        }
        let dpi = self.pixels_per_point;
        let low = |v: f32| (v * dpi).floor() as u32;
        let high = |v: f32| (v * dpi).ceil() as u32;
        let x0 = low(bounds.left()).min(target.width());
        let y0 = low(bounds.top()).min(target.height());
        let x1 = high(bounds.right()).min(target.width());
        let y1 = high(bounds.bottom()).min(target.height());
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        // Round the allocation up so small changes while resizing the clock
        // don't allocate textures every frame. Keep the copy inside the target.
        let width = (x1 - x0).next_multiple_of(64).min(target.width());
        let height = (y1 - y0).next_multiple_of(64).min(target.height());
        let x = x0.min(target.width() - width);
        let y = y0.min(target.height() - height);
        let region = [x, y, width, height];
        let mut blend = self.clock_blend.take().unwrap_or_else(|| ClockBlend::new(&self.device, self.format));
        let (mask, resized) = blend.mask(&self.device, self.format, wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        });
        if resized || self.clock_mask_region != Some(region) {
            let shift = -egui::vec2(x as f32, y as f32) / dpi;
            let mut jobs = self.clock_jobs.clone();
            for job in &mut jobs {
                job.clip_rect = job.clip_rect.translate(shift);
                if let egui::epaint::Primitive::Mesh(mesh) = &mut job.primitive {
                    mesh.translate(shift);
                }
            }
            self.render_jobs(encoder, mask, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                PassSlot::Clock, &jobs, true);
            self.clock_mask_region = Some(region);
        }
        blend.composite(encoder, target, [x, y]);
        self.clock_blend = Some(blend);
    }

    pub fn encode_underlay(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture) {
        let jobs = std::mem::take(&mut self.underlay_jobs);
        if !jobs.is_empty() {
            let upload = self.underlay_dirty;
            self.render_jobs(
                encoder,
                target,
                wgpu::LoadOp::Load,
                PassSlot::Underlay,
                &jobs,
                upload,
            );
            self.underlay_dirty = false;
            self.underlay_jobs = jobs;
        }
    }

    pub fn encode_backdrop(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::Texture) {
        let jobs = std::mem::take(&mut self.backdrop_jobs);
        if !jobs.is_empty() {
            let upload = self.backdrop_dirty;
            self.render_jobs(
                encoder,
                target,
                wgpu::LoadOp::Load,
                PassSlot::Backdrop,
                &jobs,
                upload,
            );
            self.backdrop_dirty = false;
            self.backdrop_jobs = jobs;
        }
    }

    pub fn model_region(&self, width: u32, height: u32) -> Option<[u32; 4]> {
        let bounds = self.model_bounds;
        if !bounds.is_positive() {
            return None;
        }
        let px = |n: f32| (n * self.pixels_per_point).round() as u32;
        let (x, y) = (px(bounds.left()), px(bounds.top()));
        let w = px(bounds.right()).min(width).saturating_sub(x);
        let h = px(bounds.bottom()).min(height).saturating_sub(y);
        (w > 0 && h > 0).then_some([x, y, w, h])
    }

    pub fn encode_region(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        origin: [u32; 2],
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        if self.jobs.is_empty() {
            return;
        }
        if let Some(c) = &self.cover
            && let Ok(Some(frame)) = c.frames.frame()
            && c.frames.is_new(frame)
        {
            encoder.copy_texture_to_texture(
                c.source.as_image_copy(),
                c.cached.as_image_copy(),
                c.cached.size(),
            );
            self.frame_to_release = Some(frame);
        }
        let region = [origin[0], origin[1], target.width(), target.height()];
        let upload = self.main_dirty || self.uploaded_main_region != Some(region);
        if origin == [0, 0] {
            let jobs = std::mem::take(&mut self.jobs);
            self.render_jobs(encoder, target, load, PassSlot::Main, &jobs, upload);
            self.jobs = jobs;
        } else {
            if upload {
                let shift = egui::vec2(-(origin[0] as f32), -(origin[1] as f32))
                    / self.pixels_per_point;
                let visible = egui::Rect::from_min_size(
                    egui::pos2(-shift.x, -shift.y),
                    egui::vec2(target.width() as f32, target.height() as f32)
                        / self.pixels_per_point,
                );
                self.local_jobs.clear();
                self.local_jobs.extend(
                    self.jobs
                        .iter()
                        .filter(|job| {
                            let clip = job.clip_rect.intersect(visible);
                            clip.is_positive()
                                && match &job.primitive {
                                    egui::epaint::Primitive::Mesh(mesh) => {
                                        mesh.calc_bounds().intersects(clip)
                                    }
                                    egui::epaint::Primitive::Callback(_) => false,
                                }
                        })
                        .cloned(),
                );
                for job in &mut self.local_jobs {
                    job.clip_rect = job.clip_rect.translate(shift);
                    if let egui::epaint::Primitive::Mesh(mesh) = &mut job.primitive {
                        mesh.translate(shift);
                    }
                }
            }
            let jobs = std::mem::take(&mut self.local_jobs);
            self.render_jobs(encoder, target, load, PassSlot::Main, &jobs, upload);
            self.local_jobs = jobs;
        }
        if upload {
            self.main_dirty = false;
            self.uploaded_main_region = Some(region);
        }
    }

    fn render_jobs(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
        load: wgpu::LoadOp<wgpu::Color>,
        slot: PassSlot,
        jobs: &[egui::ClippedPrimitive],
        upload: bool,
    ) {
        let renderer = self.renderer.as_mut().unwrap();
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [target.width(), target.height()],
            pixels_per_point: self.pixels_per_point,
        };
        renderer.prepare_slot(
            &self.device,
            &self.queue,
            encoder,
            slot,
            jobs,
            &screen,
            upload,
        );
        let view = target.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.format),
            ..Default::default()
        });
        let mut pass = encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Ika profile"),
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
            })
            .forget_lifetime();
        renderer.render_slot(&mut pass, slot, jobs, &screen);
    }

    pub fn presented(&mut self) -> Result<()> {
        if let Some(serial) = self.frame_to_release.take()
            && let Some(c) = &self.cover
        {
            c.frames.release(serial)?;
        }
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.remap_submitted();
            if let Some(g) = renderer
                .callback_resources
                .get_mut::<crate::gestor::stage::Gpu>()
            {
                g.remap_staging();
            }
            if let Some(c) = renderer
                .callback_resources
                .get_mut::<crate::comparador::stage_gpu::GpuResources>()
            {
                c.remap_staging();
            }
        }
        if let Some(overlay) = self.overlay_renderer.as_mut() {
            overlay.remap_submitted();
        }
        if let Some(tube) = self.tube_painter.as_mut() {
            tube.remap_submitted();
        }
        Ok(())
    }
}

use image::RgbaImage;
use std::time::{Duration, Instant};

// A high-polling mouse can produce hundreds of samples per second. Keep the
// preview smooth without making each input sample a new GPU submission.
const PREVIEW_FRAME: Duration = Duration::from_nanos(1_000_000_000 / 120);
const MAX_HEAD_YAW: f32 = 0.95;
const MAX_HEAD_PITCH: f32 = 0.70;
const HEAD_DISTANCE_FACTOR: f32 = 280.0;
const HEAD_EASE_RATE: f32 = 16.0;
const BODY_EASE_RATE: f32 = 9.0;
const BODY_YAW_FACTOR: f32 = 0.15;
const HEAD_EPSILON: f32 = 0.002;
const MIN_ZOOM: f32 = 0.65;
const MAX_ZOOM: f32 = 2.2;
const ZOOM_STEP: f32 = 1.12;
const ZOOM_EASE_RATE: f32 = 14.0;
const ZOOM_EPSILON: f32 = 0.001;
const PROFILE_DEFAULT_HEAD: [f32; 2] = [0.064, -0.686];
pub(super) const PREVIEW_BOX_SCALE: f32 = 4.0 / 3.0;

#[derive(Clone, Copy)]
pub(super) struct ModelParts {
    pub outer: bool,
    pub head: bool,
    pub body: bool,
    pub arms: bool,
    pub legs: bool,
}

impl Default for ModelParts {
    fn default() -> Self {
        Self {
            outer: true,
            head: true,
            body: true,
            arms: true,
            legs: true,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Pose {
    pub yaw: f32,
    pub pitch: f32,
    pub head_yaw: f32,
    pub head_pitch: f32,
    pub body_yaw: f32,
    pub zoom: f32,
    pub canvas_scale: f32,
    pub idle_time: Option<f32>,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            yaw: -0.34,
            pitch: 0.12,
            head_yaw: 0.0,
            head_pitch: 0.0,
            body_yaw: 0.0,
            zoom: 1.0,
            canvas_scale: 1.0,
            idle_time: None,
        }
    }
}

pub(super) struct Rotation {
    pub angles: [f32; 2],
    pub head_angles: [f32; 2],
    pub body_yaw: f32,
    pub zoom: f32,
    head_target: [f32; 2],
    head_pivot: Option<egui::Pos2>,
    zoom_target: f32,
    idle_time: f32,
    idle_active: bool,
    last_step: Option<Instant>,
    pointer: Option<egui::Pos2>,
    frame: Duration,
    next_frame: Option<Instant>,
    pending: Option<Instant>,
}

impl Default for Rotation {
    fn default() -> Self {
        Self {
            angles: [-0.34, 0.12],
            head_angles: [0.0, 0.0],
            body_yaw: 0.0,
            zoom: 1.0,
            head_target: [0.0, 0.0],
            head_pivot: None,
            zoom_target: 1.0,
            idle_time: 0.0,
            idle_active: false,
            last_step: None,
            pointer: None,
            frame: crate::COMPOSITOR_FRAME_INTERVAL,
            next_frame: None,
            pending: None,
        }
    }
}

impl Rotation {
    pub fn profile_default() -> Self {
        Self {
            angles: [0.28, -1.02],
            head_angles: PROFILE_DEFAULT_HEAD,
            head_target: PROFILE_DEFAULT_HEAD,
            body_yaw: PROFILE_DEFAULT_HEAD[0] * BODY_YAW_FACTOR,
            zoom: 1.38,
            zoom_target: 1.38,
            ..Self::default()
        }
    }

    pub fn saved_state(&self) -> ([f32; 2], f32) {
        (self.angles, self.zoom_target.clamp(MIN_ZOOM, MAX_ZOOM))
    }

    pub fn restore_profile_state(&mut self, angles: [f32; 2], zoom: f32) {
        self.angles = angles;
        let clamped = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.zoom = clamped;
        self.zoom_target = clamped;
        self.head_angles = PROFILE_DEFAULT_HEAD;
        self.head_target = PROFILE_DEFAULT_HEAD;
        self.body_yaw = PROFILE_DEFAULT_HEAD[0] * BODY_YAW_FACTOR;
    }

    pub fn pose(&self) -> Pose {
        Pose {
            yaw: self.angles[0],
            pitch: self.angles[1],
            head_yaw: self.head_angles[0],
            head_pitch: self.head_angles[1],
            body_yaw: self.body_yaw,
            zoom: self.zoom,
            canvas_scale: PREVIEW_BOX_SCALE,
            idle_time: self.idle_active.then_some(self.idle_time),
        }
    }

    pub fn animating(&self) -> bool {
        self.idle_active || self.dragging() || !self.head_settled() || !self.zoom_settled()
    }

    pub fn presented(&mut self, now: Instant) {
        self.next_frame = Some(now + self.frame);
    }

    pub fn dragging(&self) -> bool {
        self.pointer.is_some()
    }

    pub fn begin(&mut self, position: egui::Pos2, frame: Duration) {
        self.pointer = Some(position);
        self.frame = frame.max(PREVIEW_FRAME);
    }

    pub fn end(&mut self) {
        self.pointer = None;
    }

    pub fn cancel(&mut self) {
        self.end();
        self.head_angles = [0.0, 0.0];
        self.body_yaw = 0.0;
        self.zoom_target = self.zoom_target.clamp(MIN_ZOOM, MAX_ZOOM);
        self.zoom = self.zoom_target;
        self.head_target = [0.0, 0.0];
        self.head_pivot = None;
        self.idle_time = 0.0;
        self.idle_active = false;
        self.last_step = None;
        self.pending = None;
        self.next_frame = None;
    }

    pub fn set_idle_active(&mut self, active: bool, now: Instant) {
        self.idle_active = active;
        if active {
            self.last_step.get_or_insert(now);
            self.schedule(now);
        }
    }

    pub fn set_head_pivot(&mut self, pivot: egui::Pos2) {
        self.head_pivot = Some(pivot);
    }

    pub fn aim_head(&mut self, cursor: egui::Pos2, frame: Duration, now: Instant) {
        let Some(pivot) = self.head_pivot else {
            return;
        };
        let dx = cursor.x - pivot.x;
        let dy = cursor.y - pivot.y;
        let target = [
            dx.atan2(HEAD_DISTANCE_FACTOR)
                .clamp(-MAX_HEAD_YAW, MAX_HEAD_YAW),
            dy.atan2(HEAD_DISTANCE_FACTOR)
                .clamp(-MAX_HEAD_PITCH, MAX_HEAD_PITCH),
        ];
        self.set_head_target(target, frame, now);
    }

    pub fn reset_head_target(&mut self, frame: Duration, now: Instant) {
        self.set_head_target([0.0, 0.0], frame, now);
    }

    pub fn zoom_by(&mut self, steps: f32, frame: Duration, reduced_motion: bool, now: Instant) {
        if steps == 0.0 {
            return;
        }
        self.frame = frame.max(PREVIEW_FRAME);
        self.zoom_target = (self.zoom_target * ZOOM_STEP.powf(steps)).clamp(MIN_ZOOM, MAX_ZOOM);
        if reduced_motion {
            self.zoom = self.zoom_target;
            self.schedule(now);
        } else if !self.zoom_settled() {
            self.last_step.get_or_insert(now);
            self.schedule(now);
        }
    }

    fn set_head_target(&mut self, target: [f32; 2], frame: Duration, now: Instant) {
        self.frame = frame.max(PREVIEW_FRAME);
        self.head_target = target;
        if !self.head_settled() {
            self.last_step.get_or_insert(now);
            self.schedule(now);
        }
    }

    fn schedule(&mut self, now: Instant) {
        self.pending
            .get_or_insert_with(|| self.next_frame.map_or(now, |t| t.max(now)));
    }

    fn head_settled(&self) -> bool {
        let body_target = self.head_target[0] * BODY_YAW_FACTOR;
        (self.head_target[0] - self.head_angles[0]).abs() < HEAD_EPSILON
            && (self.head_target[1] - self.head_angles[1]).abs() < HEAD_EPSILON
            && (body_target - self.body_yaw).abs() < HEAD_EPSILON
    }

    fn zoom_settled(&self) -> bool {
        (self.zoom_target - self.zoom).abs() < ZOOM_EPSILON
    }

    pub fn move_to(&mut self, position: egui::Pos2, now: Instant) {
        if let Some(previous) = self.pointer.replace(position) {
            self.add(position - previous, now);
        }
    }

    pub fn add(&mut self, delta: egui::Vec2, now: Instant) {
        if delta == egui::Vec2::ZERO {
            return;
        }
        let angles = [
            (self.angles[0] + delta.x * 0.015).rem_euclid(std::f32::consts::TAU),
            (self.angles[1] + delta.y * 0.014).clamp(-1.45, 1.45),
        ];
        if angles != self.angles {
            self.angles = angles;
            self.schedule(now);
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.pending
    }

    pub fn take_frame(&mut self, now: Instant) -> bool {
        if self.pending.is_some_and(|t| t <= now) {
            self.pending = None;
            let next = now + self.frame;
            self.next_frame = Some(next);
            let animating = self.idle_active || !self.head_settled() || !self.zoom_settled();
            if animating {
                let dt = self
                    .last_step
                    .replace(now)
                    .map_or(0.016, |prev| {
                        now.saturating_duration_since(prev)
                            .as_secs_f32()
                            .clamp(0.001, 0.1)
                    });
                if !self.head_settled() {
                    let k_head = 1.0 - (-dt * HEAD_EASE_RATE).exp();
                    let k_body = 1.0 - (-dt * BODY_EASE_RATE).exp();
                    let body_target = self.head_target[0] * BODY_YAW_FACTOR;
                    self.head_angles[0] += (self.head_target[0] - self.head_angles[0]) * k_head;
                    self.head_angles[1] += (self.head_target[1] - self.head_angles[1]) * k_head;
                    self.body_yaw += (body_target - self.body_yaw) * k_body;
                    if (self.head_target[0] - self.head_angles[0]).abs() < HEAD_EPSILON {
                        self.head_angles[0] = self.head_target[0];
                    }
                    if (self.head_target[1] - self.head_angles[1]).abs() < HEAD_EPSILON {
                        self.head_angles[1] = self.head_target[1];
                    }
                    if (body_target - self.body_yaw).abs() < HEAD_EPSILON {
                        self.body_yaw = body_target;
                    }
                }
                if !self.zoom_settled() {
                    let k_zoom = 1.0 - (-dt * ZOOM_EASE_RATE).exp();
                    self.zoom += (self.zoom_target - self.zoom) * k_zoom;
                    if (self.zoom_target - self.zoom).abs() < ZOOM_EPSILON {
                        self.zoom = self.zoom_target;
                    }
                }
                if self.idle_active {
                    self.idle_time = (self.idle_time + dt).rem_euclid(10_000.0);
                }
                if self.idle_active || !self.head_settled() || !self.zoom_settled() {
                    self.pending = Some(next);
                } else {
                    self.last_step = None;
                }
            }
            true
        } else {
            false
        }
    }
}

pub(super) struct PreviewTexture {
    handle: egui::TextureHandle,
    bounds: Option<[usize; 4]>,
}

impl PreviewTexture {
    pub fn new(ctx: &egui::Context, frame: egui::ColorImage) -> Self {
        let bounds = content_bounds(&frame);
        let handle = ctx.load_texture("minecraft-skin", frame, egui::TextureOptions::LINEAR);
        Self { handle, bounds }
    }

    pub fn id(&self) -> egui::TextureId {
        self.handle.id()
    }

    pub fn update(&mut self, frame: egui::ColorImage) {
        let bounds = content_bounds(&frame);
        let dirty = match (self.bounds, bounds) {
            (Some([l, t, r, b]), Some([x, y, end_x, end_y])) => {
                Some([l.min(x), t.min(y), r.max(end_x), b.max(end_y)])
            }
            (previous, next) => previous.or(next),
        };
        if let Some([x, y, end_x, end_y]) = dirty {
            // Include the old pose so transparent pixels erase its silhouette.
            // The camera canvas and texture handle keep their original size.
            let patch = frame.region_by_pixels([x, y], [end_x - x, end_y - y]);
            self.handle.set_partial([x, y], patch, egui::TextureOptions::LINEAR);
        }
        self.bounds = bounds;
    }
}

fn content_bounds(frame: &egui::ColorImage) -> Option<[usize; 4]> {
    let [width, height] = frame.size;
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (y, row) in frame.pixels.chunks_exact(width).enumerate() {
        if let Some(x) = row.iter().position(|p| p.a() != 0) {
            let end = row[x..].iter().rposition(|p| p.a() != 0).unwrap() + x + 1;
            left = left.min(x);
            top = top.min(y);
            right = right.max(end);
            bottom = y + 1;
        }
    }
    (right > left && bottom > top).then_some([left, top, right, bottom])
}

type Vec3 = [f32; 3];
struct Cuboid {
    x: f32,
    y: f32,
    z: f32,
    w: u32,
    h: u32,
    d: u32,
    u: u32,
    v: u32,
    grow: f32,
    mirror: bool,
    transparent: bool,
}

pub(super) fn head(skin: &RgbaImage) -> RgbaImage {
    let s = skin.width() / 64;
    let side = 8 * s;
    // WebView2 ignored a completely opaque hat face, which older skins
    // often filled with a solid placeholder over the real head.
    let use_hat = (0..side).any(|y| {
        (0..side).any(|x| skin.get_pixel(40 * s + x, 8 * s + y).0[3] < 255)
    });
    let mut out = RgbaImage::new(side, side);
    for (x, y, p) in out.enumerate_pixels_mut() {
        let base = skin.get_pixel(8 * s + x, 8 * s + y).0;
        let hat = skin.get_pixel(40 * s + x, 8 * s + y).0;
        let a = if use_hat { u16::from(hat[3]) } else { 0 };
        let mix = |i| ((u16::from(hat[i]) * a + u16::from(base[i]) * (255 - a) + 127) / 255) as u8;
        *p = image::Rgba([mix(0), mix(1), mix(2), 255]);
    }
    out
}

/// Skin template for the upload slot: clear faces with a one-pixel outline,
/// using the same UV layout as the WebView2 mannequin.
pub(super) fn mannequin() -> RgbaImage {
    let mut skin = RgbaImage::new(64, 64);
    for (u, v, w, h, d) in [
        (0, 0, 8, 8, 8),
        (16, 16, 8, 12, 4),
        (40, 16, 4, 12, 4),
        (32, 48, 4, 12, 4),
        (0, 16, 4, 12, 4),
        (16, 48, 4, 12, 4),
    ] {
        for (x, y, width, height) in [
            (u + d, v, w, d),
            (u + w + d, v, w, d),
            (u, v + d, d, h),
            (u + d, v + d, w, h),
            (u + d + w, v + d, d, h),
            (u + 2 * d + w, v + d, w, h),
        ] {
            for j in 0..height {
                for i in 0..width {
                    let edge = i == 0 || i == width - 1 || j == 0 || j == height - 1;
                    skin.put_pixel(
                        x + i,
                        y + j,
                        image::Rgba([255, 255, 255, if edge { 255 } else { 10 }]),
                    );
                }
            }
        }
    }
    skin
}

const SUPERSAMPLE: usize = 4;

#[derive(Default)]
pub(super) struct Scratch {
    pixels: Vec<egui::Color32>,
    depth: Vec<f32>,
    dim: usize,
    last_bounds: Option<[usize; 4]>,
}

#[cfg(test)]
pub(super) fn render(skin: &RgbaImage, slim: bool, pose: Pose, dim: u32) -> egui::ColorImage {
    render_with_scratch(
        skin,
        slim,
        pose,
        dim,
        false,
        None,
        ModelParts::default(),
        &mut Scratch::default(),
    )
}

fn rotate_arm(v: Vec3, pivot_x: f32, outward_sign: f32, sx: f32, cx: f32, sz: f32, cz: f32) -> Vec3 {
    let xr = v[0] - pivot_x;
    let yr = v[1] + 6.;
    let zr = v[2];
    let yp = yr * cx + zr * sx;
    let zp = -yr * sx + zr * cx;
    let sz_signed = sz * outward_sign;
    let xa = xr * cz + yp * sz_signed;
    let ya = -xr * sz_signed + yp * cz;
    [xa + pivot_x, ya - 6., zp]
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_with_scratch(
    skin: &RgbaImage,
    slim: bool,
    pose: Pose,
    dim: u32,
    transparent_base: bool,
    cape: Option<&RgbaImage>,
    parts_mask: ModelParts,
    scratch: &mut Scratch,
) -> egui::ColorImage {
    let legacy = skin.height() == skin.width() / 2;
    let aw = if slim && !legacy { 3 } else { 4 };
    let parts = [
        (-4., -16., -4., 8, 8, 8, 0, 0, 32, 0, 0.48, false),
        (-4., -8., -2., 8, 12, 4, 16, 16, 16, 32, 0.24, false),
        (
            -4. - aw as f32,
            -8.,
            -2.,
            aw,
            12,
            4,
            40,
            16,
            40,
            32,
            0.24,
            false,
        ),
        (
            4.,
            -8.,
            -2.,
            aw,
            12,
            4,
            if legacy { 40 } else { 32 },
            if legacy { 16 } else { 48 },
            48,
            48,
            0.24,
            legacy,
        ),
        (-4., 4., -2., 4, 12, 4, 0, 16, 0, 32, 0.24, false),
        (
            0.,
            4.,
            -2.,
            4,
            12,
            4,
            if legacy { 0 } else { 16 },
            if legacy { 16 } else { 48 },
            0,
            48,
            0.24,
            legacy,
        ),
    ];
    let n = dim as usize;
    let hi = n * SUPERSAMPLE;
    let hi_len = hi * hi;
    let same_dim = scratch.dim == hi && scratch.pixels.len() == hi_len && scratch.depth.len() == hi_len;
    if !same_dim {
        scratch.pixels.resize(hi_len, egui::Color32::TRANSPARENT);
        scratch.pixels.fill(egui::Color32::TRANSPARENT);
        scratch.depth.resize(hi_len, f32::NEG_INFINITY);
        scratch.depth.fill(f32::NEG_INFINITY);
        scratch.dim = hi;
    } else if let Some([bx0, by0, bx1, by1]) = scratch.last_bounds {
        for y in by0..by1 {
            let row = y * hi;
            scratch.pixels[row + bx0..row + bx1].fill(egui::Color32::TRANSPARENT);
            scratch.depth[row + bx0..row + bx1].fill(f32::NEG_INFINITY);
        }
    }
    let (sy, cy) = pose.yaw.sin_cos();
    let (sp, cp) = pose.pitch.sin_cos();
    let (shy, chy) = pose.head_yaw.sin_cos();
    let (shp, chp) = pose.head_pitch.sin_cos();
    let (sby, cby) = pose.body_yaw.sin_cos();
    let (arm_pitch, arm_out) = pose.idle_time.map_or((0.0, 0.0), |t| {
        ((t * 1.34).sin() * 0.05, (t * 1.8).cos() * 0.05 + 0.05)
    });
    let (sax, cax) = arm_pitch.sin_cos();
    let (saz, caz) = arm_out.sin_cos();
    let hi_f = hi as f32;
    let canvas_scale = pose.canvas_scale.max(1.0);
    let project = |[x, y, z]: Vec3| {
        let (x, z) = (x * cy + z * sy, z * cy - x * sy);
        let (y, z) = (y * cp - z * sp, y * sp + z * cp);
        let f = (hi_f * pose.zoom) / ((38. - z * 0.14) * canvas_scale);
        [hi_f / 2. + x * f, hi_f / 2. + y * f, z]
    };
    let project_part = |part_index: usize, [x, y, z]: Vec3| {
        let posed = match part_index {
            0 => {
                // Pivot head at the neck base (0, -8, 0), pitching locally before turning horizontally.
                let y_rel = y + 8.;
                let yp = y_rel * chp + z * shp;
                let zp = -y_rel * shp + z * chp;
                let xh = x * chy + zp * shy;
                let zh = zp * chy - x * shy;
                [xh, yp - 8., zh]
            }
            1 => [x * cby + z * sby, y, z * cby - x * sby],
            2 => rotate_arm([x, y, z], -4., -1., -sax, cax, saz, caz),
            3 => rotate_arm([x, y, z], 4., 1., sax, cax, saz, caz),
            _ => [x, y, z],
        };
        project(posed)
    };
    let mut dirty = [hi, hi, 0, 0];
    let mut order = [0_usize, 1, 2, 3, 4, 5];
    if transparent_base {
        // Paint farthest translucent boxes first so nearer glassy faces blend over farther edges.
        let depth_of = |i: usize| {
            let (x, y, z, w, h, d, ..) = parts[i];
            project_part(i, [x + w as f32 * 0.5, y + h as f32 * 0.5, z + d as f32 * 0.5])[2]
        };
        order.sort_by(|&a, &b| depth_of(a).total_cmp(&depth_of(b)));
    }
    for i in order {
        let visible = match i {
            0 => parts_mask.head,
            1 => parts_mask.body,
            2 | 3 => parts_mask.arms,
            _ => parts_mask.legs,
        };
        if !visible {
            continue;
        }
        let (x, y, z, w, h, d, u, v, ou, ov, grow, mirror) = parts[i];
        let part_proj = |v: Vec3| project_part(i, v);
        cuboid(
            Cuboid {
                x,
                y,
                z,
                w,
                h,
                d,
                u,
                v,
                grow: 0.,
                mirror,
                transparent: transparent_base,
            },
            skin,
            &part_proj,
            &mut scratch.pixels,
            &mut scratch.depth,
            hi,
            &mut dirty,
        );
        if parts_mask.outer && !transparent_base && (!legacy || i == 0) {
            cuboid(
                Cuboid {
                    x,
                    y,
                    z,
                    w,
                    h,
                    d,
                    u: ou,
                    v: ov,
                    grow,
                    mirror: false,
                    transparent: true,
                },
                skin,
                &part_proj,
                &mut scratch.pixels,
                &mut scratch.depth,
                hi,
                &mut dirty,
            );
        }
    }
    if !transparent_base
        && let Some(cape_img) = cape
        && cape_img.width() >= 64
        && cape_img.height() >= 32
    {
        let tilt = 0.19 + pose.idle_time.map_or(0.0, |t| (t * 1.5).sin() * 0.035);
        let (st, ct) = tilt.sin_cos();
        let cape_proj = |[x, y, z]: Vec3| {
            // Pivot at top of upper back (0, -8, -2), rotated 180 deg around Y so outer UV faces away.
            let xw = -x;
            let yw = -8.0 + y * ct - z * st;
            let zw = -2.0 - (y * st + z * ct);
            project([xw * cby + zw * sby, yw, zw * cby - xw * sby])
        };
        cuboid(
            Cuboid {
                x: -5.0,
                y: 0.0,
                z: 0.0,
                w: 10,
                h: 16,
                d: 1,
                u: 0,
                v: 0,
                grow: 0.0,
                mirror: false,
                transparent: false,
            },
            cape_img,
            &cape_proj,
            &mut scratch.pixels,
            &mut scratch.depth,
            hi,
            &mut dirty,
        );
    }
    let mut out = vec![egui::Color32::TRANSPARENT; n * n];
    if dirty[0] < dirty[2] && dirty[1] < dirty[3] {
        let bx0 = (dirty[0] / SUPERSAMPLE) * SUPERSAMPLE;
        let by0 = (dirty[1] / SUPERSAMPLE) * SUPERSAMPLE;
        let bx1 = (dirty[2].div_ceil(SUPERSAMPLE) * SUPERSAMPLE).min(hi);
        let by1 = (dirty[3].div_ceil(SUPERSAMPLE) * SUPERSAMPLE).min(hi);
        scratch.last_bounds = Some([bx0, by0, bx1, by1]);
        let ox0 = bx0 / SUPERSAMPLE;
        let oy0 = by0 / SUPERSAMPLE;
        let ox1 = bx1 / SUPERSAMPLE;
        let oy1 = by1 / SUPERSAMPLE;
        let hi_px = &scratch.pixels[..hi_len];
        for y in oy0..oy1 {
            let sy0 = y * SUPERSAMPLE;
            let row_out = &mut out[y * n..(y + 1) * n];
            for x in ox0..ox1 {
                let sx0 = x * SUPERSAMPLE;
                let (mut r, mut g, mut b, mut a) = (0_u32, 0_u32, 0_u32, 0_u32);
                for dy in 0..SUPERSAMPLE {
                    let row = &hi_px[(sy0 + dy) * hi + sx0..(sy0 + dy) * hi + sx0 + SUPERSAMPLE];
                    for &c in row {
                        r += u32::from(c.r());
                        g += u32::from(c.g());
                        b += u32::from(c.b());
                        a += u32::from(c.a());
                    }
                }
                if a != 0 {
                    // Both inputs and outputs are premultiplied RGBA, so box-averaging preserves crisp edges.
                    row_out[x] = egui::Color32::from_rgba_premultiplied(
                        ((r + 8) >> 4) as u8,
                        ((g + 8) >> 4) as u8,
                        ((b + 8) >> 4) as u8,
                        ((a + 8) >> 4) as u8,
                    );
                }
            }
        }
    } else {
        scratch.last_bounds = None;
    }
    egui::ColorImage::new([n, n], out)
}
fn cuboid(
    c: Cuboid,
    skin: &RgbaImage,
    proj: &impl Fn(Vec3) -> Vec3,
    pixels: &mut [egui::Color32],
    depth: &mut [f32],
    n: usize,
    dirty: &mut [usize; 4],
) {
    let Cuboid {
        x,
        y,
        z,
        w,
        h,
        d,
        u,
        v,
        grow,
        mirror,
        transparent,
    } = c;
    let (x0, x1, y0, y1, z0, z1) = (
        x - grow,
        x + w as f32 + grow,
        y - grow,
        y + h as f32 + grow,
        z - grow,
        z + d as f32 + grow,
    );
    // Quads are wound clockwise as seen from outside, starting at the UV's top left.
    let faces = [
        (
            [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
            [u + d, v + d, w, h],
            1.00,
        ),
        (
            [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
            [u + d + w, v + d, d, h],
            0.79,
        ),
        (
            [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
            [u + 2 * d + w, v + d, w, h],
            0.84,
        ),
        (
            [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
            [u, v + d, d, h],
            0.91,
        ),
        (
            [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
            [u + d, v, w, d],
            1.00,
        ),
        (
            [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
            [u + d + w, v, w, d],
            0.71,
        ),
    ];
    let edge =
        |a: Vec3, b: Vec3, p: Vec3| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let uv = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
    let skin_w = skin.width();
    let skin_raw = skin.as_raw();
    let scale = skin_w / 64;
    for (i, (vertices, tex, shade)) in faces.iter().enumerate() {
        let [u, v, w, h] = if mirror {
            faces[match i {
                1 => 3,
                3 => 1,
                i => i,
            }]
            .1
        } else {
            *tex
        };
        let uw = u * scale;
        let vh = v * scale;
        let sw_max = w * scale - 1;
        let sh_max = h * scale - 1;
        let sw_f = (w * scale) as f32;
        let sh_f = (h * scale) as f32;
        let p = vertices.map(proj);
        for [a, b, c] in [[0, 1, 2], [0, 2, 3]] {
            let (pa, pb, pc) = (p[a], p[b], p[c]);
            let area = edge(pa, pb, pc);
            if area <= 0.0001 {
                continue;
            }
            let y0 = pa[1].min(pb[1]).min(pc[1]).floor().max(0.) as usize;
            let y1 = (pa[1].max(pb[1]).max(pc[1]).ceil().max(0.) as usize).min(n);
            let x0 = pa[0].min(pb[0]).min(pc[0]).floor().max(0.) as usize;
            let x1 = (pa[0].max(pb[0]).max(pc[0]).ceil().max(0.) as usize).min(n);
            if y0 >= y1 || x0 >= x1 {
                continue;
            }
            dirty[0] = dirty[0].min(x0);
            dirty[1] = dirty[1].min(y0);
            dirty[2] = dirty[2].max(x1);
            dirty[3] = dirty[3].max(y1);
            let inv_area = 1.0 / area;
            let sample0 = [x0 as f32 + 0.5, y0 as f32 + 0.5, 0.];
            let mut wa_row = edge(pb, pc, sample0) * inv_area;
            let mut wb_row = edge(pc, pa, sample0) * inv_area;
            let mut wc_row = edge(pa, pb, sample0) * inv_area;
            let (dwa_dx, dwa_dy) = ((pb[1] - pc[1]) * inv_area, (pc[0] - pb[0]) * inv_area);
            let (dwb_dx, dwb_dy) = ((pc[1] - pa[1]) * inv_area, (pa[0] - pc[0]) * inv_area);
            let (dwc_dx, dwc_dy) = ((pa[1] - pb[1]) * inv_area, (pb[0] - pa[0]) * inv_area);
            let (ua, va) = (uv[a][0], uv[a][1]);
            let (ub, vb) = (uv[b][0], uv[b][1]);
            let (uc, vc) = (uv[c][0], uv[c][1]);
            for y in y0..y1 {
                let (mut wa, mut wb, mut wc) = (wa_row, wb_row, wc_row);
                let row_off = y * n;
                for x in x0..x1 {
                    if wa >= 0. && wb >= 0. && wc >= 0. {
                        let z = pa[2] * wa + pb[2] * wb + pc[2] * wc;
                        let idx = row_off + x;
                        if z >= depth[idx] {
                            let mut tx = ua * wa + ub * wb + uc * wc;
                            let ty = va * wa + vb * wb + vc * wc;
                            if mirror {
                                tx = 1. - tx;
                            }
                            let px = uw + ((tx * sw_f) as u32).min(sw_max);
                            let py = vh + ((ty * sh_f) as u32).min(sh_max);
                            let s_off = ((py * skin_w + px) as usize) * 4;
                            let r = skin_raw[s_off];
                            let g = skin_raw[s_off + 1];
                            let b = skin_raw[s_off + 2];
                            let alpha = if transparent { skin_raw[s_off + 3] } else { 255 };
                            if alpha != 0 {
                                let rgb = [r, g, b].map(|v| (v as f32 * shade) as u8);
                                if alpha == 255 {
                                    pixels[idx] = egui::Color32::from_rgba_premultiplied(
                                        rgb[0], rgb[1], rgb[2], 255,
                                    );
                                } else {
                                    let dst = pixels[idx];
                                    let m = |s, d| {
                                        ((u16::from(s) * u16::from(alpha)
                                            + u16::from(d) * u16::from(255 - alpha))
                                            / 255) as u8
                                    };
                                    pixels[idx] = egui::Color32::from_rgba_premultiplied(
                                        m(rgb[0], dst.r()),
                                        m(rgb[1], dst.g()),
                                        m(rgb[2], dst.b()),
                                        alpha.saturating_add(m(0, dst.a())),
                                    );
                                }
                                depth[idx] = z;
                            }
                        }
                    }
                    wa += dwa_dx;
                    wb += dwb_dx;
                    wc += dwc_dx;
                }
                wa_row += dwa_dy;
                wb_row += dwb_dy;
                wc_row += dwc_dy;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn head_preserves_front_texels_and_composites_transparent_hat() {
        use image::{Rgba, RgbaImage};

        let mut skin = RgbaImage::new(64, 32);
        for y in 0..8 {
            for x in 0..8 {
                skin.put_pixel(8 + x, 8 + y, Rgba([x as u8, y as u8, 128, 255]));
                skin.put_pixel(40 + x, 8 + y, Rgba([204, 112, 0, 255]));
            }
        }
        let front = super::head(&skin);
        assert_eq!(front.dimensions(), (8, 8));
        assert_eq!(front[(7, 1)], Rgba([7, 1, 128, 255]));

        skin.put_pixel(47, 9, Rgba([204, 112, 0, 128]));
        skin.put_pixel(41, 12, Rgba([0; 4]));
        let with_hat = super::head(&skin);
        assert_eq!(with_hat[(7, 1)], Rgba([106, 57, 64, 255]));
        assert_eq!(with_hat[(1, 4)], front[(1, 4)]);
        assert_eq!(with_hat[(3, 6)], Rgba([204, 112, 0, 255]));
    }

    #[test]
    fn rapid_drag_samples_keep_the_full_motion_and_one_frame_deadline() {
        use egui::pos2;
        use std::time::{Duration, Instant};

        let mut rotation = super::Rotation::default();
        let now = Instant::now();
        let interval = super::PREVIEW_FRAME;
        rotation.begin(pos2(0., 0.), Duration::from_millis(4));
        rotation.move_to(pos2(10., 0.), now);
        assert!(rotation.take_frame(now));

        let first = now + Duration::from_millis(1);
        rotation.move_to(pos2(30., 200.), first);
        rotation.move_to(pos2(70., 170.), first + Duration::from_millis(1));
        assert!(!rotation.take_frame(first));
        rotation.end();
        assert_eq!(rotation.deadline(), Some(now + interval));
        assert!(rotation.take_frame(now + interval));
        assert!((rotation.angles[0] - 0.71).abs() < 1e-5);
        assert!((rotation.angles[1] - 1.03).abs() < 1e-5);
        assert_eq!(rotation.deadline(), None);
    }

    #[test]
    fn changing_pose_clears_old_pixels_without_replacing_the_texture() {
        use egui::{Color32, ColorImage, Context, ImageData};

        let ctx = Context::default();
        let mut first = ColorImage::filled([8, 8], Color32::TRANSPARENT);
        first[(1, 2)] = Color32::WHITE;
        let mut texture = super::PreviewTexture::new(&ctx, first);
        let id = texture.id();
        let _ = ctx.tex_manager().write().take_delta();

        let mut next = ColorImage::filled([8, 8], Color32::TRANSPARENT);
        next[(6, 4)] = Color32::WHITE;
        texture.update(next);
        let delta = ctx.tex_manager().write().take_delta();
        assert_eq!(delta.set.len(), 1);
        let (updated, patch) = &delta.set[0];
        assert_eq!(*updated, id);
        assert_eq!(patch.pos, Some([1, 2]));
        let ImageData::Color(image) = &patch.image;
        assert_eq!(image.size, [6, 3]);
        assert_eq!(image[(0, 0)], Color32::TRANSPARENT);
        assert_eq!(image[(5, 2)], Color32::WHITE);
    }

    #[test]
    fn rotating_changes_visible_skin_faces() {
        let skin = super::super::storage::rgba(include_bytes!("steve.png"), 1024).unwrap();
        let front = super::render(
            &skin,
            false,
            super::Pose {
                yaw: 0.,
                pitch: 0.,
                ..Default::default()
            },
            180,
        );
        let back = super::render(
            &skin,
            false,
            super::Pose {
                yaw: 3.14,
                pitch: 0.,
                ..Default::default()
            },
            180,
        );
        let angled = super::render(
            &skin,
            false,
            super::Pose {
                yaw: -0.34,
                pitch: 0.12,
                head_yaw: 0.85,
                head_pitch: -0.45,
                body_yaw: 0.12,
                zoom: 1.0,
                canvas_scale: 1.0,
                idle_time: Some(0.5),
            },
            180,
        );
        let zoomed = super::render(
            &skin,
            false,
            super::Pose {
                yaw: 0.,
                pitch: 0.,
                zoom: 1.6,
                ..Default::default()
            },
            180,
        );
        assert_ne!(front.pixels, back.pixels);
        assert_ne!(front.pixels, angled.pixels);
        assert_ne!(front.pixels, zoomed.pixels);
        assert!(front.pixels.iter().filter(|p| p.a() == 255).count() > 3000);
        assert!(
            angled
                .pixels
                .iter()
                .filter(|p| (1..=254).contains(&p.a()))
                .count()
                > 100
        );
    }

    #[test]
    fn head_tracking_and_zoom_ease_smoothly_and_arms_breathe() {
        use egui::pos2;
        use std::time::{Duration, Instant};

        let mut rotation = super::Rotation::default();
        let now = Instant::now();
        rotation.set_head_pivot(pos2(200., 100.));
        rotation.aim_head(pos2(480., 380.), Duration::from_millis(16), now);
        rotation.zoom_by(2.0, Duration::from_millis(16), false, now);
        assert!(rotation.deadline().is_some());
        let first_step = now + Duration::from_millis(16);
        assert!(rotation.take_frame(first_step));
        assert!(rotation.head_angles[0] > 0.);
        assert!(rotation.head_angles[1] > 0.);
        assert!(rotation.body_yaw > 0.);
        assert!(rotation.zoom > 1.0);

        let mut t = first_step;
        for _ in 0..80 {
            if let Some(d) = rotation.deadline() {
                t = d;
                rotation.take_frame(t);
            } else {
                break;
            }
        }
        assert_eq!(rotation.deadline(), None);
        assert!((rotation.head_angles[0] - std::f32::consts::FRAC_PI_4).abs() < 0.01);
        assert!((rotation.head_angles[1] - 0.70).abs() < 0.01);
        assert!((rotation.zoom - 1.12_f32.powi(2)).abs() < 0.01);

        rotation.set_idle_active(true, t);
        let d = rotation.deadline().unwrap();
        assert!(rotation.take_frame(d));
        assert!(rotation.pose().idle_time.is_some_and(|s| s > 0.0));
        assert!(rotation.deadline().is_some());

        rotation.reset_head_target(Duration::from_millis(16), d);
        assert!(rotation.deadline().is_some());

        let mut profile_rot = super::Rotation::profile_default();
        assert!((profile_rot.angles[0] - 0.28).abs() < 1e-5);
        assert!((profile_rot.angles[1] + 1.02).abs() < 1e-5);
        assert!((profile_rot.head_angles[0] - 0.064).abs() < 1e-5);
        assert!((profile_rot.head_angles[1] + 0.686).abs() < 1e-5);
        assert!((profile_rot.zoom - 1.38).abs() < 1e-5);
        profile_rot.zoom_by(2.0, Duration::from_millis(16), false, d);
        profile_rot.cancel();
        let expected_zoom = 1.38 * 1.12_f32.powi(2);
        assert!((profile_rot.zoom - expected_zoom).abs() < 1e-4);
    }

    #[test]
    fn mannequin_renders_transparent_glass_with_crisp_borders() {
        let skin = super::mannequin();
        let frame = super::render_with_scratch(
            &skin,
            false,
            super::Pose::default(),
            180,
            true,
            None,
            super::ModelParts::default(),
            &mut super::Scratch::default(),
        );
        let solid = super::render(&skin, false, super::Pose::default(), 180);
        let glass = frame.pixels.iter().filter(|p| (1..=40).contains(&p.a())).count();
        let borders = frame.pixels.iter().filter(|p| p.a() >= 200).count();
        let solid_glass = solid.pixels.iter().filter(|p| (1..=40).contains(&p.a())).count();
        assert!(glass > 1000, "expected glassy interior pixels, got {glass}");
        assert!(borders > 200, "expected crisp wireframe borders, got {borders}");
        assert!(solid_glass < 100, "opaque base mode ignores interior alpha, got {solid_glass}");
    }

    #[test]
    fn cape_renders_on_back_of_model() {
        let skin = super::super::storage::rgba(include_bytes!("steve.png"), 1024).unwrap();
        let mut cape = image::RgbaImage::new(64, 32);
        for y in 1..17 {
            for x in 1..11 {
                cape.put_pixel(x, y, image::Rgba([0, 255, 200, 255]));
            }
        }
        let pose = super::Pose {
            yaw: std::f32::consts::PI,
            pitch: 0.0,
            ..Default::default()
        };
        let without = super::render(&skin, false, pose, 180);
        let with = super::render_with_scratch(
            &skin,
            false,
            pose,
            180,
            false,
            Some(&cape),
            super::ModelParts::default(),
            &mut super::Scratch::default(),
        );
        let cyan_without = without.pixels.iter().filter(|p| p.g() > 220 && p.r() < 30).count();
        let cyan_with = with.pixels.iter().filter(|p| p.g() > 220 && p.r() < 30).count();
        assert!(cyan_with > cyan_without + 200, "expected visible cape on back: {cyan_without} -> {cyan_with}");
    }
}

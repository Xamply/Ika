//! Native WGPU renderer for the Comparador header stage (1633x261 coordinate space).
//! Renders Base (halos + orb glass + swirl), BordersGL (sampled animated neon borders),
//! and OrbLight (animated plasma orb + streams) via egui_wgpu::CallbackTrait.

use super::border_profiles;
use crate::theme::{self, ActiveTheme};
use bytemuck::{Pod, Zeroable};
use std::f32::consts::PI;

pub const STAGE_W: f32 = 1633.0;
pub const STAGE_H: f32 = 261.0;

pub const ORB_LIGHT_BYTES: &[u8] = include_bytes!("assets/orb-light.png");
pub const CUBE_BYTES: &[u8] = include_bytes!("assets/cube.png");

/// Exact rounded slanted polygons from comparador-keo.js SHAPES.
pub const CARD1_PTS: [[f32; 2]; 4] = [[50.5, 31.5], [520.0, 31.5], [546.0, 126.5], [24.5, 126.5]];
pub const CARD1_R: [f32; 4] = [14.0, 14.0, 18.0, 18.0];
pub const CARD2_PTS: [[f32; 2]; 4] = [[1113.0, 31.5], [1582.5, 31.5], [1608.5, 126.5], [1087.0, 126.5]];
pub const CARD2_R: [f32; 4] = [14.0, 14.0, 18.0, 18.0];
pub const THUMB1_PTS: [[f32; 2]; 4] = [[62.0, 43.0], [149.0, 43.0], [141.0, 115.0], [46.0, 115.0]];
pub const THUMB2_PTS: [[f32; 2]; 4] = [[1124.5, 43.0], [1211.5, 43.0], [1203.5, 115.0], [1108.5, 115.0]];
pub const THUMB_R: [f32; 4] = [6.0, 6.0, 6.0, 6.0];
pub const COUNT1_PTS: [[f32; 2]; 4] = [[444.0, 56.0], [510.0, 56.0], [521.0, 107.0], [444.0, 107.0]];
pub const COUNT2_PTS: [[f32; 2]; 4] = [[1506.5, 56.0], [1572.5, 56.0], [1583.5, 107.0], [1506.5, 107.0]];
pub const COUNT_R: [f32; 4] = [8.0, 8.0, 8.0, 8.0];
pub const PANEL1_PTS: [[f32; 2]; 4] = [[301.0, 180.5], [734.0, 180.5], [797.0, 243.5], [258.0, 243.5]];
pub const PANEL1_R: [f32; 4] = [7.0, 8.0, 11.0, 12.0];
pub const PANEL2_PTS: [[f32; 2]; 4] = [[899.0, 180.5], [1332.0, 180.5], [1375.0, 243.5], [836.0, 243.5]];
pub const PANEL2_R: [f32; 4] = [8.0, 7.0, 12.0, 11.0];

/// Offsets a clockwise polygon outward by `d` (y down).
pub fn offset_poly(pts: &[[f32; 2]; 4], d: f32) -> [[f32; 2]; 4] {
    let mut lines = [[[0.0_f32; 2]; 2]; 4];
    for i in 0..4 {
        let a = pts[i];
        let b = pts[(i + 1) % 4];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let l = dx.hypot(dy).max(1e-5);
        let nx = dy / l;
        let ny = -dx / l;
        lines[i] = [[a[0] + nx * d, a[1] + ny * d], [b[0] + nx * d, b[1] + ny * d]];
    }
    let mut out = [[0.0_f32; 2]; 4];
    for i in 0..4 {
        let [p, q] = lines[(i + 3) % 4];
        let [s, u] = lines[i];
        let d1 = [q[0] - p[0], q[1] - p[1]];
        let d2 = [u[0] - s[0], u[1] - s[1]];
        let den = d1[0] * d2[1] - d1[1] * d2[0];
        let t = if den.abs() > 1e-6 {
            ((s[0] - p[0]) * d2[1] - (s[1] - p[1]) * d2[0]) / den
        } else {
            0.0
        };
        out[i] = [p[0] + d1[0] * t, p[1] + d1[1] * t];
    }
    out
}

/// Samples a rounded polygon (quadratic Bézier corners) into a closed polyline.
pub fn sample_round_poly(pts: &[[f32; 2]; 4], rr: &[f32; 4], corner_steps: usize) -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(4 * (corner_steps + 2));
    for i in 0..4 {
        let p0 = pts[(i + 3) % 4];
        let p1 = pts[i];
        let p2 = pts[(i + 1) % 4];
        let v1 = [p0[0] - p1[0], p0[1] - p1[1]];
        let v2 = [p2[0] - p1[0], p2[1] - p1[1]];
        let l1 = v1[0].hypot(v1[1]).max(1e-5);
        let l2 = v2[0].hypot(v2[1]).max(1e-5);
        let k = rr[i].min(l1 * 0.5).min(l2 * 0.5);
        let a = [p1[0] + v1[0] / l1 * k, p1[1] + v1[1] / l1 * k];
        let b = [p1[0] + v2[0] / l2 * k, p1[1] + v2[1] / l2 * k];
        for s in 0..=corner_steps {
            let t = s as f32 / corner_steps as f32;
            let mt = 1.0 - t;
            let x = mt * mt * a[0] + 2.0 * mt * t * p1[0] + t * t * b[0];
            let y = mt * mt * a[1] + 2.0 * mt * t * p1[1] + t * t * b[1];
            out.push([x, y]);
        }
    }
    out
}

/// Resamples a closed polyline uniformly by arc length into `count` points.
fn resample_closed_by_arclen(poly: &[[f32; 2]], count: usize) -> (Vec<[f32; 2]>, f32) {
    let n = poly.len();
    let mut cum = Vec::with_capacity(n + 1);
    cum.push(0.0_f32);
    let mut total = 0.0_f32;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        total += (b[0] - a[0]).hypot(b[1] - a[1]);
        cum.push(total);
    }
    let mut out = Vec::with_capacity(count);
    let mut seg = 0usize;
    for i in 0..count {
        let target = (i as f32 / count as f32) * total;
        while seg + 1 < n && cum[seg + 1] < target {
            seg += 1;
        }
        let s0 = cum[seg];
        let s1 = cum[seg + 1];
        let f = if s1 > s0 + 1e-6 {
            ((target - s0) / (s1 - s0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = poly[seg];
        let b = poly[(seg + 1) % n];
        out.push([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f]);
    }
    (out, total)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BorderVertex {
    pos: [f32; 2],
    ud: [f32; 4],  // u, d, dir, speed
    cfg: [f32; 4], // phase, row, seed, glow
    w_in: f32,
}

fn build_border_vertices() -> Vec<BorderVertex> {
    const WIN: f32 = 14.0;
    const WOUT: f32 = 12.0;

    struct Item {
        pts: [[f32; 2]; 4],
        r: [f32; 4],
        dir: f32,
        speed: f32,
        phase: f32,
        seed: f32,
        glow: f32,
    }
    let items = [
        Item { pts: CARD1_PTS, r: CARD1_R, dir: 1.0, speed: 0.016, phase: 0.0, seed: 1.3, glow: 1.0 },
        Item { pts: CARD2_PTS, r: CARD2_R, dir: -1.0, speed: 0.016, phase: 0.0, seed: 4.1, glow: 1.0 },
        Item { pts: PANEL1_PTS, r: PANEL1_R, dir: -1.0, speed: 0.018, phase: 0.0, seed: 7.7, glow: 1.0 },
        Item { pts: PANEL2_PTS, r: PANEL2_R, dir: 1.0, speed: 0.018, phase: 0.0, seed: 2.9, glow: 1.0 },
    ];

    let mut verts: Vec<BorderVertex> = Vec::with_capacity(6000);
    for (row_idx, it) in items.iter().enumerate() {
        let fine = sample_round_poly(&it.pts, &it.r, 24);
        let (_, total_len) = resample_closed_by_arclen(&fine, 8);
        let m = ((total_len / 1.5).round() as usize).max(64);
        let (pts, l_tot) = resample_closed_by_arclen(&fine, m);

        let k: usize = 3;
        let mut rad = vec![1e9_f32; m];
        for i in 0..m {
            let a = pts[(i + m - k) % m];
            let c = pts[i];
            let b = pts[(i + k) % m];
            let a1 = (c[1] - a[1]).atan2(c[0] - a[0]);
            let a2 = (b[1] - c[1]).atan2(b[0] - c[0]);
            let mut da = (a2 - a1).abs();
            if da > PI {
                da = 2.0 * PI - da;
            }
            rad[i] = if da < 1e-4 {
                1e9
            } else {
                (k as f32 * l_tot / m as f32) / da
            };
        }
        let mut wmin = vec![WIN; m];
        for i in 0..m {
            let mut mn = WIN;
            for j in -10_isize..=10 {
                let idx = (i as isize + j).rem_euclid(m as isize) as usize;
                mn = mn.min(0.8 * rad[idx]);
            }
            wmin[i] = mn;
        }
        let mut win = vec![WIN; m];
        for i in 0..m {
            let mut sum = 0.0;
            for j in -5_isize..=5 {
                let idx = (i as isize + j).rem_euclid(m as isize) as usize;
                sum += wmin[idx];
            }
            win[i] = (sum / 11.0).max(1.5);
        }

        if let Some(&prev) = verts.last() {
            verts.push(prev); // degenerate join end
        }
        for i in 0..=m {
            let a = pts[(i + m - 1) % m];
            let b = pts[(i + 1) % m];
            let c = pts[i % m];
            let wi = win[i % m];
            let mut tx = b[0] - a[0];
            let mut ty = b[1] - a[1];
            let l = tx.hypot(ty).max(1e-5);
            tx /= l;
            ty /= l;
            let nx = -ty; // points inside for clockwise outline (y down)
            let ny = tx;
            let u = i as f32 / m as f32;
            let v_in = BorderVertex {
                pos: [c[0] + nx * wi, c[1] + ny * wi],
                ud: [u, wi, it.dir, it.speed],
                cfg: [it.phase, row_idx as f32, it.seed, it.glow],
                w_in: wi,
            };
            let v_out = BorderVertex {
                pos: [c[0] - nx * WOUT, c[1] - ny * WOUT],
                ud: [u, -WOUT, it.dir, it.speed],
                cfg: [it.phase, row_idx as f32, it.seed, it.glow],
                w_in: wi,
            };
            if i == 0 && !verts.is_empty() {
                verts.push(v_in); // degenerate join start
            }
            verts.push(v_in);
            verts.push(v_out);
        }
    }
    verts
}

/// Preserves near-white light when re-theming (exact port of `keepWhite` from comparador-keo.js).
pub fn keep_white(src: [u8; 3], out: [u8; 3]) -> [u8; 3] {
    let [l0, c0, _] = theme::rgb_to_oklch(src);
    let [l1, c1, h1] = theme::rgb_to_oklch(out);
    let t = ((l0 - 0.6) / 0.28).clamp(0.0, 1.0);
    let ramp = t * t * (3.0 - 2.0 * t);
    let cap = c0 * (1.2 + 3.0 * (1.0 - ramp));
    if c1 > cap {
        theme::oklch_to_rgb([l1, cap, h1])
    } else {
        out
    }
}

pub fn stage_rgb(rgb: [u8; 3], active: ActiveTheme) -> [u8; 3] {
    if active.is_default() {
        return rgb;
    }
    keep_white(rgb, theme::map_rgb(rgb, active))
}

pub fn themed_rgba_image(img: &image::RgbaImage, active: ActiveTheme) -> image::RgbaImage {
    if active.is_default() {
        return img.clone();
    }
    let mut out = img.clone();
    let mut cache = std::collections::HashMap::<u32, [u8; 3]>::new();
    for px in out.pixels_mut() {
        let sum = u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2]);
        if sum < 24 {
            continue;
        }
        let key = ((u32::from(px[0] >> 2)) << 12)
            | ((u32::from(px[1] >> 2)) << 6)
            | u32::from(px[2] >> 2);
        let mapped = *cache
            .entry(key)
            .or_insert_with(|| stage_rgb([px[0], px[1], px[2]], active));
        px[0] = mapped[0];
        px[1] = mapped[1];
        px[2] = mapped[2];
    }
    out
}

fn build_profile_texture(active: ActiveTheme) -> Vec<u8> {
    const NP: usize = 512;
    const ROWS: usize = 16;
    let mut tex = vec![0u8; NP * ROWS * 4];

    let sets: [[&[u8]; 4]; 4] = [
        [
            border_profiles::CARD1_CORE,
            border_profiles::CARD1_NEAR,
            border_profiles::CARD1_INNER,
            border_profiles::CARD1_OUTER,
        ],
        [
            border_profiles::CARD2_CORE,
            border_profiles::CARD2_NEAR,
            border_profiles::CARD2_INNER,
            border_profiles::CARD2_OUTER,
        ],
        [
            border_profiles::CARD1_CORE,
            border_profiles::CARD1_NEAR,
            border_profiles::CARD1_INNER,
            border_profiles::CARD1_OUTER,
        ],
        [
            border_profiles::CARD2_CORE,
            border_profiles::CARD2_NEAR,
            border_profiles::CARD2_INNER,
            border_profiles::CARD2_OUTER,
        ],
    ];

    for (r, layers) in sets.iter().enumerate() {
        for (j, raw) in layers.iter().enumerate() {
            let n = raw.len() / 3;
            let mut mapped: Vec<[f32; 3]> = Vec::with_capacity(n);
            for k in 0..n {
                let rgb = stage_rgb([raw[k * 3], raw[k * 3 + 1], raw[k * 3 + 2]], active);
                mapped.push([rgb[0] as f32, rgb[1] as f32, rgb[2] as f32]);
            }
            for i in 0..NP {
                let f = (i as f32 / NP as f32) * n as f32;
                let a = (f.floor() as usize) % n;
                let b = (a + 1) % n;
                let w = f - f.floor();
                let o = ((r * 4 + j) * NP + i) * 4;
                tex[o] = (mapped[a][0] * (1.0 - w) + mapped[b][0] * w).round().clamp(0.0, 255.0) as u8;
                tex[o + 1] = (mapped[a][1] * (1.0 - w) + mapped[b][1] * w).round().clamp(0.0, 255.0) as u8;
                tex[o + 2] = (mapped[a][2] * (1.0 - w) + mapped[b][2] * w).round().clamp(0.0, 255.0) as u8;
                tex[o + 3] = 255;
            }
        }
    }
    tex
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StageUniforms {
    stage_rect: [f32; 4],
    screen: [f32; 4],
    params: [f32; 4],
    col_orb_halo: [f32; 4],
    col_sl_halo: [f32; 4],
    col_sr_halo: [f32; 4],
    col_glass_top: [f32; 4],
    col_glass_left: [f32; 4],
    col_glass_right: [f32; 4],
    col_glass_core: [f32; 4],
    col_glass_rim: [f32; 4],
    col_swirl_left: [f32; 4],
    col_swirl_right: [f32; 4],
}

fn rgb_f4(rgb: [u8; 3], active: ActiveTheme) -> [f32; 4] {
    let m = stage_rgb(rgb, active);
    [m[0] as f32 / 255.0, m[1] as f32 / 255.0, m[2] as f32 / 255.0, 1.0]
}

fn hash_cpu(i: i32, j: i32) -> f32 {
    let mut h = i.wrapping_mul(374_761_393) ^ j.wrapping_mul(668_265_263);
    h = (h ^ ((h as u32) >> 13) as i32).wrapping_mul(1_274_126_177);
    let u = (h as u32) ^ ((h as u32) >> 16);
    u as f32 / 4_294_967_296.0
}

fn vnoise_cpu(x: f32, y: f32) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let xf = x - x.floor();
    let yf = y - y.floor();
    let u = xf * xf * (3.0 - 2.0 * xf);
    let v = yf * yf * (3.0 - 2.0 * yf);
    let a = hash_cpu(xi, yi);
    let b = hash_cpu(xi + 1, yi);
    let c = hash_cpu(xi, yi + 1);
    let d = hash_cpu(xi + 1, yi + 1);
    (a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v) * 2.0 - 1.0
}

fn fbm_cpu(x: f32, y: f32) -> f32 {
    0.58 * vnoise_cpu(x, y)
        + 0.29 * vnoise_cpu(x * 2.07 + 5.2, y * 2.07 + 1.3)
        + 0.13 * vnoise_cpu(x * 4.13 + 9.1, y * 4.13 + 7.7)
}

pub fn mood_at(t: f32) -> f32 {
    0.45 + 0.75 * (0.5 + 1.3 * fbm_cpu(t * 0.05, 2.2)).clamp(0.0, 1.0)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct EnergyVertex {
    pos: [f32; 2],
    mid_col: [f32; 4],
    core_col: [f32; 4],
    geom: [f32; 4], // dist_px, w_mid, w_core, bloom_gain
}

struct SideSample {
    th: f32,
    sin: f32,
    cos: f32,
    bx: f32,
    by: f32,
    conv: f32,
    spread: f32,
    tip: f32,
    bot: f32,
    taper: f32,
}

struct SideFibre {
    side: f32,
    full: bool,
    r0: f32,
    a1: f32,
    a2: f32,
    lick_k: f32,
    ox: f32,
    oy: f32,
    sp: f32,
    pv: f32,
    w: f32,
    a: f32,
    hot: bool,
    samples: Vec<SideSample>,
}

struct VeinFibre {
    a0: f32,
    len: f32,
    r0: f32,
    amp: f32,
    off: f32,
    speed: f32,
    w: f32,
    a: f32,
}

struct WispFibre {
    side: f32,
    th0: f32,
    len: f32,
    r0: f32,
    amp: f32,
    off: f32,
    w: f32,
    a: f32,
}

struct TongueSeed {
    phase0: f32,
    max_dur: f32,
}

struct EnergyPalette {
    ring_mid: [(f32, [f32; 3]); 4],
    ring_core: [(f32, [f32; 3]); 4],
    ring_hot: [(f32, [f32; 3]); 3],
}

impl EnergyPalette {
    fn for_theme(active: ActiveTheme) -> Self {
        let map = |rgb: [u8; 3]| -> [f32; 3] {
            let m = stage_rgb(rgb, active);
            [m[0] as f32 / 255.0, m[1] as f32 / 255.0, m[2] as f32 / 255.0]
        };
        Self {
            ring_mid: [
                (0.00, map([0x1c, 0x80, 0xff])),
                (0.44, map([0x3a, 0x66, 0xff])),
                (0.56, map([0x84, 0x34, 0xff])),
                (1.00, map([0xb8, 0x30, 0xff])),
            ],
            ring_core: [
                (0.00, map([0x56, 0xb0, 0xff])),
                (0.45, map([0x7f, 0x8c, 0xff])),
                (0.55, map([0xa8, 0x78, 0xff])),
                (1.00, map([0xd8, 0x78, 0xff])),
            ],
            ring_hot: [
                (0.00, map([0xb4, 0xe2, 0xff])),
                (0.50, map([0xc8, 0xbc, 0xff])),
                (1.00, map([0xec, 0xbc, 0xff])),
            ],
        }
    }

    fn eval_stops(stops: &[(f32, [f32; 3])], u: f32) -> [f32; 3] {
        let u = u.clamp(0.0, 1.0);
        for w in stops.windows(2) {
            let (u0, c0) = w[0];
            let (u1, c1) = w[1];
            if u <= u1 {
                let k = (u - u0) / (u1 - u0).max(1e-5);
                return [
                    c0[0] + (c1[0] - c0[0]) * k,
                    c0[1] + (c1[1] - c0[1]) * k,
                    c0[2] + (c1[2] - c0[2]) * k,
                ];
            }
        }
        stops.last().map_or([1.0, 1.0, 1.0], |s| s.1)
    }

    fn ring_colors(&self, x: f32, hot: bool) -> ([f32; 3], [f32; 3]) {
        let u = ((x - 718.0) / (915.0 - 718.0)).clamp(0.0, 1.0);
        let mid = Self::eval_stops(&self.ring_mid, u);
        let core = if hot {
            Self::eval_stops(&self.ring_hot, u)
        } else {
            Self::eval_stops(&self.ring_core, u)
        };
        (mid, core)
    }
}

/// CPU geometry builder for the Energy plasma-fire pass (`#kx-fx` + `#kx-fxGlow`).
struct EnergySystem {
    side: Vec<SideFibre>,
    veins: Vec<VeinFibre>,
    wisps: Vec<WispFibre>,
    tongues: Vec<TongueSeed>,
    pts: Vec<[f32; 2]>,
    env: Vec<f32>,
    verts: Vec<EnergyVertex>,
    palette: EnergyPalette,
}

impl EnergySystem {
    const CX: f32 = 816.5;
    const CY: f32 = 110.0;
    const RISE: f32 = 24.0;
    const FS: f32 = 0.045;

    fn new(theme: ActiveTheme) -> Self {
        use std::f32::consts::{PI, TAU};
        let mut seed: u64 = 2026_1002;
        let rnd = |s: &mut u64| -> f32 {
            *s = (*s * 16807) % 2_147_483_647;
            *s as f32 / 2_147_483_647.0
        };
        let range = |s: &mut u64, a: f32, b: f32| a + (b - a) * rnd(s);
        let sgn = |s: &mut u64| if rnd(s) < 0.5 { -1.0 } else { 1.0 };

        let mut side_vec = Vec::with_capacity(36);
        for &s_val in &[-1.0_f32, 1.0] {
            for i in 0..18 {
                let full = i < 7;
                let th0 = if full { range(&mut seed, 0.0, 0.06) } else { range(&mut seed, 0.12, 1.95) };
                let th1 = if full {
                    PI - range(&mut seed, 0.0, 0.08)
                } else {
                    (th0 + range(&mut seed, 0.6, 1.5)).min(PI - 0.05)
                };
                let r0 = range(&mut seed, 83.0, 104.0);
                let a1 = range(&mut seed, 3.0, 8.0);
                let a2 = range(&mut seed, 1.5, 3.5);
                let lick_k = range(&mut seed, 1.5, 6.0);
                let ox = range(&mut seed, 0.0, 50.0);
                let oy = range(&mut seed, 0.0, 50.0);
                let sp = range(&mut seed, 0.75, 1.35);
                let pv = range(&mut seed, 0.06, 0.16);
                let tip = if full { range(&mut seed, 3.0, 13.0) } else { 0.0 };
                let bot = if full { range(&mut seed, 2.0, 8.0) } else { 0.0 };
                let w = if i == 0 { 1.4 } else { range(&mut seed, 0.35, 1.2) };
                let a = if i == 0 { 0.9 } else { range(&mut seed, 0.35, 0.85) };

                let span = th1 - th0;
                let n = ((span / 0.035).round() as usize).max(10);
                let mut samples = Vec::with_capacity(n + 1);
                for k in 0..=n {
                    let u = k as f32 / n as f32;
                    let th = th0 + span * u;
                    let sin = th.sin();
                    let cos = th.cos();
                    let bx = Self::CX + s_val * 90.0 * sin;
                    let by = Self::CY - 90.0 * cos;
                    let conv = sin.max(0.0).powf(0.7);
                    let spread = 0.5 + (2.0 * th).sin().abs();
                    let taper = if full {
                        (u / 0.05).min((1.0 - u) / 0.05).clamp(0.0, 1.0)
                    } else {
                        (PI * u).sin().max(0.0).powf(0.9)
                    };
                    samples.push(SideSample {
                        th,
                        sin,
                        cos,
                        bx,
                        by,
                        conv,
                        spread,
                        tip: tip * (-th / 0.2).exp(),
                        bot: bot * (-(PI - th) / 0.25).exp(),
                        taper,
                    });
                }
                side_vec.push(SideFibre {
                    side: s_val,
                    full,
                    r0,
                    a1,
                    a2,
                    lick_k,
                    ox,
                    oy,
                    sp,
                    pv,
                    w,
                    a,
                    hot: w > 1.35,
                    samples,
                });
            }
        }

        // Advance PRNG cleanly past CROSS (6 items) so VEINS/WISPS preserve legacy composition.
        for _ in 0..(6 * 9) {
            let _ = rnd(&mut seed);
        }

        let mut veins = Vec::with_capacity(7);
        for _ in 0..7 {
            veins.push(VeinFibre {
                a0: range(&mut seed, 0.0, TAU),
                len: range(&mut seed, 0.5, 1.3),
                r0: range(&mut seed, 56.0, 84.0),
                amp: range(&mut seed, 1.5, 4.0),
                off: range(&mut seed, 0.0, 90.0),
                speed: range(&mut seed, 0.03, 0.09) * sgn(&mut seed),
                w: range(&mut seed, 0.35, 0.7),
                a: range(&mut seed, 0.14, 0.3),
            });
        }

        let mut wisps = Vec::with_capacity(6);
        for &s_val in &[-1.0_f32, 1.0] {
            for _ in 0..3 {
                wisps.push(WispFibre {
                    side: s_val,
                    th0: range(&mut seed, 0.35, 1.2),
                    len: range(&mut seed, 0.7, 1.4),
                    r0: range(&mut seed, 100.0, 111.0),
                    amp: range(&mut seed, 3.0, 7.0),
                    off: range(&mut seed, 0.0, 90.0),
                    w: range(&mut seed, 0.4, 0.8),
                    a: range(&mut seed, 0.2, 0.38),
                });
            }
        }

        let mut tongues = Vec::with_capacity(20);
        for _ in 0..20 {
            let max_dur = range(&mut seed, 1.2, 2.8);
            tongues.push(TongueSeed {
                phase0: rnd(&mut seed) * max_dur,
                max_dur,
            });
        }

        Self {
            side: side_vec,
            veins,
            wisps,
            tongues,
            pts: Vec::with_capacity(128),
            env: Vec::with_capacity(128),
            verts: Vec::with_capacity(16384),
            palette: EnergyPalette::for_theme(theme),
        }
    }

    #[inline]
    fn fire(x: f32, y: f32, t: f32, ox: f32, oy: f32, sp: f32) -> f32 {
        1.6 * fbm_cpu(x * Self::FS + ox + t * 0.06, (y + t * Self::RISE * sp) * Self::FS + oy)
    }

    #[inline]
    fn flow(x: f32, y: f32, t: f32, ox: f32, oy: f32, sp: f32) -> f32 {
        let yy = y + t * Self::RISE * sp;
        1.75 * (0.7 * vnoise_cpu(x * 0.03 + ox + t * 0.05, yy * 0.03 + oy)
            + 0.3 * vnoise_cpu(x * 0.06 + ox + 3.1, yy * 0.06 + oy + 1.7))
    }

    #[inline]
    fn gauss(x: f32, c: f32, s: f32) -> f32 {
        let d = (x - c) / s;
        (-0.5 * d * d).exp()
    }

    #[inline]
    fn polar(r: f32, phi: f32) -> [f32; 2] {
        [Self::CX + r * phi.sin(), Self::CY - r * phi.cos()]
    }

    fn emit_fiber(&mut self, w: f32, alpha: f32, hot: bool, step: usize, bloom_gain: f32) {
        let n = self.pts.len();
        if n < 2 {
            return;
        }
        let mut i = 0;
        while i < n - 1 {
            let j = (i + step).min(n - 1);
            let e = (self.env[i] + self.env[j]) * 0.5;
            if e >= 0.03 {
                let w_mid = w * (1.8 + 2.8 * e);
                let w_core = w * (0.3 + 0.6 * e);
                let a_mid = (alpha * e * 0.6).min(1.0);
                let a_core = (alpha * e * 0.85).min(1.0);
                let half_w = w_mid * 0.65 + 7.0;

                for k in i..j {
                    let p0 = self.pts[k];
                    let p1 = self.pts[k + 1];
                    let prev = self.pts[k.saturating_sub(1)];
                    let next = self.pts[(k + 2).min(n - 1)];

                    let (t0x, t0y) = if k > 0 {
                        (p1[0] - prev[0], p1[1] - prev[1])
                    } else {
                        (p1[0] - p0[0], p1[1] - p0[1])
                    };
                    let l0 = t0x.hypot(t0y).max(1e-4);
                    let n0 = [-t0y / l0, t0x / l0];

                    let (t1x, t1y) = if k + 1 < n - 1 {
                        (next[0] - p0[0], next[1] - p0[1])
                    } else {
                        (p1[0] - p0[0], p1[1] - p0[1])
                    };
                    let l1 = t1x.hypot(t1y).max(1e-4);
                    let n1 = [-t1y / l1, t1x / l1];

                    let (mid0, core0) = self.palette.ring_colors(p0[0], hot);
                    let (mid1, core1) = self.palette.ring_colors(p1[0], hot);
                    let m0 = [mid0[0], mid0[1], mid0[2], a_mid];
                    let c0 = [core0[0], core0[1], core0[2], a_core];
                    let m1 = [mid1[0], mid1[1], mid1[2], a_mid];
                    let c1 = [core1[0], core1[1], core1[2], a_core];

                    let a = EnergyVertex {
                        pos: [p0[0] + n0[0] * half_w, p0[1] + n0[1] * half_w],
                        mid_col: m0,
                        core_col: c0,
                        geom: [half_w, w_mid, w_core, bloom_gain],
                    };
                    let b = EnergyVertex {
                        pos: [p0[0] - n0[0] * half_w, p0[1] - n0[1] * half_w],
                        mid_col: m0,
                        core_col: c0,
                        geom: [-half_w, w_mid, w_core, bloom_gain],
                    };
                    let c = EnergyVertex {
                        pos: [p1[0] + n1[0] * half_w, p1[1] + n1[1] * half_w],
                        mid_col: m1,
                        core_col: c1,
                        geom: [half_w, w_mid, w_core, bloom_gain],
                    };
                    let d = EnergyVertex {
                        pos: [p1[0] - n1[0] * half_w, p1[1] - n1[1] * half_w],
                        mid_col: m1,
                        core_col: c1,
                        geom: [-half_w, w_mid, w_core, bloom_gain],
                    };
                    self.verts.extend_from_slice(&[a, b, c, b, d, c]);
                }
            }
            i += step;
        }
    }

    fn build_frame(&mut self, t: f32, md: f32) -> &[EnergyVertex] {
        use std::f32::consts::PI;
        self.verts.clear();
        let bloom_gain = 0.78 + 0.22 * (0.5 + 0.9 * fbm_cpu(t * 0.8, 4.4)).clamp(0.0, 1.0);

        let hc_left = (
            0.85 + 0.45 * vnoise_cpu(t * 0.05, -3.0),
            2.50 + 0.40 * vnoise_cpu(t * 0.045 + 7.0, -5.0),
        );
        let hc_right = (
            1.30 + 0.45 * vnoise_cpu(t * 0.05, 3.0),
            2.45 + 0.40 * vnoise_cpu(t * 0.045 + 7.0, 5.0),
        );

        // 1. SIDE (36 plasma-fire fibres)
        for idx in 0..self.side.len() {
            let (side, full, r0, a1, a2, lick_k, ox, oy, sp, pv, w, a, hot) = {
                let s = &self.side[idx];
                (
                    s.side, s.full, s.r0, s.a1, s.a2, s.lick_k, s.ox, s.oy, s.sp, s.pv, s.w, s.a,
                    s.hot,
                )
            };
            let (c1, c2) = if side < 0.0 { hc_left } else { hc_right };
            let flick = 0.75 + 0.25 * vnoise_cpu(t * 2.2, ox);
            let pres = 0.2 + 0.8 * (0.5 + 1.3 * vnoise_cpu(t * pv, oy)).clamp(0.0, 1.0);
            let amp_t = a1 * md * (0.55 + 0.8 * (0.5 + vnoise_cpu(t * 0.08, ox + 7.0)).clamp(0.0, 1.0));

            self.pts.clear();
            self.env.clear();
            let slen = self.side[idx].samples.len();
            for k in 0..slen {
                let sm = &self.side[idx].samples[k];
                let shared = Self::flow(sm.bx, sm.by, t, 3.1, 7.3, 1.0);
                let own = Self::flow(sm.bx, sm.by, t, ox, oy, sp);
                let lick = (Self::flow(sm.bx, sm.by, t, ox + 40.0, oy, 1.25) - 0.15).max(0.0).powi(2)
                    * lick_k
                    * 2.6
                    * md;
                let r = 90.0 + (r0 - 90.0) * sm.conv + sm.conv * sm.spread * (a2 * shared + amp_t * own) + sm.conv * lick;
                self.pts.push([Self::CX + side * r * sm.sin, Self::CY - r * sm.cos - sm.tip + sm.bot]);
                let hot_e = (0.5 + 0.8 * Self::fire(sm.bx, sm.by, t, ox + 80.0, oy + 20.0, 1.1))
                    .clamp(0.0, 1.0)
                    .powf(1.4);
                let v = Self::gauss(sm.th, c1, 0.42) + Self::gauss(sm.th, c2, 0.36);
                let gmap = 0.4 + 0.6 * (v + 0.35 * Self::gauss(sm.th, 0.05, 0.12)).min(1.0);
                self.env.push(sm.taper * (0.2 + 0.8 * hot_e) * gmap * flick);
            }
            let alpha = 0.17 * a * if full && hot { 1.0 } else { pres };
            self.emit_fiber(w, alpha, hot, 4, bloom_gain);
        }

        // 2. WISPS (6 outer wisps)
        for idx in 0..self.wisps.len() {
            let (side, th0, len, r0, amp, off, w, a) = {
                let wp = &self.wisps[idx];
                (wp.side, wp.th0, wp.len, wp.r0, wp.amp, wp.off, wp.w, wp.a)
            };
            self.pts.clear();
            self.env.clear();
            let n = 36;
            for i in 0..=n {
                let u = i as f32 / n as f32;
                let th = th0 + len * u;
                let sin = th.sin();
                let cos = th.cos();
                let bx = Self::CX + side * 104.0 * sin;
                let by = Self::CY - 104.0 * cos;
                let r = r0 + amp * md * Self::flow(bx, by, t, off, off * 0.5, 1.2);
                self.pts.push([Self::CX + side * r * sin, Self::CY - r * cos]);
                let f = (0.5 + 0.8 * Self::fire(bx, by, t, off + 7.0, 2.0, 1.2)).clamp(0.0, 1.0);
                self.env.push((PI * u).sin().max(0.0).powf(1.2) * (0.35 + 0.65 * f));
            }
            self.emit_fiber(w, 0.28 * a * (0.5 + 0.6 * md), false, 4, bloom_gain);
        }

        // 3. TONG (20 seamless cycle-deterministic rising flame tongues)
        for idx in 0..self.tongues.len() {
            let seed = &self.tongues[idx];
            let shifted = t + seed.phase0;
            let cyc = (shifted / seed.max_dur).floor() as i32;
            let age = shifted - cyc as f32 * seed.max_dur;
            let u_hr = |salt: i32| hash_cpu(idx as i32 * 31 + salt, cyc.wrapping_mul(131) + salt * 17);
            let max_dur = 1.2 + u_hr(0) * 1.6;
            let k = (age / seed.max_dur).clamp(0.0, 1.0);
            let fade = (k / 0.2).min(1.0) * (1.0 - k).powf(1.4) * (0.4 + 0.6 * md);
            if fade < 0.02 {
                continue;
            }
            let side = if u_hr(1) < 0.5 { -1.0 } else { 1.0 };
            let th0 = 0.3 + u_hr(2) * 2.55;
            let dir = if u_hr(3) < 0.8 { 1.0 } else { -1.0 };
            let len = 0.24 + u_hr(4) * 0.36;
            let out = (5.0 + u_hr(5) * 11.0) * dir;
            let w = 0.45 + u_hr(6) * 0.65;
            let a = 0.45 + u_hr(7) * 0.45;
            let rise = 0.1 + u_hr(8) * 0.14;
            let off = u_hr(9) * 90.0;
            let base = th0 - rise * (k * max_dur);

            self.pts.clear();
            self.env.clear();
            let n = 16;
            for i in 0..=n {
                let u = i as f32 / n as f32;
                let th = base - len * u * (0.7 + 0.5 * k);
                let sin = th.sin();
                let cos = th.cos();
                let bx = Self::CX + side * 90.0 * sin;
                let by = Self::CY - 90.0 * cos;
                let r = 90.0
                    + out * (0.35 + 0.65 * k) * u.powf(1.25)
                    + 4.0 * u * Self::flow(bx, by, t, off, off * 0.7, 1.3);
                self.pts.push([Self::CX + side * r * sin, Self::CY - r * cos]);
                self.env.push((1.0 - u).powf(0.9) * (u * 6.0 + 0.2).min(1.0) * fade);
            }
            self.emit_fiber(w, a, false, 2, bloom_gain);
        }

        // 4. VEINS (7 inner veins orbiting smoothly)
        for idx in 0..self.veins.len() {
            let (a0_base, len, r0, amp, off, speed, w, a) = {
                let v = &self.veins[idx];
                (v.a0, v.len, v.r0, v.amp, v.off, v.speed, v.w, v.a)
            };
            let a0 = a0_base + speed * t;
            self.pts.clear();
            self.env.clear();
            let n = 30;
            for i in 0..=n {
                let u = i as f32 / n as f32;
                let phi = a0 + len * u;
                let [bx, by] = Self::polar(r0, phi);
                self.pts.push(Self::polar(r0 + amp * Self::flow(bx, by, t, off, off * 0.3, 0.8), phi));
                self.env.push((PI * u).sin().max(0.0).powf(1.1));
            }
            self.emit_fiber(w, a, false, 3, bloom_gain);
        }

        // 5. Flame above the pointed top
        for k in 0..5 {
            let kf = k as f32;
            let h = (7.0 + 9.0 * (0.5 + 0.8 * vnoise_cpu(t * 1.3 + kf * 1.7, kf)).clamp(0.0, 1.0))
                * (0.7 + 0.4 * md);
            self.pts.clear();
            self.env.clear();
            let n = 14;
            for i in 0..=n {
                let u = i as f32 / n as f32;
                let y = 14.0 - h * u;
                let x = Self::CX + (kf - 2.0) * 0.9 * u + 2.6 * u * Self::flow(Self::CX, y, t, kf * 5.0, 2.0, 1.4);
                self.pts.push([x, y]);
                self.env.push((1.0 - u).powf(1.2) * (0.55 + 0.45 * vnoise_cpu(t * 2.5 + kf, 3.0)));
            }
            self.emit_fiber(0.95 - kf * 0.1, 0.65, true, 2, bloom_gain);
        }

        &self.verts
    }
}

/// Stored once in egui_wgpu::CallbackResources by PaintGpu.
pub struct TargetFormat(pub wgpu::TextureFormat);

pub(crate) fn lower_thread_priority() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

struct Pipelines {
    backdrop_pipeline: wgpu::RenderPipeline,
    base_pipeline: wgpu::RenderPipeline,
    border_pipeline: wgpu::RenderPipeline,
    orb_pipeline: wgpu::RenderPipeline,
    energy_pipeline: wgpu::RenderPipeline,
    bind_layout: wgpu::BindGroupLayout,
    prof_sampler: wgpu::Sampler,
    orb_sampler: wgpu::Sampler,
}

pub(crate) struct GpuResources {
    uniform_buf: wgpu::Buffer,
    uniform_ring: crate::gpu::StagingRing,
    border_vbuf: wgpu::Buffer,
    border_vcount: u32,
    energy_vbuf: wgpu::Buffer,
    energy_ring: crate::gpu::StagingRing,
    energy_vcap: usize,
    energy_vcount: u32,
    energy_sys: EnergySystem,
    prof_tex: wgpu::Texture,
    orb_tex: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    last_theme: ActiveTheme,
    last_energy_theme: ActiveTheme,
    last_energy_t: f32,
    last_seq: u64,
}

impl GpuResources {
    pub(crate) fn remap_staging(&mut self) {
        self.uniform_ring.remap_submitted();
        self.energy_ring.remap_submitted();
    }
}

impl Pipelines {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let passthrough = |bytes: &'static [u8]| unsafe {
            device.create_shader_module_passthrough(wgpu::ShaderModuleDescriptorPassthrough {
                dxil: Some(bytes.into()),
                ..Default::default()
            })
        };
        let (vs_bd_m, fs_bd_m, vs_bs_m, fs_bs_m, vs_br_m, fs_br_m, vs_ob_m, fs_ob_m, vs_en_m, fs_en_m) =
            if device.features().contains(wgpu::Features::PASSTHROUGH_SHADERS) {
                (
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_vs_backdrop.cso"))),
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_fs_backdrop.cso"))),
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_vs_base.cso"))),
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_fs_base.cso"))),
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_vs_border.cso"))),
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_fs_border.cso"))),
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_vs_orb.cso"))),
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_fs_orb.cso"))),
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_vs_energy.cso"))),
                    passthrough(include_bytes!(concat!(env!("OUT_DIR"), "/cmp_fs_energy.cso"))),
                )
            } else {
                let s = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Comparador Stage Shader"),
                    source: wgpu::ShaderSource::Wgsl(include_str!("stage.wgsl").into()),
                });
                (s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s.clone(), s)
            };

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Comparador Stage BindGroupLayout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Comparador Stage PipelineLayout"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });

        let premul = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        // Exact CSS mix-blend-mode: screen on RGB + premultiplied alpha coverage on A
        let screen_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrc,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };

        let backdrop_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Comparador Backdrop Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &vs_bd_m,
                entry_point: Some("vs_backdrop"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &fs_bd_m,
                entry_point: Some("fs_backdrop"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(premul),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let base_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Comparador Base Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &vs_bs_m,
                entry_point: Some("vs_base"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &fs_bs_m,
                entry_point: Some("fs_base"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(premul),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let border_attrs = [
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 8, shader_location: 1 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x4, offset: 24, shader_location: 2 },
            wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32, offset: 40, shader_location: 3 },
        ];
        let border_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Comparador BordersGL Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &vs_br_m,
                entry_point: Some("vs_border"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<BorderVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &border_attrs,
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &fs_br_m,
                entry_point: Some("fs_border"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(premul),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let orb_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Comparador OrbLight Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &vs_ob_m,
                entry_point: Some("vs_orb"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &fs_ob_m,
                entry_point: Some("fs_orb"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(screen_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let energy_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Comparador Energy Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &vs_en_m,
                entry_point: Some("vs_energy"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<EnergyVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2,
                        1 => Float32x4,
                        2 => Float32x4,
                        3 => Float32x4
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &fs_en_m,
                entry_point: Some("fs_energy"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(screen_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let prof_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Comparador Profile Sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let orb_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Comparador Orb Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            backdrop_pipeline,
            base_pipeline,
            border_pipeline,
            orb_pipeline,
            energy_pipeline,
            bind_layout,
            prof_sampler,
            orb_sampler,
        }
    }
}

impl GpuResources {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, pipelines: &Pipelines, theme: ActiveTheme) -> Self {
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Comparador Stage Uniforms"),
            size: std::mem::size_of::<StageUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_ring = crate::gpu::StagingRing::new(
            device,
            std::mem::size_of::<StageUniforms>() as u64,
            "Comparador uniform staging",
        );

        let verts = build_border_vertices();
        let border_vcount = verts.len() as u32;
        let border_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Comparador Border Vertices"),
            size: (verts.len() * std::mem::size_of::<BorderVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&border_vbuf, 0, bytemuck::cast_slice(&verts));

        let energy_vcap = 4096;
        let energy_buf_size = (energy_vcap * std::mem::size_of::<EnergyVertex>()) as u64;
        let energy_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Comparador Energy Vertices"),
            size: energy_buf_size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let energy_ring = crate::gpu::StagingRing::new(device, energy_buf_size, "Comparador energy staging");
        let energy_sys = EnergySystem::new(theme);

        let prof_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Comparador Border Profiles"),
            size: wgpu::Extent3d { width: 512, height: 16, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let prof_bytes = build_profile_texture(theme);
        queue.write_texture(
            prof_tex.as_image_copy(),
            &prof_bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(512 * 4), rows_per_image: Some(16) },
            wgpu::Extent3d { width: 512, height: 16, depth_or_array_layers: 1 },
        );

        let orb_base = image::load_from_memory(ORB_LIGHT_BYTES)
            .expect("embedded orb-light.png")
            .to_rgba8();
        let orb_themed = themed_rgba_image(&orb_base, theme);
        drop(orb_base);
        let (ow, oh) = orb_themed.dimensions();
        let orb_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Comparador Orb Light"),
            size: wgpu::Extent3d { width: ow, height: oh, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            orb_tex.as_image_copy(),
            orb_themed.as_raw(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ow * 4), rows_per_image: Some(oh) },
            wgpu::Extent3d { width: ow, height: oh, depth_or_array_layers: 1 },
        );

        queue.submit([]);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let prof_view = prof_tex.create_view(&Default::default());
        let orb_view = orb_tex.create_view(&Default::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Comparador Stage BindGroup"),
            layout: &pipelines.bind_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&prof_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&pipelines.prof_sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&orb_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&pipelines.orb_sampler) },
            ],
        });

        Self {
            uniform_buf,
            uniform_ring,
            border_vbuf,
            border_vcount,
            energy_vbuf,
            energy_ring,
            energy_vcap,
            energy_vcount: 0,
            energy_sys,
            prof_tex,
            orb_tex,
            bind_group,
            last_theme: theme,
            last_energy_theme: theme,
            last_energy_t: -1.0,
            last_seq: 0,
        }
    }

    fn sync_theme(&mut self, queue: &wgpu::Queue, theme: ActiveTheme) {
        if self.last_theme == theme {
            return;
        }
        self.last_theme = theme;
        self.energy_sys.palette = EnergyPalette::for_theme(theme);
        let prof_bytes = build_profile_texture(theme);
        queue.write_texture(
            self.prof_tex.as_image_copy(),
            &prof_bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(512 * 4), rows_per_image: Some(16) },
            wgpu::Extent3d { width: 512, height: 16, depth_or_array_layers: 1 },
        );
        let orb_base = image::load_from_memory(ORB_LIGHT_BYTES)
            .expect("embedded orb-light.png")
            .to_rgba8();
        let orb_themed = themed_rgba_image(&orb_base, theme);
        let (ow, oh) = orb_themed.dimensions();
        queue.write_texture(
            self.orb_tex.as_image_copy(),
            orb_themed.as_raw(),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ow * 4), rows_per_image: Some(oh) },
            wgpu::Extent3d { width: ow, height: oh, depth_or_array_layers: 1 },
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StageLayer {
    Backdrop,
    Base,
    Borders,
    OrbLight,
}

pub struct StageCallback {
    pub layer: StageLayer,
    /// Full 1633x261 stage rect in logical egui points (already shifted by slide offset).
    pub stage_rect: egui::Rect,
    pub time: f32,
    pub opacity: f32,
    pub theme: ActiveTheme,
    pub dock_top_y: f32,
    pub frame_seq: u64,
}

impl egui_wgpu::CallbackTrait for StageCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let format = resources
            .get::<TargetFormat>()
            .map_or(wgpu::TextureFormat::Bgra8Unorm, |f| f.0);
        if !resources.contains::<Pipelines>() {
            resources.insert(Pipelines::new(device, format));
        }
        if !resources.contains::<GpuResources>() {
            let built = {
                let pipelines = resources.get::<Pipelines>().unwrap();
                GpuResources::new(device, queue, pipelines, self.theme)
            };
            resources.insert(built);
        }
        let res = resources.get_mut::<GpuResources>().unwrap();
        res.sync_theme(queue, self.theme);

        // Update shared uniforms and dynamic energy geometry once per frame regardless of callback order or clipping.
        if res.last_seq != self.frame_seq {
            res.last_seq = self.frame_seq;
            let ppp = screen.pixels_per_point;
            let sx = self.stage_rect.left() * ppp;
            let sy = self.stage_rect.top() * ppp;
            let sw = self.stage_rect.width() * ppp;
            let sh = self.stage_rect.height() * ppp;
            let scale_px = sw / STAGE_W;
            let md = mood_at(self.time);
            let uniforms = StageUniforms {
                stage_rect: [sx, sy, sw, sh],
                screen: [screen.size_in_pixels[0] as f32, screen.size_in_pixels[1] as f32, scale_px, self.time],
                params: [md, self.opacity, ppp, self.dock_top_y],
                col_orb_halo: rgb_f4([45, 55, 245], self.theme),
                col_sl_halo: rgb_f4([30, 90, 255], self.theme),
                col_sr_halo: rgb_f4([150, 50, 255], self.theme),
                col_glass_top: rgb_f4([70, 100, 255], self.theme),
                col_glass_left: rgb_f4([25, 70, 230], self.theme),
                col_glass_right: rgb_f4([120, 30, 210], self.theme),
                col_glass_core: rgb_f4([7, 4, 73], self.theme),
                col_glass_rim: rgb_f4([16, 20, 138], self.theme),
                col_swirl_left: rgb_f4([70, 130, 255], self.theme),
                col_swirl_right: rgb_f4([170, 80, 255], self.theme),
            };
            res.uniform_ring.stage(device, queue, encoder, &res.uniform_buf, bytemuck::bytes_of(&uniforms));

            let t = self.time;
            if res.energy_vcount == 0
                || res.last_energy_theme != self.theme
                || (t - res.last_energy_t).abs() >= 0.032
            {
                res.last_energy_t = t;
                res.last_energy_theme = self.theme;
                let energy_verts = res.energy_sys.build_frame(t, md);
                if energy_verts.len() > res.energy_vcap {
                    res.energy_vcap = energy_verts.len().next_power_of_two();
                    res.energy_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("Comparador Energy Vertices"),
                        size: (res.energy_vcap * std::mem::size_of::<EnergyVertex>()) as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                }
                if !energy_verts.is_empty() {
                    let bytes = bytemuck::cast_slice(energy_verts);
                    res.energy_ring.ensure_capacity(device, bytes.len() as u64, "Comparador energy staging");
                    res.energy_ring.stage(device, queue, encoder, &res.energy_vbuf, bytes);
                }
                res.energy_vcount = energy_verts.len() as u32;
            }
        }
        Vec::new()
    }

    fn paint(
        &self,
        info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        let (Some(pipelines), Some(res)) = (resources.get::<Pipelines>(), resources.get::<GpuResources>()) else {
            return;
        };
        render_pass.set_viewport(
            0.0,
            0.0,
            info.screen_size_px[0] as f32,
            info.screen_size_px[1] as f32,
            0.0,
            1.0,
        );
        render_pass.set_bind_group(0, &res.bind_group, &[]);
        match self.layer {
            StageLayer::Backdrop => {
                render_pass.set_pipeline(&pipelines.backdrop_pipeline);
                render_pass.draw(0..4, 0..1);
            }
            StageLayer::Base => {
                render_pass.set_pipeline(&pipelines.base_pipeline);
                render_pass.draw(0..4, 0..1);
            }
            StageLayer::Borders => {
                render_pass.set_pipeline(&pipelines.border_pipeline);
                render_pass.set_vertex_buffer(0, res.border_vbuf.slice(..));
                render_pass.draw(0..res.border_vcount, 0..1);
            }
            StageLayer::OrbLight => {
                render_pass.set_pipeline(&pipelines.orb_pipeline);
                render_pass.draw(0..4, 0..1);
                if res.energy_vcount > 0 {
                    render_pass.set_pipeline(&pipelines.energy_pipeline);
                    render_pass.set_vertex_buffer(0, res.energy_vbuf.slice(..));
                    render_pass.draw(0..res.energy_vcount, 0..1);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn paint_callback(
    rect: egui::Rect,
    layer: StageLayer,
    stage_rect: egui::Rect,
    time: f32,
    opacity: f32,
    theme: ActiveTheme,
    dock_top_y: f32,
    frame_seq: u64,
) -> egui::PaintCallback {
    crate::profile::egui_gpu::new_paint_callback(
        rect,
        StageCallback {
            layer,
            stage_rect,
            time,
            opacity,
            theme,
            dock_top_y,
            frame_seq,
        },
    )
}

// Native WGSL port of Comparador header stage (comparador-keo.js):
// 1. Base pass: ambient halos (kx-halo), orb glass (kx-orb-glass), rotating orb swirl (kx-orb-swirl).
// 2. BordersGL pass: sampled neon borders (card1, card2, panel1, panel2) drifting & breathing along outlines.
// 3. OrbLight pass: plasma orb & streams (orb-light.png) with turbulence, flow map, ripples, halo & pulses.

struct StageUniforms {
    // [origin_x_px, origin_y_px, width_px, height_px] of the 1633x261 stage in target pixels
    stage_rect: vec4<f32>,
    // [target_w_px, target_h_px, scale_px_per_stage, time_sec]
    screen: vec4<f32>,
    // [mood, opacity, dpi, dock_scale_logical]
    params: vec4<f32>,
    // Theme-remapped halo / orb-glass accent colors (0..1 sRGB)
    col_orb_halo: vec4<f32>,
    col_sl_halo: vec4<f32>,
    col_sr_halo: vec4<f32>,
    col_glass_top: vec4<f32>,
    col_glass_left: vec4<f32>,
    col_glass_right: vec4<f32>,
    col_glass_core: vec4<f32>,
    col_glass_rim: vec4<f32>,
    col_swirl_left: vec4<f32>,
    col_swirl_right: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: StageUniforms;
@group(0) @binding(1) var t_prof: texture_2d<f32>;
@group(0) @binding(2) var s_prof: sampler;
@group(0) @binding(3) var t_orb: texture_2d<f32>;
@group(0) @binding(4) var s_orb: sampler;

const STAGE_W: f32 = 1633.0;
const STAGE_H: f32 = 261.0;
const AXIS: f32 = 816.5;
const PI: f32 = 3.14159265;
const TAU: f32 = 6.2831853;

fn h2(p: vec2<f32>) -> f32 {
    let xi = bitcast<u32>(i32(floor(p.x)));
    let yi = bitcast<u32>(i32(floor(p.y)));
    var h = (xi * 374761393u) ^ (yi * 668265263u);
    h = (h ^ (h >> 13u)) * 1274126177u;
    h = h ^ (h >> 16u);
    return f32(h) / 4294967296.0;
}

fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let uu = f * f * (3.0 - 2.0 * f);
    let a = h2(i);
    let b = h2(i + vec2<f32>(1.0, 0.0));
    let c = h2(i + vec2<f32>(0.0, 1.0));
    let d = h2(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, uu.x), mix(c, d, uu.x), uu.y) * 2.0 - 1.0;
}

fn fbm_orb(p: vec2<f32>) -> f32 {
    return 0.58 * noise2(p) + 0.29 * noise2(p * 2.07 + vec2<f32>(5.2, 5.2)) + 0.13 * noise2(p * 4.13 + vec2<f32>(9.1, 9.1));
}

fn fbm_bd(p: vec2<f32>) -> f32 {
    return 0.6 * noise2(p) + 0.3 * noise2(p * 2.1 + vec2<f32>(5.2, 5.2)) + 0.1 * noise2(p * 4.3 + vec2<f32>(9.1, 9.1));
}

fn stage_mask(sy: f32) -> f32 {
    return smoothstep(0.0, 10.0, sy) * (1.0 - smoothstep(STAGE_H - 6.0, STAGE_H, sy));
}

// Exact signed distance below the titlebar + centered 940px notch curve (from titlebar/render.wgsl).
// Negative inside the titlebar/notch, 0 on the bottom edge, positive below it.
fn title_edge(xy: vec2<f32>, width: f32) -> f32 {
    let left = (width - 940.0) * 0.5;
    let x = 470.0 - abs(xy.x - left - 470.0);
    if (x <= 0.0) {
        return xy.y - 52.0;
    }
    if (x >= 90.0) {
        return xy.y - 102.0;
    }
    var t = x / 90.0;
    for (var i = 0; i < 3; i = i + 1) {
        let bx = t * (120.0 + t * (-90.0 + 60.0 * t));
        let db = 120.0 + t * (-180.0 + 180.0 * t);
        t = clamp(t - (bx - x) / max(db, 1.0), 0.0, 1.0);
    }
    let y = 52.0 + 50.0 * t * t * (3.0 - 2.0 * t);
    let slope = 300.0 * t * (1.0 - t) / (120.0 + t * (-180.0 + 180.0 * t));
    return (xy.y - y) * inverseSqrt(1.0 + slope * slope);
}

// ============================================================================
// PASS 0: BACKDROP (exact .view-cmp-container::before, cleanly avoiding titlebar notch & dock)
// ============================================================================
struct ScreenOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_backdrop(@builtin(vertex_index) vi: u32) -> ScreenOut {
    var corners = array<vec2<f32>, 4>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
    );
    let uv = corners[vi];
    var out: ScreenOut;
    out.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

fn dock_edge_y(x: f32, win_w: f32, win_h: f32, dock_scale: f32) -> f32 {
    let dx = abs(x - win_w * 0.5) / max(dock_scale, 0.001);
    var cy = 164.7838;
    if (dx <= 414.0) {
        cy = 159.0;
    } else if (dx < 462.0) {
        cy = dock_shoulder_y(dx);
    } else if (dx <= 821.65) {
        cy = 201.0;
    } else if (dx < 863.90) {
        cy = mix(201.0, 164.7838, (dx - 821.65) / 42.25);
    }
    return win_h - (340.0 - cy) * dock_scale + 1.0;
}

@fragment
fn fs_backdrop(in: ScreenOut) -> @location(0) vec4<f32> {
    let op = u.params.y;
    let dpi = max(u.params.z, 0.5);
    let dock_scale = u.params.w;
    let win_w = u.screen.x / dpi;
    let win_h = u.screen.y / dpi;
    let xy = vec2<f32>(in.uv.x * win_w, in.uv.y * win_h);

    // Blend immediately outside the titlebar core stroke so no bright un-darkened wallpaper strip outlines the notch
    let te = title_edge(xy, win_w);
    let top_m = smoothstep(0.5, 2.2, te);
    // Track the exact dock contour so no bright un-darkened pieces appear above the side trays
    let dock_y = dock_edge_y(xy.x, win_w, win_h, dock_scale);
    let bot_m = 1.0 - smoothstep(dock_y - 1.5, dock_y + 1.0, xy.y);
    let mask = top_m * bot_m * op;
    if (mask <= 0.001) {
        discard;
    }

    // Legacy .view-cmp-container::before darkening gradient + top-center radial tint
    let fy = clamp(xy.y / max(win_h, 1.0), 0.0, 1.0);
    var rgb = vec3<f32>(4.0 / 255.0, 5.0 / 255.0, 20.0 / 255.0);
    var a = 0.35;
    if (fy < 0.28) {
        a = mix(0.35, 0.62, fy / 0.28);
    } else if (fy < 0.55) {
        let k = (fy - 0.28) / 0.27;
        rgb = mix(rgb, vec3<f32>(3.0 / 255.0, 4.0 / 255.0, 16.0 / 255.0), k);
        a = mix(0.62, 0.80, k);
    } else {
        rgb = vec3<f32>(3.0 / 255.0, 4.0 / 255.0, 16.0 / 255.0);
        a = mix(0.80, 0.86, (fy - 0.55) / 0.45);
    }
    let spot_d = length((in.uv - vec2<f32>(0.5, 0.16)) / vec2<f32>(0.34, 0.30));
    let spot_a = 0.05 * clamp(1.0 - spot_d / 0.70, 0.0, 1.0);
    let spot_rgb = vec3<f32>(6.0 / 255.0, 6.0 / 255.0, 22.0 / 255.0);
    // Composite radial tint over linear darkening in premultiplied space
    let lin_pre = rgb * a;
    let out_rgb = spot_rgb * spot_a + lin_pre * (1.0 - spot_a);
    let out_a = spot_a + a * (1.0 - spot_a);

    return vec4<f32>(out_rgb * mask, clamp(out_a * mask, 0.0, 1.0));
}

fn stage_to_ndc(stage_pos: vec2<f32>) -> vec4<f32> {
    let px = u.stage_rect.xy + stage_pos * u.screen.z;
    let ndc = vec2<f32>(
        (px.x / u.screen.x) * 2.0 - 1.0,
        1.0 - (px.y / u.screen.y) * 2.0,
    );
    return vec4<f32>(ndc, 0.0, 1.0);
}

// ============================================================================
// PASS 1: BASE (ambient halos + orb glass + rotating conic orb swirl)
// ============================================================================
struct QuadOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) stage_xy: vec2<f32>,
};

@vertex
fn vs_base(@builtin(vertex_index) vi: u32) -> QuadOut {
    // Full stage quad (0..STAGE_W, 0..STAGE_H)
    var corners = array<vec2<f32>, 4>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(STAGE_W, 0.0),
        vec2<f32>(0.0, STAGE_H),
        vec2<f32>(STAGE_W, STAGE_H),
    );
    let s = corners[vi];
    var out: QuadOut;
    out.pos = stage_to_ndc(s);
    out.stage_xy = s;
    return out;
}

fn blend_over(dst: vec4<f32>, src_rgb: vec3<f32>, src_a: f32) -> vec4<f32> {
    let a = clamp(src_a, 0.0, 1.0);
    return vec4<f32>(src_rgb * a + dst.rgb * (1.0 - a), a + dst.a * (1.0 - a));
}

fn blend_screen_over(dst: vec4<f32>, src_rgb: vec3<f32>, src_a: f32) -> vec4<f32> {
    let s = src_rgb * clamp(src_a, 0.0, 1.0);
    let rgb = s + dst.rgb * (vec3<f32>(1.0) - s);
    let a = max(dst.a, max(s.r, max(s.g, s.b)));
    return vec4<f32>(rgb, clamp(a, 0.0, 1.0));
}

@fragment
fn fs_base(in: QuadOut) -> @location(0) vec4<f32> {
    let s = in.stage_xy;
    let t = u.screen.w;
    let op = u.params.y;
    let mask = stage_mask(s.y);
    if (mask <= 0.001 || op <= 0.001) {
        discard;
    }

    var acc = vec4<f32>(0.0);

    // 1. Left & right stream ambient halos (kx-halo.kx-sl, kx-halo.kx-sr)
    {
        let dl = (s - vec2<f32>(635.0, 95.0)) / vec2<f32>(115.0, 65.0);
        let rl = length(dl);
        let al = 0.20 * (1.0 - smoothstep(0.0, 0.68, rl));
        acc = blend_over(acc, u.col_sl_halo.rgb, al);

        let dr = (s - vec2<f32>(998.0, 95.0)) / vec2<f32>(115.0, 65.0);
        let rr = length(dr);
        let ar = 0.20 * (1.0 - smoothstep(0.0, 0.68, rr));
        acc = blend_over(acc, u.col_sr_halo.rgb, ar);
    }

    // 2. Orb ambient halo (kx-halo.kx-orb) breathing with time
    {
        let breath = 0.5 + 0.5 * sin(t * 1.35 + 0.6 * noise2(vec2<f32>(t * 0.1, 3.0)));
        let h_scale = 0.96 + 0.08 * breath;
        let h_op = 0.5 + 0.5 * breath;
        let d_orb = (s - vec2<f32>(816.5, 110.5)) / (210.5 * h_scale);
        let r = length(d_orb);
        var ha = 0.0;
        if (r >= 0.38 && r < 0.46) {
            ha = mix(0.0, 0.14, (r - 0.38) / 0.08);
        } else if (r >= 0.46 && r < 0.55) {
            ha = mix(0.14, 0.36, (r - 0.46) / 0.09);
        } else if (r >= 0.55 && r < 0.66) {
            ha = mix(0.36, 0.24, (r - 0.55) / 0.11);
        } else if (r >= 0.66 && r < 0.82) {
            ha = mix(0.24, 0.09, (r - 0.66) / 0.16);
        } else if (r >= 0.82 && r < 1.0) {
            ha = mix(0.09, 0.0, (r - 0.82) / 0.18);
        }
        acc = blend_over(acc, u.col_orb_halo.rgb, ha * h_op);
    }

    // 3. Orb glass (kx-orb-glass: circle at (816.5, 110.0), radius 88.0)
    let c = vec2<f32>(816.5, 110.0);
    let dp = s - c;
    let r_px = length(dp);
    let rn = r_px / 88.0;
    let circle_cov = 1.0 - smoothstep(87.0, 88.5, r_px);

    if (circle_cov > 0.001) {
        // Base radial gradient inside orb glass
        let c_mid = u.col_glass_core.rgb;
        let c_rim = u.col_glass_rim.rgb;
        var gcol = c_mid;
        if (rn < 0.50) {
            gcol = mix(c_mid * 1.15, c_mid, rn / 0.50);
        } else if (rn < 0.74) {
            gcol = mix(c_mid, c_mid * 0.96, (rn - 0.50) / 0.24);
        } else if (rn < 0.90) {
            gcol = mix(c_mid * 0.96, mix(c_mid, c_rim, 0.55), (rn - 0.74) / 0.16);
        } else {
            gcol = mix(mix(c_mid, c_rim, 0.55), c_rim, clamp((rn - 0.90) / 0.10, 0.0, 1.0));
        }

        // Horizontal left-blue / right-violet tint
        let u_x = clamp((dp.x + 88.0) / 176.0, 0.0, 1.0);
        if (u_x < 0.32) {
            let k = 0.30 * (1.0 - u_x / 0.32);
            gcol = mix(gcol, u.col_glass_left.rgb, k);
        } else if (u_x > 0.66) {
            let k = 0.30 * ((u_x - 0.66) / 0.34);
            gcol = mix(gcol, u.col_glass_right.rgb, k);
        }

        // Top-center soft radial glow (50%, 30%)
        let u_pos = (dp + vec2<f32>(88.0, 88.0)) / 176.0;
        let d_top2 = (u_pos - vec2<f32>(0.50, 0.30)) / vec2<f32>(0.40, 0.30);
        let a_top2 = 0.35 * (1.0 - smoothstep(0.0, 0.70, length(d_top2)));
        gcol = mix(gcol, u.col_glass_top.rgb, a_top2);

        // Top-center bright highlight radial (50%, 14%)
        let d_top1 = (u_pos - vec2<f32>(0.50, 0.14)) / vec2<f32>(0.58, 0.34);
        let lt1 = length(d_top1);
        var a_top1 = 0.0;
        if (lt1 < 0.45) {
            a_top1 = mix(0.75, 0.35, lt1 / 0.45);
        } else if (lt1 < 0.75) {
            a_top1 = mix(0.35, 0.0, (lt1 - 0.45) / 0.30);
        }
        gcol = mix(gcol, u.col_glass_top.rgb, a_top1);

        // Inset shadows on left/right/all-around rim
        let rim_in = smoothstep(0.76, 1.0, rn);
        let rim_col = mix(u.col_glass_left.rgb, u.col_glass_right.rgb, smoothstep(-0.35, 0.35, dp.x / 88.0));
        gcol = mix(gcol, rim_col, rim_in * 0.24);

        acc = blend_over(acc, gcol, circle_cov);

        // 4. Orb rotating conic swirl (kx-orb-swirl, 16s rotation, screen-blended, blurred)
        let ring_m = smoothstep(0.42, 0.78, rn) * (1.0 - smoothstep(0.78, 1.0, rn));
        if (ring_m > 0.001) {
            // Clockwise angle from top (0..360 deg), rotated by t / 16.0
            let raw_ang = atan2(dp.x, -dp.y);
            let rot = (t / 16.0) * TAU;
            let deg = fract((raw_ang - rot) / TAU) * 360.0;

            let a_l = 0.55 * smoothstep(0.0, 45.0, deg) * (1.0 - smoothstep(45.0, 105.0, deg));
            let a_r = 0.50 * smoothstep(175.0, 228.0, deg) * (1.0 - smoothstep(228.0, 290.0, deg));
            acc = blend_screen_over(acc, u.col_swirl_left.rgb, a_l * ring_m * circle_cov);
            acc = blend_screen_over(acc, u.col_swirl_right.rgb, a_r * ring_m * circle_cov);
        }
    }

    let dpi = max(u.params.z, 0.5);
    let win_w = u.screen.x / dpi;
    let logical_xy = (u.stage_rect.xy + s * u.screen.z) / dpi;
    let tb_mask = smoothstep(2.5, 9.0, title_edge(logical_xy, win_w));
    return acc * (mask * op * tb_mask);
}

// ============================================================================
// PASS 2: BORDERS GL (exact sampled neon borders for card1, card2, panel1, panel2)
// ============================================================================
struct BorderVert {
    @location(0) pos: vec2<f32>,
    @location(1) ud: vec4<f32>,   // u, d, dir, speed
    @location(2) cfg: vec4<f32>,  // phase, row, seed, glow
    @location(3) w_in: f32,
};

struct BorderOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) ud: vec4<f32>,
    @location(1) cfg: vec4<f32>,
    @location(2) w_in: f32,
    @location(3) stage_y: f32,
};

@vertex
fn vs_border(v: BorderVert) -> BorderOut {
    var out: BorderOut;
    out.pos = stage_to_ndc(v.pos);
    out.ud = v.ud;
    out.cfg = v.cfg;
    out.w_in = v.w_in;
    out.stage_y = v.pos.y;
    return out;
}

fn sample_prof(uu: f32, row: f32, j: f32) -> vec3<f32> {
    let v = (row * 4.0 + j + 0.5) / 16.0;
    return textureSample(t_prof, s_prof, vec2<f32>(fract(uu), v)).rgb;
}

@fragment
fn fs_border(in: BorderOut) -> @location(0) vec4<f32> {
    let t = u.screen.w;
    let op = u.params.y;
    let mask = stage_mask(in.stage_y);
    let uu0 = in.ud.x;
    let d = in.ud.y;
    let dir = in.ud.z;
    let spd = in.ud.w;
    let phase = in.cfg.x;
    let row = in.cfg.y;
    let seed = in.cfg.z;
    let glow_k = in.cfg.w;
    let vw = in.w_in;

    let cs = vec2<f32>(cos(TAU * uu0), sin(TAU * uu0));
    let warp = 0.035 * fbm_bd(cs * 1.25 + vec2<f32>(seed, t * 0.11));
    let uu = uu0 - dir * spd * t + phase + warp;

    let core = sample_prof(uu, row, 0.0);
    let near_c = sample_prof(uu, row, 1.0);
    let inner = sample_prof(uu, row, 2.0);
    let outer = sample_prof(uu, row, 3.0);

    var br = 0.84 + 0.32 * clamp(0.5 + 1.1 * noise2(cs * 1.15 + vec2<f32>(seed * 3.0, t * 0.16)), 0.0, 1.0);
    let wv = pow(0.5 + 0.5 * sin(TAU * (2.0 * uu0 - dir * t * 0.05) + seed), 3.0);
    let lp = smoothstep(0.2, 0.75, dot(core, vec3<f32>(0.3, 0.59, 0.11)));
    br *= 0.84 + wv * (0.18 + 0.62 * lp);

    let lum = dot(core, vec3<f32>(0.3, 0.59, 0.11));
    var core_c = core * br;
    core_c = mix(core_c, vec3<f32>(1.0), clamp(clamp((lum * br - 0.74) / 0.2, 0.0, 1.0) * 0.45, 0.0, 0.85));
    let near_col = near_c * br;

    let a_core = exp(-d * d / (2.0 * 0.5 * 0.5));
    let a_near = 0.92 * exp(-d * d / (2.0 * 1.15 * 1.15));
    let a_line = max(a_core, a_near);

    var glow = vec3<f32>(0.0);
    if (d > 0.0) {
        let dg = max(d - 1.0, 0.0) / 6.0;
        glow = inner * 1.15 * exp(-dg * dg) * (1.0 - smoothstep(0.5 * vw, vw, d));
    } else {
        let dg = max(-d - 1.0, 0.0) / 4.5;
        glow = outer * 1.1 * glow_k * exp(-dg * dg);
    }
    glow *= br;

    let rgb = core_c * a_core + near_col * a_near * (1.0 - a_core) + glow * (1.0 - a_line);
    let m = mask * op;
    let out_rgb = clamp(rgb * m, vec3<f32>(0.0), vec3<f32>(1.0));
    let out_a = clamp(max(a_line, max(rgb.r, max(rgb.g, rgb.b))) * m, 0.0, 1.0);
    return vec4<f32>(out_rgb, out_a);
}

// ============================================================================
// PASS 3: ORB LIGHT (exact port of OrbLight from comparador-keo.js)
// ============================================================================
const ORB_X0: f32 = 500.0;
const ORB_CW: f32 = 630.0;
const ORB_CH: f32 = 261.0;

@vertex
fn vs_orb(@builtin(vertex_index) vi: u32) -> QuadOut {
    var corners = array<vec2<f32>, 4>(
        vec2<f32>(ORB_X0, 0.0),
        vec2<f32>(ORB_X0 + ORB_CW, 0.0),
        vec2<f32>(ORB_X0, ORB_CH),
        vec2<f32>(ORB_X0 + ORB_CW, ORB_CH),
    );
    let s = corners[vi];
    var out: QuadOut;
    out.pos = stage_to_ndc(s);
    out.stage_xy = s;
    return out;
}

fn sample_orb(pos: vec2<f32>) -> vec4<f32> {
    let uv = vec2<f32>((pos.x - ORB_X0) / ORB_CW, pos.y / ORB_CH);
    return textureSampleLevel(t_orb, s_orb, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
}

@fragment
fn fs_orb(in: QuadOut) -> @location(0) vec4<f32> {
    let s = in.stage_xy;
    let u_t = u.screen.w;
    let u_mood = u.params.x;
    let op = u.params.y;
    let mask = stage_mask(s.y);
    if (mask <= 0.001 || op <= 0.001) {
        discard;
    }

    let c = vec2<f32>(AXIS, 110.0);
    let d = s - c;
    let r = length(d);
    let rad = d / max(r, 1.0);
    let tng = vec2<f32>(-rad.y, rad.x);

    let ring_w = smoothstep(66.0, 78.0, r) * (1.0 - smoothstep(124.0, 136.0, r));
    let stem_w = smoothstep(176.0, 196.0, s.y) * (1.0 - smoothstep(30.0, 48.0, abs(s.x - c.x)));
    let fire_w = max(ring_w, stem_w);
    let ring_core = smoothstep(66.0, 78.0, r) * (1.0 - smoothstep(97.0, 106.0, r));
    let move_w = max(ring_core, stem_w);

    var protect = 0.0;
    let q1 = (s - vec2<f32>(720.5, 67.0)) / vec2<f32>(10.0, 27.0);
    protect = max(protect, 1.0 - smoothstep(0.75, 1.3, length(q1)));
    let q2 = (s - vec2<f32>(912.5, 82.0)) / vec2<f32>(10.0, 31.0);
    protect = max(protect, 1.0 - smoothstep(0.75, 1.3, length(q2)));
    let q3 = (s - vec2<f32>(731.0, 92.0)) / vec2<f32>(16.0, 14.0);
    protect = max(protect, 1.0 - smoothstep(0.7, 1.3, length(q3)));
    let q4 = (s - vec2<f32>(902.0, 94.0)) / vec2<f32>(16.0, 14.0);
    protect = max(protect, 1.0 - smoothstep(0.7, 1.3, length(q4)));

    let side = select(1.0, -1.0, s.x < c.x);

    // Rising turbulence (ring + stem)
    let q = vec2<f32>(s.x * 0.032, (s.y + u_t * 14.0) * 0.032);
    let n1 = fbm_orb(q + vec2<f32>(0.0, 3.1));
    let n2 = fbm_orb(q + vec2<f32>(7.7, 1.3));
    let amp = 0.4 + 0.75 * u_mood;

    // Ring motion: ripples climbing both halves, strands sliding, slow breath
    let arc_r = abs(atan2(d.x, -d.y)) * 92.0;
    let e_r = sin(PI * clamp(arc_r / 289.0, 0.0, 1.0));
    let rip_a = 0.5 + 0.7 * clamp(0.5 + 1.2 * fbm_orb(vec2<f32>(u_t * 0.12, side * 3.0 + 1.0)), 0.0, 1.0);
    let rip = e_r * rip_a * (
        1.3 * sin(TAU * (arc_r + u_t * 30.0) / 190.0)
        + 0.5 * sin(TAU * (arc_r + u_t * 44.0) / 150.0 + 1.3)
    );
    let slide = e_r * (0.7 + 0.7 * clamp(0.5 + 1.2 * fbm_orb(vec2<f32>(u_t * 0.1, side * 5.0 + 2.0)), 0.0, 1.0)) * sin(r * 0.22 + u_t * 0.7);
    let breath_r = 0.9 * sin(u_t * 1.35 + 0.6 * noise2(vec2<f32>(u_t * 0.1, 3.0)));
    var disp = move_w * (rad * (n1 * amp + (rip + breath_r) * ring_core) + tng * (n2 * amp * 0.8 + slide * ring_core * side));

    // Arms: slow undulation travelling from each card to the orb
    let stream_w = 1.0 - fire_w;
    let dir = side;
    let u_s = abs(s.x - c.x);
    let e_s = pow(max(sin(PI * clamp((u_s - 92.0) / 190.0, 0.0, 1.0)), 0.0), 1.2);
    let ph_s = TAU * (u_s + u_t * 60.0) / 260.0;
    let amp_s = 3.0 * (0.75 + 0.35 * clamp(0.5 + fbm_orb(vec2<f32>(u_t * 0.07, side * 4.0)), 0.0, 1.0));
    let ev = smoothstep(0.45, 0.9, clamp(0.5 + 1.25 * fbm_orb(vec2<f32>(u_t * 0.045, 3.0 + side * 4.0)), 0.0, 1.0));
    let dy_s = amp_s * sin(ph_s - 1.5708 + side * 0.4)
        + 1.3 * sin(ph_s * 1.3 + 0.13 * (s.y - 98.0) + 1.7)
        + (0.25 + 1.0 * ev) * fbm_orb(vec2<f32>(s.x * 0.018 + dir * u_t * 0.14, s.y * 0.025 + u_t * 0.04 + side * 7.0));
    disp += stream_w * vec2<f32>(
        (0.25 + 0.5 * ev) * fbm_orb(vec2<f32>(s.x * 0.02 + u_t * 0.12 * dir, s.y * 0.03)),
        e_s * dy_s,
    );
    disp *= 1.0 - protect;

    let sp = s - disp;

    // Dual-phase flow map along the ring
    let dp = sp - c;
    let rp = length(dp);
    let thp = atan2(dp.x, -dp.y);
    let sgn = select(1.0, -1.0, thp < 0.0);
    let e_f = sin(PI * clamp(abs(thp) * 92.0 / 289.0, 0.0, 1.0)) * ring_core * (1.0 - protect);
    let energy = 0.75 + 0.5 * clamp(0.5 + 1.1 * fbm_orb(vec2<f32>(u_t * 0.32, sgn * 2.3 + 1.0)), 0.0, 1.0);
    let p_a = fract(u_t / 0.8 + 0.5 * noise2(vec2<f32>(thp * 1.5, rp * 0.04)));
    let p_b = fract(p_a + 0.5);
    let w_b = abs(2.0 * p_a - 1.0);
    let d_max = 0.12 * e_f * energy;
    let sp_a = c + rp * vec2<f32>(sin(thp + sgn * p_a * d_max), -cos(thp + sgn * p_a * d_max));
    let sp_b = c + rp * vec2<f32>(sin(thp + sgn * p_b * d_max), -cos(thp + sgn * p_b * d_max));
    var col = mix(sample_orb(sp_a), sample_orb(sp_b), w_b);

    // 16-tap soft halo around brightest strands
    var halo = vec3<f32>(0.0);
    for (var i = 0; i < 16; i = i + 1) {
        let fi = f32(i);
        let is_outer = i >= 8;
        let is_odd = (i & 1) == 1;
        let a = fi * 1.570796 + select(0.0, 0.785398, is_outer) + select(0.0, 0.3927, is_odd);
        let rr = select(3.5, 7.5, is_outer);
        let w = select(0.6, 0.4, is_outer);
        let base = select(sp_a, sp_b, is_odd);
        let ww = select(1.0 - w_b, w_b, is_odd);
        let o2 = base + vec2<f32>(cos(a), sin(a)) * rr;
        let c2 = sample_orb(o2).rgb;
        halo += 2.0 * ww * w * c2 * smoothstep(0.22, 0.7, dot(c2, vec3<f32>(0.3, 0.59, 0.11)));
    }
    halo /= 8.0;

    // Pointed top vertical seam softening
    let seam_w = (1.0 - smoothstep(2.0, 8.0, abs(s.x - c.x))) * (1.0 - smoothstep(32.0, 50.0, s.y));
    if (seam_w > 0.0) {
        var m = vec3<f32>(0.0);
        for (var i = -3; i <= 3; i = i + 1) {
            m += sample_orb(vec2<f32>(sp.x + f32(i) * 2.0, sp.y)).rgb;
        }
        col = vec4<f32>(mix(col.rgb, m / 7.0, 0.8 * seam_w), col.a);
    }

    // Flickers + travelling stream pulses + climbing ring waves
    let fl = fbm_orb(vec2<f32>(s.x * 0.04, (s.y + u_t * 14.0) * 0.04) + vec2<f32>(11.0, 11.0));
    let ph = u_s + u_t * 60.0;
    let p_len = 220.0;
    let bend = 14.0 * noise2(vec2<f32>(s.y * 0.05, u_t * 0.08 + side * 3.0));
    let pp = (ph + bend) / p_len;
    let cell = floor(pp);
    let fr = pp - cell;
    let k = 0.6 + 0.4 * smoothstep(0.15, 0.85, h2(vec2<f32>(cell, side * 3.1 + 7.0)));
    let pulse = k * pow(max(sin(PI * fr), 0.0), 4.0) * smoothstep(60.0, 110.0, u_s);
    let shim = clamp(0.5 + 0.9 * fbm_orb(vec2<f32>(ph * 0.03, s.y * 0.16 + side * 3.0)), 0.0, 1.0);
    let breathe = 0.93 + 0.1 * clamp(0.5 + fbm_orb(vec2<f32>(u_t * 0.12, side * 2.0)), 0.0, 1.0);
    let sel = 0.45 + 0.55 * clamp(0.5 + 1.2 * noise2(vec2<f32>(s.y * 0.11, cell * 3.7 + side * 5.0)), 0.0, 1.0);
    let pulse_s = pulse * sel;
    let b_s = breathe * (0.94 + 0.12 * shim);

    let th = abs(atan2(d.x, -d.y));
    let arc = th * 92.0 + max(r - 92.0, 0.0) * smoothstep(2.3, 3.0, th);
    let ph_r = arc + u_t * 46.0;
    let side_off = side * 1.9 * sin(PI * clamp(arc / 289.0, 0.0, 1.0));
    var ring_wave = pow(0.5 + 0.5 * sin(ph_r * TAU / 250.0 + side_off + 1.2 * noise2(vec2<f32>(s.y * 0.02, u_t * 0.04))), 3.0)
        + 0.7 * pow(0.5 + 0.5 * sin((arc + u_t * 78.0) * TAU / 140.0 + 2.1 + side_off * 0.7), 4.0);
    ring_wave = min(ring_wave, 1.3);
    let breath = 0.5 + 0.5 * sin(u_t * 1.35 + 0.6 * noise2(vec2<f32>(u_t * 0.1, 3.0)));
    let b_r = (0.9 + 0.2 * clamp(0.5 + 0.9 * fl, 0.0, 1.0)) * (0.92 + 0.16 * breath);
    let b = mix(b_s, b_r, fire_w);

    let l = dot(col.rgb, vec3<f32>(0.3, 0.59, 0.11));
    let focus = smoothstep(0.16, 0.62, l);
    let swell = 0.7 + 0.65 * clamp(0.5 + 1.1 * fbm_orb(vec2<f32>(u_t * 0.32, side * 2.3 + 1.0)), 0.0, 1.0);
    var lit = (stream_w * pulse_s + fire_w * ring_wave) * swell * (1.0 - 0.55 * protect);
    lit *= 1.0 - 0.8 * (1.0 - smoothstep(0.0, 14.0, abs(s.x - c.x))) * (1.0 - smoothstep(30.0, 52.0, s.y));

    var o = col.rgb * b * (1.0 + 3.0 * lit * focus);
    o += halo * lit * (2.0 * stream_w + 1.6 * fire_w);
    o += vec3<f32>(0.85, 0.9, 1.0) * l * focus * lit * 0.4;

    let mx = max(o.r, max(o.g, o.b));
    if (mx > 0.88) {
        let k2 = (0.88 + (mx - 0.88) / (1.0 + 1.3 * (mx - 0.88))) / mx;
        o *= k2;
    }
    o = clamp(o, vec3<f32>(0.0), vec3<f32>(1.0)) * (mask * op);
    return vec4<f32>(o, max(o.r, max(o.g, o.b)));
}

// ============================================================================
// PASS 4: ENERGY FIBRES + BLOOM (#kx-fx + #kx-fxGlow from comparador-keo.js)
// ============================================================================
struct EnergyVert {
    @location(0) pos: vec2<f32>,
    @location(1) mid_col: vec4<f32>,
    @location(2) core_col: vec4<f32>,
    @location(3) geom: vec4<f32>, // dist_px, w_mid, w_core, bloom_gain
};

struct EnergyOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) mid_col: vec4<f32>,
    @location(1) core_col: vec4<f32>,
    @location(2) geom: vec4<f32>,
    @location(3) stage_y: f32,
};

@vertex
fn vs_energy(v: EnergyVert) -> EnergyOut {
    var out: EnergyOut;
    out.pos = stage_to_ndc(v.pos);
    out.mid_col = v.mid_col;
    out.core_col = v.core_col;
    out.geom = v.geom;
    out.stage_y = v.pos.y;
    return out;
}

@fragment
fn fs_energy(in: EnergyOut) -> @location(0) vec4<f32> {
    let op = u.params.y;
    let mask = stage_mask(in.stage_y);
    if (mask <= 0.001 || op <= 0.001) {
        discard;
    }
    let d = abs(in.geom.x);
    let w_mid = max(in.geom.y, 0.35);
    let w_core = max(in.geom.z, 0.25);
    let bloom_gain = in.geom.w;

    let a_mid = exp(-(d * d) / (0.36 * w_mid * w_mid));
    let a_core = exp(-(d * d) / (0.36 * w_core * w_core));
    let a_bloom = exp(-(d * d) / (2.0 * 3.8 * 3.8)) * bloom_gain;

    var rgb = in.mid_col.rgb * (in.mid_col.a * (a_mid + 0.55 * a_bloom))
            + in.core_col.rgb * (in.core_col.a * a_core);
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * (mask * op);
    return vec4<f32>(rgb, max(rgb.r, max(rgb.g, rgb.b)));
}

// The chassis' slanted shoulder between dx 414 and 462 is curved, not straight: its top in 4 px
// steps, measured on the dock atlas (half coverage). A straight line left an unshaded sliver.
fn dock_shoulder_y(dx: f32) -> f32 {
    var t = array<f32, 13>(159.0, 162.0, 166.0, 170.0, 175.0, 180.0, 185.0, 189.0, 193.0, 196.0, 199.0, 200.5, 201.0);
    let f = clamp((dx - 414.0) / 4.0, 0.0, 12.0);
    let i = min(u32(f), 11u);
    return mix(t[i], t[i + 1u], f - f32(i));
}

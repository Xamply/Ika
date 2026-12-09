// Gestor de Instancia: the Minecraft island under the plates, its sea, campfire and fireflies
// (manager-world.worker.js of the WebView2 launcher) and the four holographic plates
// (manager-plates.js). The island and every plate are baked from those very scenes
// (tools/gestor-island.cjs); what moves is done here: the sea, the fire, the fireflies, the light
// running along the plates' edges and their floating.
//
// Positions are in the 1000x1000 plate square of the legacy design; u.square maps it to pixels.
// The target is gamma space, as the browser blended; colours are premultiplied.

struct U {
    square: vec4<f32>,     // x px, y px, size px, time s
    screen: vec4<f32>,     // target w px, h px, opacity, island fade-in
    lift: vec4<f32>,       // per plate: floating + chosen/hover lift, plate units
    offs: vec4<f32>,       // per plate: offset of gradient A (halos and lines), 0..100
    offs2: vec4<f32>,      // per plate: offset of gradient C, 0..100
    state: vec4<f32>,      // veil: opacity, section top px, section bottom px, -
    region: vec4<f32>,     // island bake region: x0, y0, x1, y1 (plate units)
    vp0: vec4<f32>,
    vp1: vec4<f32>,
    vp2: vec4<f32>,
    vp3: vec4<f32>,
    view: vec4<f32>,       // water view vector, shore mask extent
    dock: vec4<f32>,       // dock scale (logical), points per pixel, -, -
    lights: array<vec4<f32>, 8>,
};

@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var t_island: texture_2d<f32>;
@group(0) @binding(2) var t_face: texture_2d_array<f32>;
@group(0) @binding(3) var t_glow: texture_2d_array<f32>;
@group(0) @binding(4) var t_grad: texture_2d<f32>;
@group(0) @binding(5) var s_lin: sampler;

const HALF_W: f32 = 392.0;
const HALF_H: f32 = 96.0;
// the baked box of every plate (PLATE_BOX of tools/gestor-island.cjs)
const BOX_X0: f32 = -60.0;
const BOX_X1: f32 = 1060.0;
const BOX_UP: f32 = 290.0;
const BOX_DOWN: f32 = 330.0;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) p: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) id: u32,
    @location(3) w: vec3<f32>,   // the flames: world position
};

fn to_clip(p: vec2<f32>) -> vec4<f32> {
    let px = u.square.xy + p * (u.square.z / 1000.0);
    return vec4<f32>(px.x / u.screen.x * 2.0 - 1.0, 1.0 - px.y / u.screen.y * 2.0, 0.0, 1.0);
}

// The top of the dock's silhouette at x, as dock::top_canvas_y: the island and its sea go
// behind the dock, never over it.
fn below_dock(frag: vec2<f32>) -> bool {
    let ppp = max(u.dock.y, 0.01);
    let xy = frag / ppp;
    let win_w = u.screen.x / ppp;
    let win_h = u.screen.y / ppp;
    let s = max(u.dock.x, 0.001);
    let dx = abs(xy.x - win_w * 0.5) / s;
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
    return xy.y > win_h - (340.0 - cy) * s;
}

fn corner(i: u32) -> vec2<f32> {
    return vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
}

fn hs(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn ns(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hs(i), hs(i + vec2<f32>(1.0, 0.0)), f.x), mix(hs(i + vec2<f32>(0.0, 1.0)), hs(i + vec2<f32>(1.0, 1.0)), f.x), f.y);
}

fn vp() -> mat4x4<f32> {
    return mat4x4<f32>(u.vp0, u.vp1, u.vp2, u.vp3);
}

// ACES, saturation and the cold/warm tints of the worker's grading pass, then sRGB.
fn grade(lin: vec3<f32>) -> vec3<f32> {
    let x = lin * 0.95;
    var c = clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    let l = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    c = mix(vec3<f32>(l), c, 1.35);
    c = (c - 0.5) * 1.1 + 0.5;
    c += vec3<f32>(0.0, 0.005, 0.02) * smoothstep(0.4, 1.0, l);
    c += vec3<f32>(-0.012, 0.004, 0.05) * (1.0 - smoothstep(0.0, 0.45, l)) * smoothstep(0.0, 0.05, l);
    return pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
}

// ======================= island =======================
@vertex
fn vs_island(@builtin(vertex_index) vi: u32) -> VOut {
    let c = corner(vi);
    var o: VOut;
    o.p = mix(u.region.xy, u.region.zw, c);
    o.pos = to_clip(o.p);
    o.uv = c;
    o.id = 0u;
    return o;
}

@fragment
fn fs_island(in: VOut) -> @location(0) vec4<f32> {
    if (below_dock(in.pos.xy)) {
        discard;
    }
    let island = textureSampleLevel(t_island, s_lin, in.uv, 0.0);
    return island * (u.screen.z * u.screen.w);
}

// ======================= campfire + fireflies =======================
struct Fx {
    @location(0) a: vec4<f32>,  // flame: bottom corner world xyz, 0 | firefly: world xyz, 1
    @location(1) b: vec4<f32>,  // flame: top corner world xyz | firefly: phase
};

fn project(w: vec3<f32>) -> vec2<f32> {
    let c = vp() * vec4<f32>(w, 1.0);
    return mix(u.region.xy, u.region.zw, vec2<f32>(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5));
}

// The campfire's four logs (manager-world.worker.js: a group scaled 1.6 at the fire's block),
// in world units, as min and max corners.
fn log_box(i: u32, centre: vec3<f32>) -> array<vec3<f32>, 2> {
    var size = vec3<f32>(1.0, 0.26, 0.26);
    var pos = vec3<f32>(0.0, 0.13, -0.3);
    if (i == 1u) {
        pos = vec3<f32>(0.0, 0.13, 0.3);
    } else if (i == 2u) {
        size = vec3<f32>(0.26, 0.26, 1.0);
        pos = vec3<f32>(-0.3, 0.39, 0.0);
    } else if (i == 3u) {
        size = vec3<f32>(0.26, 0.26, 1.0);
        pos = vec3<f32>(0.3, 0.39, 0.0);
    }
    let c = centre + pos * 1.6;
    return array<vec3<f32>, 2>(c - size * 0.8, c + size * 0.8);
}

// Whether a point of a flame is hidden by a log, looking from the (orthographic) camera.
fn behind_logs(w: vec3<f32>) -> bool {
    let m = vp();
    let to_cam = -normalize(vec3<f32>(m[0].z, m[1].z, m[2].z));
    // the fire's block: the flames stand 0.78 x 1.6 above it, crossed on its centre
    let centre = vec3<f32>(10.5, 9.0, 10.5);
    for (var i = 0u; i < 4u; i++) {
        let b = log_box(i, centre);
        let inv = 1.0 / to_cam;
        let t0 = (b[0] - w) * inv;
        let t1 = (b[1] - w) * inv;
        let lo = min(t0, t1);
        let hi = max(t0, t1);
        let near = max(max(lo.x, lo.y), lo.z);
        let far = min(min(hi.x, hi.y), hi.z);
        if (far >= max(near, 0.0)) {
            return true;
        }
    }
    return false;
}
@vertex
fn vs_fx(@builtin(vertex_index) vi: u32, f: Fx) -> VOut {
    let t = u.square.w;
    let c = corner(vi);
    var o: VOut;
    if (f.a.w < 0.5) {
        let w = vec3<f32>(mix(f.a.x, f.b.x, c.x), mix(f.b.y, f.a.y, c.y), mix(f.a.z, f.b.z, c.x));
        o.p = project(w);
        o.w = w;
        o.uv = vec2<f32>(c.x, 1.0 - c.y);
        o.id = 0u;
    } else {
        let ph = f.b.x;
        let w = f.a.xyz + vec3<f32>(sin(t * 0.3 + ph) * 0.8, sin(t * 0.5 + ph * 2.0) * 0.5, cos(t * 0.25 + ph) * 0.8);
        // PointsMaterial size .32 in world units (orthographic camera)
        let unit = length(project(vec3<f32>(0.0, 1.0, 0.0)) - project(vec3<f32>(0.0)));
        o.p = project(w) + (c - 0.5) * 0.32 * unit;
        o.uv = c;
        o.id = 1u;
    }
    o.pos = to_clip(o.p);
    return o;
}

@fragment
fn fs_fx(in: VOut) -> @location(0) vec4<f32> {
    if (below_dock(in.pos.xy)) {
        discard;
    }
    let t = u.square.w;
    let k = u.screen.z * u.screen.w;
    if (in.id == 0u) {
        // the legacy scene drew the flames depth-tested: the logs in front hide their bottom
        if (behind_logs(in.w)) {
            discard;
        }
        let p = (floor(in.uv * 16.0) + 0.5) / 16.0;
        let n = ns(vec2<f32>(p.x * 5.0, p.y * 3.5 - t * 2.6)) * 0.6 + ns(vec2<f32>(p.x * 11.0, p.y * 7.0 - t * 4.1)) * 0.4;
        let f = (1.0 - p.y) * 1.75 - abs(p.x - 0.5) * 2.1 - n * 0.55;
        if (f < 0.06) {
            discard;
        }
        var c = mix(vec3<f32>(1.0, 0.22, 0.02), vec3<f32>(1.0, 0.62, 0.08), smoothstep(0.06, 0.28, f));
        c = mix(c, vec3<f32>(1.0, 0.85, 0.35), smoothstep(0.45, 0.75, f));
        return vec4<f32>(grade(c * 1.45), 1.0) * k;
    }
    let d = length(in.uv - 0.5) * 2.0;
    var a = 0.0;
    if (d < 0.3) {
        a = mix(1.0, 0.35, d / 0.3);
    } else if (d < 1.0) {
        a = mix(0.35, 0.0, (d - 0.3) / 0.7);
    }
    // additive, as the worker blends them
    return vec4<f32>(grade(vec3<f32>(2.0, 1.4, 0.6)) * a * k, 0.0);
}

// ======================= plates =======================
fn plate_y(i: u32) -> f32 {
    return 225.0 + f32(i) * 125.0;
}

@vertex
fn vs_plate(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VOut {
    let i = 3u - ii; // drawn bottom to top
    let c = corner(vi);
    let y = plate_y(i);
    var o: VOut;
    let p = vec2<f32>(mix(BOX_X0, BOX_X1, c.x), mix(y - BOX_UP, y + BOX_DOWN, c.y));
    o.pos = to_clip(p + vec2<f32>(0.0, u.lift[i]));
    o.p = p - vec2<f32>(500.0, y);
    o.uv = c;
    o.id = i;
    return o;
}

// Gradient `row` of plate i (A = 0, C = 1) at t (repeating).
fn grad(i: u32, row: u32, t: f32) -> vec4<f32> {
    let v = (f32(i * 2u + row) + 0.5) / 8.0;
    let c = textureSampleLevel(t_grad, s_lin, vec2<f32>(fract(t), v), 0.0);
    return c;
}

fn glow_c(i: u32) -> vec3<f32> {
    switch i {
        case 0u: { return vec3<f32>(0.490, 1.0, 0.165); }
        case 1u: { return vec3<f32>(1.0, 0.231, 0.184); }
        case 2u: { return vec3<f32>(0.541, 0.173, 1.0); }
        default: { return vec3<f32>(0.361, 0.824, 1.0); }
    }
}

fn edge_c(i: u32) -> vec3<f32> {
    switch i {
        case 0u: { return vec3<f32>(0.831, 1.0, 0.541); }
        case 1u: { return vec3<f32>(1.0, 0.604, 0.235); }
        case 2u: { return vec3<f32>(0.184, 0.420, 1.0); }
        default: { return vec3<f32>(0.749, 0.941, 1.0); }
    }
}

// A plate is two draws, as its SVG layers: the face over what is below (premultiplied), then
// its edges with mix-blend-mode screen.
@fragment
fn fs_face(in: VOut) -> @location(0) vec4<f32> {
    if (below_dock(in.pos.xy)) {
        discard;
    }
    return textureSampleLevel(t_face, s_lin, in.uv, i32(in.id), 0.0) * u.screen.z;
}

@fragment
fn fs_light(in: VOut) -> @location(0) vec4<f32> {
    if (below_dock(in.pos.xy)) {
        discard;
    }
    let i = in.id;
    let layer = i32(min(i, 1u));
    let g = textureSampleLevel(t_glow, s_lin, in.uv, layer, 0.0);
    let lip = g.a;
    // where the pixel is in the plate's own square (the SVG rect's 0..100 space): towards B, towards F
    let p = in.p;
    let a = (p.x / HALF_W - p.y / HALF_H) * 50.0 + 50.0;
    let b = (p.x / HALF_W + p.y / HALF_H) * 50.0 + 50.0;
    // gradient A runs (0,0) -> (100,100), moved by translate(o o); gradient C (0,0) -> (100,0)
    let ga = grad(i, 0u, (a + b - 2.0 * u.offs[i]) / 200.0);
    let gc = grad(i, 1u, (a - u.offs2[i]) / 100.0);
    var light = ga.rgb * ga.a * g.r + gc.rgb * gc.a * g.g + glow_c(i) * g.b + edge_c(i) * lip;
    light = clamp(light, vec3<f32>(0.0), vec3<f32>(1.0)) * u.screen.z;
    return vec4<f32>(light, max(light.r, max(light.g, light.b)));
}

// ======================= energy waves on the front edges =======================
// manager-plates.js wavesGl: 5 waves per plate along its front V, each a ribbon of 301 points,
// a glow (width 4-5, blur 4, opacity .6) and a core (width 1.6-2, blur .9, opacity .55), only inside
// the plate's rhombus, screened over the plates. Here the points are computed per vertex.
struct Wave {
    @location(0) a: vec4<f32>,  // plate, k, drift, base
    @location(1) b: vec4<f32>,  // amp, fine, jag, spike
    @location(2) c: vec4<f32>,  // speed, ph, half width, blur
    @location(3) col: vec4<f32>, // rgb, layer opacity
    @location(4) s0: vec4<f32>, // the ten stop opacities
    @location(5) s1: vec4<f32>,
    @location(6) s2: vec4<f32>,
};

struct WOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) across: f32,
    @location(2) @interpolate(flat) w: vec4<f32>,   // rgb, opacity
    @location(3) alpha: f32,
    @location(4) @interpolate(flat) hb: vec2<f32>,  // half width, blur
    @location(5) @interpolate(flat) py: f32,
};

fn h1(n: f32) -> f32 {
    let s = sin(n * 127.1 + 311.7) * 43758.5453;
    return s - floor(s);
}

fn vn(x: f32) -> f32 {
    let i = floor(x);
    let f = x - i;
    let uu = f * f * (3.0 - 2.0 * f);
    return h1(i) + (h1(i + 1.0) - h1(i)) * uu;
}

fn wave_pt(w: Wave, j: f32, t: f32) -> vec2<f32> {
    let py = plate_y(u32(w.a.x));
    let l = vec2<f32>(500.0 - HALF_W, py);
    let f = vec2<f32>(500.0, py + HALF_H);
    let r = vec2<f32>(500.0 + HALF_W, py);
    let uu = j / 300.0;
    var p: vec2<f32>;
    if (uu < 0.5) {
        p = mix(l, f, uu * 2.0);
    } else {
        p = mix(f, r, (uu - 0.5) * 2.0);
    }
    let span = 2.0 * HALF_H * (1.0 - abs(2.0 * uu - 1.0));
    let tt = t * w.c.x;
    let fine = w.b.y;
    let jag = w.b.z;
    let ph = w.c.y;
    var n = vn(j * fine + tt + ph) * 0.5 + vn(j * fine * 2.6 - tt * 1.3 + ph * 3.0) * 0.35 * jag + vn(j * fine * 5.5 + tt * 0.8 + ph * 7.0) * 0.2 * jag;
    let bump = vn(j * 0.06 + tt * 0.4 + ph * 5.0);
    let sp = max(0.0, bump - 0.6) / 0.4;
    n += sp * sp * w.b.w;
    return vec2<f32>(p.x, p.y - min(span * 0.5, w.a.w + w.b.x * n));
}

fn stop_a(w: Wave, k: i32) -> f32 {
    let all = array<f32, 12>(w.s0.x, w.s0.y, w.s0.z, w.s0.w, w.s1.x, w.s1.y, w.s1.z, w.s1.w, w.s2.x, w.s2.y, 0.0, 0.0);
    return all[clamp(k, 0, 9)];
}

// What waveGradient paints at x: the stops reflected every 60% of the plate, moving at `drift`.
fn wave_alpha(w: Wave, x: f32, t: f32) -> f32 {
    let lx = 500.0 - HALF_W;
    let period = 2.0 * HALF_W * 0.6;
    var q = ((x - lx - t * w.a.z) / period) % 2.0;
    q = (q + 2.0) % 2.0;
    if (q > 1.0) {
        q = 2.0 - q;
    }
    let s = q * 9.0;
    let k = min(8.0, floor(s));
    return mix(stop_a(w, i32(k)), stop_a(w, i32(k) + 1), s - k);
}

@vertex
fn vs_wave(@builtin(vertex_index) vi: u32, w: Wave) -> WOut {
    let t = u.square.w;
    let j = f32(vi / 2u);
    let side = select(-1.0, 1.0, (vi & 1u) == 1u);
    let p = wave_pt(w, j, t);
    let a = wave_pt(w, max(j - 1.0, 0.0), t);
    let b = wave_pt(w, min(j + 1.0, 300.0), t);
    var d1 = normalize(select(p - a, b - p, j < 0.5));
    var d2 = normalize(select(b - p, p - a, j > 299.5));
    var tg = d1 + d2;
    if (length(tg) < 1e-4) {
        tg = d1;
    }
    tg = normalize(tg);
    let m = 1.0 / max(0.5, dot(tg, d1));
    let reach = w.c.z + 3.0 * w.c.w + 1.0;
    let nrm = vec2<f32>(-tg.y, tg.x) * m;
    let at = p + nrm * side * reach;
    let i = u32(w.a.x);
    var o: WOut;
    o.pos = to_clip(at + vec2<f32>(0.0, u.lift[i]));
    o.at = at;
    o.across = side * reach;
    o.w = w.col;
    o.alpha = wave_alpha(w, p.x, t);
    o.hb = w.c.zw;
    o.py = plate_y(i);
    return o;
}

// erf (Abramowitz-Stegun 7.1.26)
fn erf(x: f32) -> f32 {
    let s = sign(x);
    let a = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let y = 1.0 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-a * a);
    return s * y;
}

@fragment
fn fs_wave(in: WOut) -> @location(0) vec4<f32> {
    let h = in.hb.x;
    let s = max(in.hb.y, 0.3) * 1.41421356;
    let cov = 0.5 * (erf((h - in.across) / s) + erf((h + in.across) / s));
    // only inside the plate's rhombus, with a soft pixel at its edge
    let q = abs(in.at - vec2<f32>(500.0, in.py)) / vec2<f32>(HALF_W, HALF_H);
    let inside = clamp((1.0 - q.x - q.y) * 94.97 * (u.square.z / 1000.0) + 0.5, 0.0, 1.0);
    let a = clamp(in.alpha * in.w.a * cov * inside, 0.0, 1.0) * u.screen.z;
    let c = in.w.rgb * a;
    return vec4<f32>(c, a);
}


// ======================= stars =======================
// 90 dots #aab4ff behind the plates (rng(7) of manager-plates.js): cx, cy, r, opacity.
@vertex
fn vs_star(@builtin(vertex_index) vi: u32, @location(0) s: vec4<f32>) -> WOut {
    let c = corner(vi) * 2.0 - 1.0;
    let reach = s.z + 1000.0 / u.square.z;
    var o: WOut;
    o.at = c * reach;
    o.pos = to_clip(s.xy + o.at);
    o.across = s.z;
    o.w = vec4<f32>(0.667, 0.706, 1.0, s.w);
    o.alpha = 1.0;
    o.hb = vec2<f32>(0.0);
    o.py = 0.0;
    return o;
}

@fragment
fn fs_star(in: WOut) -> @location(0) vec4<f32> {
    let px = 1000.0 / u.square.z;
    let cov = clamp((in.across - length(in.at)) / px + 0.5, 0.0, 1.0);
    let a = cov * in.w.a * u.screen.z;
    return vec4<f32>(in.w.rgb * a, a);
}

// ======================= atmosphere =======================
// .mgr-atmo-veil: the wallpaper's tone (the middle value, rgb(16,18,34), when it cannot be read),
// lighter above and deeper below, over the whole section, faded out radially from the plates.
@vertex
fn vs_veil(@builtin(vertex_index) vi: u32) -> VOut {
    let c = corner(vi);
    var o: VOut;
    o.pos = vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    o.p = c * u.screen.xy;
    o.uv = c;
    o.id = 0u;
    return o;
}

@fragment
fn fs_veil(in: VOut) -> @location(0) vec4<f32> {
    if (below_dock(in.pos.xy)) {
        discard;
    }
    let size = u.square.z;
    let centre = vec2<f32>(u.square.x + size * 0.5, u.square.y + size * 0.52);
    let reach = size * 0.44 * 1.55;
    let r = length(in.p - centre) / reach;
    // the --atmo-fade stops
    let xs = array<f32, 10>(0.0, 0.5, 0.58, 0.66, 0.74, 0.82, 0.89, 0.95, 1.0, 2.0);
    let ys = array<f32, 10>(1.0, 1.0, 0.9, 0.72, 0.5, 0.29, 0.13, 0.04, 0.0, 0.0);
    var fade = 0.0;
    for (var i = 0; i < 9; i++) {
        if (r >= xs[i] && r < xs[i + 1]) {
            fade = mix(ys[i], ys[i + 1], (r - xs[i]) / (xs[i + 1] - xs[i]));
        }
    }
    let top = u.state.y;
    let bottom = u.state.z;
    let fy = clamp((in.p.y - top) / max(bottom - top, 1.0), 0.0, 1.0);
    let tone = vec3<f32>(16.0, 18.0, 34.0) / 255.0;
    var c: vec3<f32>;
    if (fy < 0.42) {
        c = mix(mix(tone, vec3<f32>(1.0), 0.14), tone, fy / 0.42);
    } else {
        c = mix(tone, tone * 0.68, (fy - 0.42) / 0.58);
    }
    let inside = step(top, in.p.y) * step(in.p.y, bottom);
    let a = fade * u.state.x * u.screen.z * inside;
    return vec4<f32>(c * a, a);
}

// ======================= shade =======================
// The Comparador's backdrop (.view-cmp-container::before): the wallpaper darkened, more towards
// the bottom, with a faint tint at the top centre; it leaves the titlebar notch and the dock clear.
fn shade_title_edge(xy: vec2<f32>, width: f32) -> f32 {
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

@fragment
fn fs_shade(in: VOut) -> @location(0) vec4<f32> {
    let ppp = max(u.dock.y, 0.5);
    let win_w = u.screen.x / ppp;
    let win_h = u.screen.y / ppp;
    let xy = in.pos.xy / ppp;
    let top_m = smoothstep(0.5, 2.2, shade_title_edge(xy, win_w));
    let s = max(u.dock.x, 0.001);
    let dx = abs(xy.x - win_w * 0.5) / s;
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
    let dock_y = win_h - (340.0 - cy) * s + 1.0;
    let bot_m = 1.0 - smoothstep(dock_y - 1.5, dock_y + 1.0, xy.y);
    let mask = top_m * bot_m * u.screen.z;
    if (mask <= 0.001) {
        discard;
    }
    let fy = clamp(xy.y / max(win_h, 1.0), 0.0, 1.0);
    var rgb = vec3<f32>(4.0, 5.0, 20.0) / 255.0;
    var a = 0.35;
    if (fy < 0.28) {
        a = mix(0.35, 0.62, fy / 0.28);
    } else if (fy < 0.55) {
        let k = (fy - 0.28) / 0.27;
        rgb = mix(rgb, vec3<f32>(3.0, 4.0, 16.0) / 255.0, k);
        a = mix(0.62, 0.80, k);
    } else {
        rgb = vec3<f32>(3.0, 4.0, 16.0) / 255.0;
        a = mix(0.80, 0.86, (fy - 0.55) / 0.45);
    }
    let spot_d = length((in.uv - vec2<f32>(0.5, 0.16)) / vec2<f32>(0.34, 0.30));
    let spot_a = 0.05 * clamp(1.0 - spot_d / 0.70, 0.0, 1.0);
    let spot_rgb = vec3<f32>(6.0, 6.0, 22.0) / 255.0;
    let out_rgb = spot_rgb * spot_a + rgb * a * (1.0 - spot_a);
    let out_a = spot_a + a * (1.0 - spot_a);
    return vec4<f32>(out_rgb * mask, clamp(out_a * mask, 0.0, 1.0));
}
// The chassis' slanted shoulder between dx 414 and 462 is curved, not straight: its top in 4 px
// steps, measured on the dock atlas (half coverage). A straight line left an unshaded sliver.
fn dock_shoulder_y(dx: f32) -> f32 {
    var t = array<f32, 13>(159.0, 162.0, 166.0, 170.0, 175.0, 180.0, 185.0, 189.0, 193.0, 196.0, 199.0, 200.5, 201.0);
    let f = clamp((dx - 414.0) / 4.0, 0.0, 12.0);
    let i = min(u32(f), 11u);
    return mix(t[i], t[i + 1u], f - f32(i));
}

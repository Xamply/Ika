struct TubeLayers {
    panel: vec4<f32>,
    flash: vec4<f32>,
    beam: vec4<f32>,
    dot: vec4<f32>,
    motion: vec4<f32>,
    poly: array<vec4<f32>, 3>,
};

struct PlayFrame {
    layers: array<vec4<f32>, 4>,
    impact: vec4<f32>,
    beams: vec4<f32>,
    telemetry: vec4<f32>,
}

struct Params {
    screen: vec4<f32>, // window size, source aspect, DPI scale
    frame: vec4<f32>,  // atlas rectangle in texels
    button: vec4<f32>, // client rectangle in pixels
    glass: vec4<f32>,  // backdrop panel in pixels
    state: vec4<f32>,  // blur, hover, pressed, point sampling
    glyphs: array<vec4<u32>, 8>,
    motion: array<vec4<f32>, 8>,
    next_button: vec4<f32>,
    next_state: vec4<f32>,
    next_glyphs: array<vec4<u32>, 8>,
    title_phase: vec4<f32>, // SVG offsets, window controls visible, notifications open
    title_nav: vec4<f32>, // glider offset, glider width, nav width, selected tab
    title_tabs: array<vec4<f32>, 5>,
    title_tints: array<vec4<f32>, 2>,
    title_glows: array<vec4<f32>, 2>,
    title_opacity: array<vec4<f32>, 2>,
    title_controls: vec4<f32>,
    monitor_rect: vec4<f32>, // left, top, width, height
    monitor_view: vec4<f32>, // scroll, first buffered row, backdrop fade, message
    monitor_crt: TubeLayers,
    monitor_ui: vec4<f32>,
    monitor_rows: array<vec4<u32>, 16>,
    dock_view: vec4<f32>,
    dock_phase: vec4<f32>,
    dock_play: vec4<f32>,
    dock_tip: vec4<f32>,
    dock_hot: array<vec4<f32>, 4>,
    dock_scale: array<vec4<f32>, 2>,
    dock_fx: vec4<f32>,
    dock_pulse: vec4<f32>,
    dock_label: vec4<f32>,
    play: PlayFrame,
    audio_bar_view: vec4<f32>,
    audio_bands: array<vec4<f32>, 9>,
    wall_rect: vec4<f32>,
    wall_crt: TubeLayers,
    wall_fade: vec4<f32>,
    wall_state: vec4<f32>,
    wall_grid: vec4<f32>,
    wall_ui: vec4<u32>,
    wall_catalog: vec4<u32>,
    wall_details: vec4<u32>,
    wall_glows: vec4<u32>,
    wall_sources: vec4<u32>,
    wall_scrollbar: vec4<f32>,
    wall_fx: array<vec4<f32>, 4>, // [t, on, glow, -], [ember, seed], reserved
    home_view: vec4<f32>,
    home_state: vec4<f32>,
    home_toolbar: vec4<f32>, // filter left and width, create icon motion and tint
    home_toolbar_view: vec4<f32>, // center, scale, bleed
    home_toolbar_rects: array<vec4<f32>, 6>,
    home_phase: vec4<f32>, // status clock, create border phase, active filter, reserved
    theme: array<vec4<f32>, 2>,
    home_rects: array<vec4<f32>, 5>,
    home_images: array<vec4<u32>, 5>,
    home_controls: array<vec4<f32>, 10>, // arrows, section change, toolbar hover, search reveal, side card hover, icon clocks, icon pose weights, selected card hover
    home_text: array<HomeText, 18>,
    wall_rows: array<vec4<u32>, 146>,
    wall_words: array<vec4<u32>, 292>,
    wall_advances: array<vec4<u32>, 292>,
    wall_sizes: array<vec4<u32>, 8>,
    skwd_meta: vec4<u32>,
    skwd_chrome: vec4<u32>,
    skwd_fx: vec4<f32>,
    skwd_bar: array<vec4<f32>, 28>,
    skwd_rects: array<vec4<f32>, 42>,
    skwd_poses: array<vec4<f32>, 42>,
    skwd_art: array<vec4<u32>, 42>,
};

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;
@group(0) @binding(3) var effect_masks: texture_2d_array<f32>;
@group(0) @binding(7) var outgoing_wallpaper: texture_2d<f32>;
@group(0) @binding(13) var glass_blurred: texture_2d<f32>;
// Wallpaper transition maps from bridge/wallfx.py (numbers, not colours).
@group(0) @binding(14) var fx_field: texture_2d<f32>;
@group(0) @binding(15) var fx_line: texture_2d<f32>;

@vertex
fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn sample_frame(uv: vec2<f32>, sharp: bool, lod: f32) -> vec3<f32> {
    let dims = vec2<f32>(textureDimensions(atlas));
    let xy = p.frame.xy + clamp(uv * p.frame.zw, vec2(0.5), p.frame.zw - 0.5);
    if sharp {
        let texel = textureLoad(atlas, vec2<i32>(floor(xy)), 0);
        return texel.rgb * texel.a;
    }
    let texel = textureSampleLevel(atlas, smooth_sampler, xy / dims, lod);
    return texel.rgb * texel.a;
}

fn effect_mask(uv: vec2<f32>, layer: i32) -> vec2<f32> {
    return textureSampleLevel(effect_masks, smooth_sampler, uv, layer, 0.0).rg;
}

fn shake(uv: vec2<f32>, layer: i32, amount: f32) -> vec2<f32> {
    return uv + (effect_mask(uv, layer) - 127.0 / 255.0) * (2.0 * amount);
}

fn shimmer(uv: vec2<f32>, mask_id: i32, controls: vec4<f32>, t: f32) -> f32 {
    let angle = 1.57079632679 - controls.x;
    let line = dot(uv, vec2(cos(angle), -sin(angle)));
    let phase = fract((line + t * controls.y) / controls.z) * controls.z;
    let gradient = smoothstep(0.08, 0.51, phase) * (1.0 - smoothstep(0.51, 0.92, phase));
    return gradient * gradient * effect_mask(uv, mask_id).x * controls.w;
}

fn hash(x: vec2<f32>) -> f32 {
    let s = fract(vec3(x.xyx) * 0.1031);
    let q = s + dot(s, s.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn mote(grid: vec2<f32>, t: f32, density: f32, radius: f32) -> f32 {
    let cell = floor(grid);
    let seed = hash(cell);
    if seed > density { return 0.0; }
    let phase = hash(cell + 31.4) * 6.2831853;
    let center = vec2(0.5) + sin(vec2(t * 0.76 + phase, t * 0.51 + phase * 1.71)) * 0.24;
    let distance = length(fract(grid) - center) / (radius * (0.55 + hash(cell + 6.2)));
    let opacity = 0.45 + sin(t * (2.4 + seed) + phase) * 0.39;
    return (1.0 - smoothstep(0.0, 1.0, distance)) * opacity;
}

fn chisa(uv: vec2<f32>, lod: f32) -> vec3<f32> {
    let t = p.motion[2].z;
    let shake_amount = p.motion[0];

    // Walk backwards through the displacement chain to sample the original
    // image once. Masks are the original TEX entries, sampled in linear space.
    let final_shake = shake(uv, 3, shake_amount.w);
    var coord = final_shake + p.motion[2].xy * effect_mask(final_shake, 5).x;
    let settings = p.motion[1];
    let phase = (2.7 + coord.x * 10.0 + coord.y * 5.0) * settings.w;
    let speed = settings.z * t;
    let ax = dot(sin(phase + speed * vec4(1.0, -0.161616, 0.008333, -0.000198)), vec4(1.0));
    let ay = dot(sin(phase + 0.4 + speed * vec4(-0.5, 0.041667, -0.001389, 0.0000248)), vec4(1.0));
    let aspect = p.screen.z * settings.y;
    let sway = settings.x * settings.x * 0.005 * effect_mask(coord, 4).x;
    coord += vec2(ax / aspect, ay * aspect) * sway;
    coord = shake(coord, 2, shake_amount.z);
    coord = shake(coord, 1, shake_amount.y);
    coord = shake(coord, 0, shake_amount.x);
    var rgb = sample_frame(coord, false, lod);

    // Single-pass approximations of the native gradients and soft rays.
    let gloss = shimmer(final_shake, 6, p.motion[3], t);
    let red_gloss = shimmer(final_shake, 7, p.motion[4], t);
    rgb += (1.0 - rgb) * (gloss * 0.43 + red_gloss * vec3(0.34, 0.018, 0.026));
    let ray = p.motion[5];
    let grain = 0.65 + 0.35 * sin(t * ray.x * 6.2831853 + uv.x * ray.w * 7.0 + uv.y * 14.0);
    let brightness = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    rgb += vec3(0.12, 0.10, 0.10) * effect_mask(final_shake, 8).x
        * smoothstep(ray.y * 0.45, ray.y, brightness) * mix(1.0, grain, ray.z);

    let emitters = p.motion[6];
    let dust = mote((uv - emitters.zw) * vec2(19.0, 13.0), t, 0.23, 0.073);
    let ember_grid = (uv - emitters.xy) * vec2(15.0, 14.0);
    let ash = mote(ember_grid + vec2(t * 0.19, t * 0.68), t, 0.39, 0.108);
    let flame_zone = (1.0 - smoothstep(0.0, 0.34, abs(uv.x - emitters.x + 0.09))) * smoothstep(0.40, 0.95, uv.y);
    return rgb + dust * vec3(1.0, 0.72, 0.24) * 0.48
        + ash * flame_zone * vec3(0.97, 0.022, 0.013) * 1.35;
}

fn srgb_to_linear(rgb: vec3<f32>) -> vec3<f32> {
    let c = clamp(rgb, vec3(0.0), vec3(1.0));
    return select(c / 12.92, pow((c + 0.055) / 1.055, vec3(2.4)), c > vec3(0.04045));
}

fn cover_scale(view_aspect: f32, wallpaper_aspect: f32) -> vec2<f32> {
    let ratio = view_aspect / wallpaper_aspect;
    return min(vec2(1.0), vec2(ratio, 1.0 / ratio));
}

fn wallpaper_uv(xy: vec2<f32>) -> vec2<f32> {
    if p.motion[7].w > 0.5 && p.motion[6].x > 0.0 {
        return xy * p.motion[6].xy + p.motion[6].zw;
    }
    let cover = cover_scale(p.screen.x / p.screen.y, p.screen.z);
    return (xy / p.screen.xy - 0.5) * cover + 0.5;
}

fn outgoing_uv(uv: vec2<f32>, view_aspect: f32) -> vec2<f32> {
    if p.motion[5].x > 0.0 && p.motion[6].x > 0.0 {
        let screen_xy = (uv - p.motion[6].zw) / p.motion[6].xy;
        return clamp(screen_xy * p.motion[5].xy + p.motion[5].zw, vec2(0.0), vec2(1.0));
    }
    let old_scale = cover_scale(view_aspect, p.motion[7].y);
    let current_scale = cover_scale(view_aspect, p.screen.z);
    return 0.5 + (uv - 0.5) * (old_scale / current_scale);
}

fn shared_cover_rgb(uv: vec2<f32>, view_aspect: f32) -> vec3<f32> {
    var current = textureSampleLevel(atlas, smooth_sampler, clamp(uv, vec2(0.0), vec2(1.0)), 0.0).rgb;
    var old_weight = p.motion[7].x;
    if old_weight > 0.0 {
        if p.wall_fx[0].y > 0.5 {
            // Small previews (the catalog card) get a plain crossfade over
            // the same time; only the main view follows the maps.
            old_weight = 1.0 - fx_escena(p.wall_fx[0].x);
        }
        let old = textureSampleLevel(outgoing_wallpaper, smooth_sampler, outgoing_uv(uv, view_aspect), 0.0).rgb;
        current = mix(current, old, old_weight);
    }
    return current;
}

fn shared_rgb(uv: vec2<f32>) -> vec3<f32> {
    let aspect = p.screen.x / p.screen.y;
    if p.motion[7].x > 0.0 && p.wall_fx[0].y > 0.5 {
        return fx_contagion(fx_screen(uv, aspect), aspect);
    }
    return shared_cover_rgb(uv, aspect);
}

// ───────────── wallpaper transitions (ported from pocket-dots wallfx) ─────────────
//
// The maps say WHEN each cell changes; `t` (wall_fx[0].x) runs 0..1 in time.
// Contagion: colonies eat the old wallpaper in crisp 4 px cells, each burning
// for an instant in the new wallpaper's most vivid colour. Every extra effect
// is zero at t = 0 and t = 1, so both ends match the plain wallpapers. The new
// wallpaper keeps playing underneath: videos are not frozen.
// No derivatives here: callers may be in non-uniform control flow.

fn fx_escena(x: f32) -> f32 {
    let c = clamp(x, 0.0, 1.0);
    return c * c * (3.0 - 2.0 * c);
}

fn fx_hash(q: vec2<f32>) -> f32 {
    return fract(sin(dot(q, vec2(127.1, 311.7)) + p.wall_fx[1].w * 13.17) * 43758.5453);
}

// Image uv of the new wallpaper -> screen fraction, and back.
fn fx_screen(uv: vec2<f32>, view_aspect: f32) -> vec2<f32> {
    if p.motion[6].x > 0.0 {
        return (uv - p.motion[6].zw) / p.motion[6].xy / p.screen.xy;
    }
    return (uv - 0.5) / cover_scale(view_aspect, p.screen.z) + 0.5;
}

fn fx_new_uv(s: vec2<f32>) -> vec2<f32> {
    if p.motion[6].x > 0.0 {
        return s * p.screen.xy * p.motion[6].xy + p.motion[6].zw;
    }
    return (s - 0.5) * cover_scale(p.screen.x / p.screen.y, p.screen.z) + 0.5;
}

fn fx_cam(s: vec2<f32>, zoom: f32) -> vec2<f32> {
    return 0.5 + (s - 0.5) / zoom;
}

fn fx_new_at(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(atlas, smooth_sampler, clamp(uv, vec2(0.0), vec2(1.0)), 0.0).rgb;
}

fn fx_old(s: vec2<f32>, view_aspect: f32) -> vec3<f32> {
    let uv = outgoing_uv(fx_new_uv(s), view_aspect);
    return textureSampleLevel(outgoing_wallpaper, smooth_sampler, uv, 0.0).rgb;
}

// Contagion moment of a cell: 16 bits in R (high) and G (low), no filtering.
fn fx_arrival(cell: vec2<f32>) -> f32 {
    let size = vec2<f32>(textureDimensions(fx_field));
    let f = textureLoad(fx_field, vec2<i32>(clamp(cell, vec2(0.0), size - 1.0)), 0);
    return (floor(f.r * 255.0 + 0.5) * 256.0 + floor(f.g * 255.0 + 0.5)) / 65535.0;
}

// A 16-bit surface in fx_line's G (high) and B (low), interpolated by hand:
// the sampler's bilinear filter would blend the two bytes separately.
fn fx_s16(texel: vec2<f32>) -> f32 {
    let size = vec2<f32>(textureDimensions(fx_line));
    let f = textureLoad(fx_line, vec2<i32>(clamp(texel, vec2(0.0), size - 1.0)), 0);
    return (floor(f.g * 255.0 + 0.5) * 256.0 + floor(f.b * 255.0 + 0.5)) / 65535.0;
}

fn fx_surface(tuv: vec2<f32>) -> f32 {
    let q = tuv * vec2<f32>(textureDimensions(fx_line)) - 0.5;
    let i = floor(q);
    let f = q - i;
    return mix(mix(fx_s16(i), fx_s16(i + vec2(1.0, 0.0)), f.x),
               mix(fx_s16(i + vec2(0.0, 1.0)), fx_s16(i + vec2(1.0, 1.0)), f.x), f.y);
}

fn fx_contagion(s: vec2<f32>, view_aspect: f32) -> vec3<f32> {
    let life = 0.05;                       // how long a flipped cell burns, in area
    let t = p.wall_fx[0].x;
    let glow = p.wall_fx[0].z;
    let ember = p.wall_fx[1].rgb;
    let energy = sin(3.14159265 * t);
    let front = fx_escena(t) * (1.0 + life + 0.01) - 0.01;
    let sf = fx_surface(s);
    let cell = floor(clamp(s, vec2(0.0), vec2(0.9999)) * vec2<f32>(textureDimensions(fx_field)));
    let a = fx_arrival(cell);
    let flick = fx_hash(cell);
    let hot = mix(ember, vec3(1.0), 0.18);
    var c: vec3<f32>;
    if a > front {
        c = fx_old(s, view_aspect);
        // a spark: a lone cell just ahead of the front lights up for a moment
        let ahead = a - front;
        if flick > 0.985 && ahead < 0.02 && front >= 0.0 {
            c = mix(c, hot, (1.0 - ahead / 0.02) * 0.8 * glow);
        }
    } else {
        c = fx_new_at(fx_new_uv(fx_cam(s, 1.0 + 0.025 * (1.0 - fx_escena(t)))));
        let edge = max(max(fx_arrival(cell + vec2(1.0, 0.0)), fx_arrival(cell - vec2(1.0, 0.0))),
                       max(fx_arrival(cell + vec2(0.0, 1.0)), fx_arrival(cell - vec2(0.0, 1.0)))) > front;
        let lived = clamp((front - a) / life, 0.0, 1.0);
        let burn = (1.0 - lived) * (1.0 - lived) * select(0.55, 1.0, edge);
        c = mix(c, hot, burn * (0.55 + 0.45 * flick) * 0.85 * glow);
    }
    // the thin glow riding the front, on both sides
    return c + ember * 0.22 * glow * energy * exp(-abs(sf - front) / 0.006);
}

fn wallpaper_srgb(uv: vec2<f32>) -> vec3<f32> {
    if p.motion[7].w > 0.5 {
        let rgb = shared_rgb(uv);
        if p.wall_state.w > 0.0 {
            return rgb * (1.0 - p.wall_state.w);
        }
        return rgb;
    } else if p.motion[2].w > 0.5 {
        let linear = chisa(clamp(uv, vec2(0.0), vec2(1.0)), 0.0);
        var dimmed = linear;
        if p.wall_state.w > 0.0 {
            dimmed *= srgb_to_linear(vec3(1.0 - p.wall_state.w));
        }
        return linear_to_srgb(dimmed);
    } else {
        let linear = sample_frame(uv, p.state.w > 0.5, 0.0);
        var dimmed = linear;
        if p.wall_state.w > 0.0 {
            dimmed *= srgb_to_linear(vec3(1.0 - p.wall_state.w));
        }
        return linear_to_srgb(dimmed);
    }
}

fn wallpaper(uv: vec2<f32>, sharp: bool, lod: f32) -> vec3<f32> {
    var linear: vec3<f32>;
    if p.motion[7].w > 0.5 {
        // The official SDR backbuffer is opaque with sRGB-encoded RGB values.
        linear = srgb_to_linear(shared_rgb(uv));
    } else if p.motion[2].w > 0.5 {
        linear = chisa(clamp(uv, vec2(0.0), vec2(1.0)), lod);
    } else {
        linear = sample_frame(uv, sharp, lod);
    }
    if p.wall_state.w > 0.0 {
        linear *= srgb_to_linear(vec3(1.0 - p.wall_state.w));
    }
    return linear;
}

fn glass_capture_rect() -> vec4<f32> {
    // Leave room beyond the panel for the Gaussian's 28 logical-pixel radius.
    let pad = 32.0 * p.next_state.z;
    return vec4(p.glass.xy - pad, p.glass.zw + 2.0 * pad);
}

@fragment
fn glass_capture(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let cover = cover_scale(p.screen.x / p.screen.y, p.screen.z);
    let screen_step = select(cover / p.screen.xy, p.motion[6].xy, p.motion[7].w > 0.5 && p.motion[6].x > 0.0);
    let rect = glass_capture_rect();
    let step = rect.zw / vec2<f32>(textureDimensions(glass_blurred));
    let xy = rect.xy + pos.xy * step;
    let uv = wallpaper_uv(xy);
    // Prefilter each downsampled texel, then blur the actual composited wallpaper.
    let d = screen_step * step * 0.25;
    let mip = max(0.0, log2(max(d.x * p.frame.z, d.y * p.frame.w) * 2.0));
    let diagonal = vec2(d.x, -d.y);
    return vec4(0.25 * (wallpaper(uv - d, false, mip) + wallpaper(uv + d, false, mip) +
        wallpaper(uv - diagonal, false, mip) + wallpaper(uv + diagonal, false, mip)), 1.0);
}

fn rounded_distance(pt: vec2<f32>, size: vec2<f32>, radius: f32) -> f32 {
    let q = abs(pt - size / 2.0) - (size / 2.0 - radius);
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

fn paint_button(pt: vec2<f32>, size: vec2<f32>, dpi: f32, distance: f32,
                hover: f32, down: f32, label_width: f32, label: array<vec4<u32>, 8>) -> vec4<f32> {
    var color = vec3(0.018, 0.024, 0.048);
    if hover > 0.5 { color = vec3(0.037, 0.057, 0.108); }
    if down > 0.5 { color = vec3(0.012, 0.016, 0.031); }
    if distance > -1.15 * dpi { color = vec3(0.32, 0.44, 0.65); }
    let glyph = floor((pt - (size - vec2(label_width, 16.0) * dpi) * 0.5) / (2.0 * dpi));
    if all(glyph >= vec2(0.0)) && glyph.x < label_width * 0.5 && glyph.y < 8.0 {
        let x = u32(glyph.x);
        let row = label[u32(glyph.y)][x / 32u];
        if ((row >> (x % 32u)) & 1u) != 0u { color = vec3(0.96, 0.97, 1.0); }
    }
    return vec4<f32>(color, 1.0);
}

fn draw_base(pos: vec4<f32>) -> vec4<f32> {
    let dpi = p.screen.w;
    let screen_aspect = p.screen.x / p.screen.y;
    let cover = min(vec2(1.0), vec2(screen_aspect / p.screen.z, p.screen.z / screen_aspect));
    let uv = wallpaper_uv(pos.xy);
    if p.skwd_meta.x == 8u {
        let ui = draw_fan_under_chrome(pos.xy);
        if ui.a >= 1.0 { return vec4(srgb_to_linear(ui.rgb), 1.0); }
        let bg = audio_bar_background(pos.xy, wallpaper_srgb(uv));
        return vec4(srgb_to_linear(ui.rgb + bg * (1.0 - ui.a)), 1.0);
    }
    if pos.y < 116.0 * dpi {
        let xy = pos.xy / dpi;
        let width = p.screen.x / dpi;
        let ui = draw_titlebar(xy, width, dpi);
        if ui.a >= 1.0 {
            return vec4(srgb_to_linear(ui.rgb), 1.0);
        }
        if ui.a > 0.0 {
            let background = audio_bar_background(pos.xy, wallpaper_srgb(uv));
            return vec4(srgb_to_linear(ui.rgb + background * (1.0 - ui.a)), 1.0);
        }
    }
    let bars = audio_bar_opacity(pos.xy);
    var launcher_ui = vec4(0.0);
    if p.home_view.z > 0.0 { launcher_ui = draw_home(pos.xy); }
    let tool_scale = p.next_state.z;
    if p.button.z > 0.0 {
        let pt = pos.xy - p.button.xy;
        let distance = rounded_distance(pt, p.button.zw, 11.0 * tool_scale);
        if distance <= 0.0 {
            return paint_button(pt, p.button.zw, tool_scale, distance, p.state.y, p.state.z, 128.0, p.glyphs);
        }
    }
    if p.next_button.z > 0.0 {
        let pt = pos.xy - p.next_button.xy;
        let distance = rounded_distance(pt, p.next_button.zw, 11.0 * tool_scale);
        if distance <= 0.0 {
            return paint_button(pt, p.next_button.zw, tool_scale, distance,
                                p.next_state.x, p.next_state.y, 208.0, p.next_glyphs);
        }
    }
    if p.glass.z > 0.0 {
        let console = p.next_state.w > 0.5;
        let radius = select(16.0 * tool_scale, p.next_state.w * dpi, console);
        let glass_distance = rounded_distance(pos.xy - p.glass.xy, p.glass.zw, radius);
        if p.state.x > 0.5 && glass_distance < 0.5 {
            let rect = glass_capture_rect();
            let warped = (pos.xy - rect.xy) / rect.zw;
            var rgb = textureSampleLevel(glass_blurred, smooth_sampler, warped, 0.0).rgb;
            if !console {
                rgb = mix(rgb, vec3(0.025, 0.028, 0.040), 0.24);
                let rim = smoothstep(-1.05 * tool_scale - 0.5, -1.05 * tool_scale + 0.5, glass_distance);
                rgb = mix(rgb, vec3(0.78), 0.48 * rim);
            }
            let panel_alpha = coverage(glass_distance, 1.0);
            if panel_alpha < 1.0 {
                let bg = srgb_to_linear(composite_audio_bars(wallpaper_srgb(uv), bars));
                rgb = mix(bg, rgb, panel_alpha);
            }
            return vec4(rgb, 1.0);
        } else if glass_distance < 0.0 {
            let bg = srgb_to_linear(composite_audio_bars(wallpaper_srgb(uv), bars));
            var rgb = mix(bg, vec3(0.016, 0.020, 0.036), 0.32);
            if glass_distance > -1.05 * tool_scale { rgb = mix(rgb, vec3(0.78), 0.48); }
            return vec4<f32>(rgb, 1.0);
        }
    }
    // The dock stays above the carousel's shadow at its lowest position.
    if pos.y > p.screen.y - 251.0 * p.dock_view.z {
        launcher_ui = overlay_over(launcher_ui, draw_dock(pos.xy));
    }
    if launcher_ui.a >= 1.0 { return vec4(srgb_to_linear(launcher_ui.rgb), 1.0); }
    if launcher_ui.a > 0.0 {
        let bg = composite_audio_bars(wallpaper_srgb(uv), bars);
        return vec4(srgb_to_linear(launcher_ui.rgb + bg * (1.0 - launcher_ui.a)), 1.0);
    }
    if p.monitor_view.z > 0.0 && p.motion[7].w > 0.5 {
        let d = 4.0 * dpi * cover / p.screen.xy;
        let blurred = 0.25 * (shared_rgb(uv + d) + shared_rgb(uv - d) +
            shared_rgb(uv + vec2(d.x, -d.y)) + shared_rgb(uv + vec2(-d.x, d.y)));
        let bg = mix(shared_rgb(uv), blurred, p.monitor_view.z * 0.8);
        return vec4(srgb_to_linear(composite_audio_bars(bg, bars)), 1.0);
    }
    if bars > 0.0 {
        return vec4(srgb_to_linear(composite_audio_bars(wallpaper_srgb(uv), bars)), 1.0);
    }
    return vec4(wallpaper(uv, p.state.w > 0.5, 0.0), 1.0);
}

@fragment
fn shared_wallpaper_fragment(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let screen_aspect = p.screen.x / p.screen.y;
    let cover = min(vec2(1.0), vec2(screen_aspect / p.screen.z, p.screen.z / screen_aspect));
    let uv = wallpaper_uv(pos.xy);
    let source = shared_rgb(uv);
    var rgb = srgb_to_linear(source);
    if p.wall_state.w > 0.0 {
        rgb *= srgb_to_linear(vec3(1.0 - p.wall_state.w));
    }
    // Wallpapers is transparent around the window. Only the monitor picker has a veil.
    if p.monitor_ui.w > 0.0 {
        let shade = 0.85 * p.monitor_view.z;
        if p.monitor_view.z > 0.0 {
            let d = 4.0 * p.screen.w * cover / p.screen.xy;
            let blurred = 0.25 * (shared_rgb(uv + d) + shared_rgb(uv - d) +
                shared_rgb(uv + vec2(d.x, -d.y)) + shared_rgb(uv + vec2(-d.x, d.y)));
            rgb = srgb_to_linear(mix(source, blurred, p.monitor_view.z * 0.8));
        }
        rgb = srgb_to_linear(vec3(5.0, 3.0, 12.0) * (shade / 255.0) +
            linear_to_srgb(rgb) * (1.0 - shade));
    }
    return vec4(rgb, 1.0);
}

// Shared video already arrives as an opaque sRGB-encoded frame. The normal
// scene shader converts every pixel to linear space and back; that is wasted
// work for an MP4 with no scene effects. Targeting the encoded swapchain view
// keeps one texture sample per output pixel while the UI is overlaid later.
@fragment
fn shared_video_fragment(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = wallpaper_uv(pos.xy);
    var rgb = shared_rgb(uv);
    if p.wall_state.w > 0.0 {
        rgb *= (1.0 - p.wall_state.w);
    }
    rgb = audio_bar_background(pos.xy, rgb);
    // The console glass is blurred from this same frame and drawn in this
    // pass. In the cached UI overlay it would lag behind the video.
    if p.glass.z > 0.0 && p.next_state.w > 0.5 && p.state.x > 0.5 {
        let d = rounded_distance(pos.xy - p.glass.xy, p.glass.zw, p.next_state.w * p.screen.w);
        if d < 0.5 {
            let rect = glass_capture_rect();
            let blurred = textureSampleLevel(glass_blurred, smooth_sampler, (pos.xy - rect.xy) / rect.zw, 0.0).rgb;
            rgb = mix(rgb, linear_to_srgb(blurred), coverage(d, 1.0));
        }
    }
    return vec4(rgb, 1.0);
}

@fragment
fn fragment(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return draw_base(pos);
}

@fragment
fn modal_overlay(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dpi = p.screen.w;
    let xy = pos.xy / dpi;
    var ui = vec4(0.0);
    if p.title_phase.w > 0.0 {
        ui = notification_panel(ui, xy, p.screen.x / dpi, dpi);
    }
    if p.monitor_ui.w > 0.0 {
        ui = overlay_over(ui, draw_picker(xy, dpi));
    }
    return ui;
}

// UI-only pass used after a direct copy of a matching-size shared frame.
// It never samples the wallpaper, so fullscreen video does not consume 3D
// just to resample its own pixels.
fn overlay_over(below: vec4<f32>, above: vec4<f32>) -> vec4<f32> {
    return vec4(above.rgb + below.rgb * (1.0 - above.a),
                above.a + below.a * (1.0 - above.a));
}

@fragment
fn overlay(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return draw_launcher_overlay(pos);
}

@fragment
fn titlebar_overlay(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let dpi = p.screen.w;
    return draw_titlebar(pos.xy / dpi, p.screen.x / dpi, dpi);
}

@fragment
fn wallpapers_overlay(input: WallPickerVertex) -> @location(0) vec4<f32> {
    if p.skwd_meta.x > 0u {
        return skwd_draw(input.pos.xy, input.instance);
    }
    return draw_wallpapers(input.pos.xy);
}

fn draw_launcher_overlay(pos: vec4<f32>) -> vec4<f32> {
    if p.skwd_meta.x == 8u {
        return draw_fan_under_chrome(pos.xy);
    }
    let dpi = p.screen.w;
    var ui = vec4(0.0);
    if pos.y < 116.0 * dpi {
        ui = overlay_over(ui, draw_titlebar(pos.xy / dpi, p.screen.x / dpi, dpi));
    }
    if p.home_view.z > 0.0 {
        ui = overlay_over(ui, draw_home(pos.xy));
    }
    let tool_scale = p.next_state.z;
    if p.button.z > 0.0 {
        let pt = pos.xy - p.button.xy;
        let distance = rounded_distance(pt, p.button.zw, 11.0 * tool_scale);
        if distance <= 0.0 {
            return paint_button(pt, p.button.zw, tool_scale, distance,
                                p.state.y, p.state.z, 128.0, p.glyphs);
        }
    }
    if p.next_button.z > 0.0 {
        let pt = pos.xy - p.next_button.xy;
        let distance = rounded_distance(pt, p.next_button.zw, 11.0 * tool_scale);
        if distance <= 0.0 {
            return paint_button(pt, p.next_button.zw, tool_scale, distance,
                                p.next_state.x, p.next_state.y, 208.0, p.next_glyphs);
        }
    }
    // The console glass is painted by shared_video_fragment, under this overlay.
    if p.glass.z > 0.0 && p.next_state.w > 0.5 {
    } else if p.glass.z > 0.0 && p.state.x <= 0.5 {
        let glass_distance = rounded_distance(pos.xy - p.glass.xy, p.glass.zw, 16.0 * tool_scale);
        if glass_distance < 0.0 {
            // Translucent tint over the live wallpaper: an opaque copy here
            // would be cached with the UI and lag behind the video frames.
            var tint = vec4(vec3(0.016, 0.020, 0.036) * 0.32, 0.32);
            if glass_distance > -1.05 * tool_scale {
                tint = overlay_over(tint, vec4(vec3(0.78) * 0.48, 0.48));
            }
            return overlay_over(ui, tint);
        }
    }
    if pos.y > p.screen.y - 251.0 * p.dock_view.z {
        ui = overlay_over(ui, draw_dock(pos.xy));
    }
    return ui;
}

fn draw_fan_under_chrome(pos: vec2<f32>) -> vec4<f32> {
    let scale = p.wall_rect.z;
    let size = p.screen.xy / scale;
    let dpi = p.screen.w;
    var ui = skwd_fan(pos / scale, size, scale);
    if pos.y < 116.0 * dpi {
        ui = overlay_over(ui, draw_titlebar(pos / dpi, p.screen.x / dpi, dpi));
    }
    if pos.y > p.screen.y - 251.0 * p.dock_view.z {
        ui = overlay_over(ui, draw_dock(pos));
    }
    return ui;
}

// Home already blends its artwork in display (sRGB) space. The shared
// wallpaper is in that same space. Target the UNORM swapchain view to avoid
// decoding and immediately re-encoding every pixel.
@fragment
fn shared_home(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var ui = vec4(0.0);
    let dpi = p.screen.w;
    if pos.y < 116.0 * dpi {
        ui = draw_titlebar(pos.xy / dpi, p.screen.x / dpi, dpi);
    }
    if ui.a == 0.0 { ui = draw_home(pos.xy); }
    if pos.y > p.screen.y - 251.0 * p.dock_view.z {
        ui = overlay_over(ui, draw_dock(pos.xy));
    }
    if ui.a >= 1.0 { return vec4(ui.rgb, 1.0); }
    let bg = audio_bar_background(pos.xy, home_background(pos.xy));
    return vec4(ui.rgb + bg * (1.0 - ui.a), 1.0);
}

fn home_background(xy: vec2<f32>) -> vec3<f32> {
    let crop = p.motion[6];
    return textureSampleLevel(atlas, smooth_sampler, xy * crop.xy + crop.zw, 0.0).rgb;
}

@fragment
fn wallpaper_only(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4(audio_bar_background(pos.xy, home_background(pos.xy)), 1.0);
}

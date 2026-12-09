const WP_TEAL = vec3(0.0, 245.0, 212.0) / 255.0;
const WP_TEXT = vec3(248.0, 250.0, 252.0) / 255.0;
const WP_MUTED = vec3(148.0, 163.0, 184.0) / 255.0;
const WP_PURPLE = vec3(192.0, 132.0, 252.0) / 255.0;
const WP_PANEL = vec3(14.0, 9.0, 28.0) / 255.0;
const WP_BORDER = vec3(47.0, 28.0, 86.0) / 255.0;
const WP_TAB_LEFT = array(20.0, 221.0, 401.0, 525.0);
const WP_TAB_LABEL = array(WP_DOWNLOADED, WP_STEAM, WP_MOTION, WP_PLAYLIST);
@group(0) @binding(6) var wall_posters: texture_2d_array<f32>;
@group(0) @binding(12) var wall_loops: texture_2d_array<f32>;
// H.264 clips decoded by the GPU (catalog_video.rs): NV12 planes, BT.709 limited range.
@group(0) @binding(16) var wall_video_y: texture_2d_array<f32>;
@group(0) @binding(17) var wall_video_uv: texture_2d_array<f32>;
// Card clip codes: 1 + layer for `.ikc`, WP_VIDEO_LAYER + layer for H.264 (gpu.rs).
const WP_VIDEO_LAYER = 64u;

fn wp_shape(ui: vec4<f32>, q: vec2<f32>, size: vec2<f32>, radius: f32, fill: vec3<f32>,
            border: vec3<f32>, dpi: f32) -> vec4<f32> {
    let d = rounded_distance(q, size, radius);
    let a = coverage(d, dpi);
    if a <= 0.0 { return ui; }
    return over(over(ui, fill, a), border, a - coverage(d + 1.0, dpi));
}

fn wp_label(ui: vec4<f32>, pt: vec2<f32>, left: f32, mid_y: f32, s: DockSprite, tint: vec3<f32>) -> vec4<f32> {
    return over(ui, tint, dock_sprite(s, pt - vec2(left, mid_y - s.rect.w * 0.5) + s.origin).a);
}

fn wp_glyph(code: u32, pt: vec2<f32>) -> f32 {
    if code < 32u || code > 255u || any(pt < vec2(0.0)) || pt.x >= 16.0 || pt.y >= 18.0 { return 0.0; }
    let i = code - 32u;
    let q = vec2(f32(i % 16u) * 16.0, f32(i / 16u) * 18.0) + pt;
    return dock_sprite(WP_GLYPHS, q).a;
}

fn wp_pill_box(ui: vec4<f32>, pt: vec2<f32>, rect: vec4<f32>, id: u32, selected: bool, dpi: f32) -> vec4<f32> {
    let q = pt - rect.xy;
    if any(q < vec2(-1.0)) || any(q > rect.zw + 1.0) { return ui; }
    let hot = p.wall_ui.y == id;
    let tint = select(select(WP_MUTED, WP_TEXT, hot), theme_srgb(WP_TEAL), selected);
    return wp_shape(ui, q, rect.zw, 8.0, mix(theme_srgb(WP_PANEL), tint, select(0.05, 0.16, hot || selected)),
                    mix(theme_srgb(WP_BORDER), tint, select(0.10, 0.65, hot || selected)), dpi);
}

fn wp_advance(text: u32, i: u32) -> u32 {
    return (p.wall_advances[text * 2u + i / 16u][(i / 4u) % 4u] >> ((i % 4u) * 8u)) & 255u;
}

fn wp_line(ui: vec4<f32>, pt: vec2<f32>, text: u32, tint: vec3<f32>) -> vec4<f32> {
    let metrics = p.wall_rows[text].z;
    let count = metrics & 255u;
    if count == 0u || pt.x < -1.0 || pt.x >= f32(metrics >> 8u) + 2.0 || abs(pt.y) >= 9.0 { return ui; }
    var lo = 0u;
    var hi = count;
    while hi > lo + 1u {
        let mid = (lo + hi) / 2u;
        if f32(wp_advance(text, mid)) > pt.x { hi = mid; } else { lo = mid; }
    }
    let code = (p.wall_words[text * 2u + lo / 16u][(lo / 4u) % 4u] >> ((lo % 4u) * 8u)) & 255u;
    return over(ui, tint, wp_glyph(code, vec2(pt.x - f32(wp_advance(text, lo)) + 1.0, pt.y + 9.0)));
}

fn wp_number(ui: vec4<f32>, pt: vec2<f32>, value: u32, tint: vec3<f32>) -> vec4<f32> {
    let n = min(value, 9999u);
    let digits = 1u + u32(n >= 10u) + u32(n >= 100u) + u32(n >= 1000u);
    let x = pt.x + f32(digits) * 3.5;
    if x < -1.0 || x >= f32(digits) * 7.0 + 1.0 || abs(pt.y) > 9.0 { return ui; }
    let zero = min(u32(max(x, 0.0) / 7.0), digits - 1u);
    let divisor = array(1u, 10u, 100u, 1000u);
    let digit = n / divisor[digits - zero - 1u] % 10u;
    return over(ui, tint, wp_glyph(48u + digit, vec2(x - f32(zero) * 7.0 + 1.0, pt.y + 8.5)));
}

fn wp_button(ui: vec4<f32>, pt: vec2<f32>, rect: vec4<f32>, id: u32,
             label: DockSprite, tint: vec3<f32>, dpi: f32) -> vec4<f32> {
    if any(pt < rect.xy - 1.0) || any(pt > rect.xy + rect.zw + 1.0) { return ui; }
    let hot = p.wall_ui.y == id;
    let th_tint = theme_srgb(tint);
    let box = wp_shape(ui, pt - rect.xy, rect.zw, 8.0, mix(theme_srgb(WP_PANEL), th_tint, select(0.03, 0.19, hot)),
                       mix(theme_srgb(WP_BORDER), th_tint, select(0.12, 0.58, hot)), dpi);
    return wp_label(box, pt, rect.x + (rect.z - label.rect.z) * 0.5, rect.y + rect.w * 0.5, label, th_tint);
}

fn wp_header(below: vec4<f32>, pt: vec2<f32>, dpi: f32) -> vec4<f32> {
    let q = pt - vec2(20.0, 14.0);
    let hot = p.wall_ui.y;
    let panel_c = theme_srgb(WP_PANEL);
    let border_c = theme_srgb(WP_BORDER);
    let purple = theme_srgb(WP_PURPLE);
    let teal = theme_srgb(WP_TEAL);
    var ui = below;
    ui = over(ui, purple, dock_icon(6u, DOCK_BUTTONS[6].xy + DOCK_BUTTONS[6].zw * 0.5 + (q - 17.0) * 1.25).a * coverage(length(q - 17.0) - 15.0, dpi));
    let pill = pt - vec2(66.0, 16.0);
    let s = vec2(129.0, 30.0);
    let edge = rounded_distance(pill, s, 8.0);
    let pill_bg = select(vec3(0.025, 0.10, 0.14), mix(theme_srgb(vec3(4.0, 4.0, 22.0) / 255.0), teal, 0.14), p.theme[0].w > 0.0);
    ui = over(ui, pill_bg, coverage(edge, dpi));
    if abs(edge) < 6.0 {
        let phase = fract((pill.x + p.dock_play.w) / 260.0);
        let cyan = theme_srgb(mix(vec3(0.025, 0.40, 0.45), vec3(0.49, 0.99, 0.97), 1.0 - abs(phase * 2.0 - 1.0)));
        ui = hairline(ui, edge, cyan, vec2(0.55, 1.0), 0.38, dpi);
    }
    ui = wp_label(ui, pt, 66.0 + (129.0 - WP_TITLE.rect.z) * 0.5, 31.0, WP_TITLE, teal);
    let close = pt - vec2(1204.0, 14.0);
    ui = over(ui, vec3(0.91, 0.07, 0.14), f32(hot == 1u) * coverage(rounded_distance(close, vec2(37.0, 34.0), 8.0), dpi));
    return over(ui, mix(WP_MUTED, WP_TEXT, f32(hot == 1u)), centered_mask(CONTROL_SPRITES[2], close - vec2(18.5, 17.0)));
}

fn wp_tab_icon(i: u32, q: vec2<f32>, dpi: f32) -> f32 {
    if any(abs(q) > vec2(9.0)) { return 0.0; }
    var d = 30.0;
    if i == 0u {
        d = min(segment_distance(q, vec2(0.0,-6.0), vec2(0.0,3.0)),
            min(segment_distance(q, vec2(-4.0,-1.0), vec2(0.0,3.0)), segment_distance(q, vec2(0.0,3.0), vec2(4.0,-1.0))));
        d = min(d, min(segment_distance(q, vec2(-7.0,6.0), vec2(7.0,6.0)),
            min(segment_distance(q, vec2(-7.0,2.0), vec2(-7.0,6.0)), segment_distance(q, vec2(7.0,2.0), vec2(7.0,6.0)))));
    } else if i == 1u {
        d = min(abs(length(q - vec2(2.0,-2.0)) - 4.1), abs(length(q + vec2(4.0,-4.0)) - 2.3));
        d = min(d, segment_distance(q, vec2(-3.0,4.0), vec2(0.0,1.0)));
    } else if i == 2u {
        d = min(abs(rounded_distance(q + vec2(7.0), vec2(14.0), 2.0)),
            min(length(q + vec2(3.0)), segment_distance(q, vec2(-6.0,4.0), vec2(2.0,-1.0))));
    } else {
        d = min(segment_distance(q, vec2(-5.0,-6.0), vec2(-5.0,6.0)),
            min(segment_distance(q, vec2(-5.0,-6.0), vec2(5.0,0.0)), segment_distance(q, vec2(-5.0,6.0), vec2(5.0,0.0))));
    }
    return coverage(d - 0.85, dpi);
}

fn wp_tabs(below: vec4<f32>, pt: vec2<f32>, dpi: f32) -> vec4<f32> {
    var ui = below;
    let teal = theme_srgb(WP_TEAL);
    for (var i = 0u; i < 4u; i++) {
        let x = WP_TAB_LEFT[i] + 14.0;
        let label = WP_TAB_LABEL[i];
        let tint = select(select(WP_MUTED, WP_TEXT, p.wall_ui.y == 4u + i), teal, p.wall_ui.x == i);
        ui = wp_label(ui, pt, x + 24.0, 82.0, label, tint);
        ui = over(ui, tint, wp_tab_icon(i, pt - vec2(x + 8.0, 82.0), dpi));
        if i == 0u || i == 3u {
            let cx = x + 46.0 + label.rect.z;
            ui = wp_shape(ui, pt - vec2(cx - 13.0, 73.0), vec2(26.0, 18.0), 8.0, teal * 0.19, teal * 0.42, dpi);
            ui = wp_number(ui, pt - vec2(cx, 82.0), u32(select(p.wall_state.y, p.wall_state.x, i == 0u)), teal);
        }
    }
    return over(ui, teal, coverage(rounded_distance(pt - vec2(p.wall_grid.z, 100.5), vec2(p.wall_grid.w, 2.5), 1.25), dpi));
}

fn wp_toolbar(below: vec4<f32>, pt: vec2<f32>, dpi: f32) -> vec4<f32> {
    let tab = p.wall_ui.x;
    if tab == 0u { return wp_downloaded_toolbar(below, pt, dpi); }
    var ui = below;
    let panel_c = theme_srgb(WP_PANEL);
    let border_c = theme_srgb(WP_BORDER);
    let teal = theme_srgb(WP_TEAL);
    if tab < 3u {
        let online = (p.wall_ui.z & 16u) != 0u;
        let w = select(504.0, 1102.0, tab == 2u);
        let edit = (p.wall_ui.z & 1u) != 0u;
        ui = wp_shape(ui, pt - vec2(20.0, 114.0), vec2(w, 36.0), 8.0, panel_c,
                      select(border_c, teal * 0.70, edit), dpi);
        let lens = pt - vec2(38.0, 131.0);
        // The launcher's magnifier (search_icon.rs): a big lens up-left, a long thin handle.
        let d = min(abs(length(lens + 1.8) - 4.2), segment_distance(lens, vec2(1.3), vec2(6.0)));
        ui = over(ui, WP_MUTED, coverage(d - 0.55, dpi));
        var tline = 255u;
        var tpt = vec2(0.0);
        var ttint = WP_TEXT;
        if p.wall_rows[31].z > 0u {
            tline = 31u;
            tpt = pt - vec2(55.0, 131.0);
            ttint = WP_TEXT;
        } else if !edit {
            if tab == 1u && !online { ui = wp_label(ui, pt, 55.0, 132.0, WP_SEARCH_STEAM, WP_MUTED); }
            else {
                tline = 86u;
                tpt = pt - vec2(55.0, 132.0);
                ttint = WP_MUTED;
            }
        }
        if edit {
            let x = 56.0 + f32(p.wall_rows[31].z >> 8u);
            ui = over(ui, WP_TEXT, coverage(abs(pt.x - x) - 0.5, dpi) * coverage(abs(pt.y - 132.0) - 7.0, dpi));
        }
        if tab == 1u {
            ui = wp_button(ui, pt, vec4(640.0, 114.0, 141.0, 36.0), 14u, WP_LOCAL, select(WP_TEAL, WP_MUTED, online), dpi);
            ui = wp_button(ui, pt, vec4(789.0, 114.0, 243.0, 36.0), 13u, WP_ONLINE, select(WP_MUTED, WP_TEAL, online), dpi);
            if online {
                ui = wp_pill_box(ui, pt, vec4(532.0, 114.0, 100.0, 36.0), 15u, true, dpi);
                if pt.x >= 532.0 && pt.x <= 632.0 && pt.y >= 114.0 && pt.y <= 150.0 {
                    let tw = f32(p.wall_rows[85].z >> 8u);
                    tline = 85u;
                    tpt = pt - vec2(532.0 + max(6.0, (100.0 - tw) * 0.5), 132.0);
                    ttint = teal;
                }
                ui = wp_shape(ui, pt - vec2(1040.0, 114.0), vec2(192.0, 36.0), 8.0, panel_c,
                              select(border_c, teal * 0.6, p.wall_ui.y == 16u), dpi);
                if pt.x >= 1040.0 && pt.x <= 1232.0 && pt.y >= 114.0 && pt.y <= 150.0 {
                    tline = 33u;
                    tpt = pt - vec2(1052.0, 132.0);
                    ttint = WP_TEXT;
                }
                let cq = pt - vec2(1214.0, 132.0);
                if all(abs(cq) < vec2(6.0)) {
                    let chev = min(segment_distance(cq, vec2(-4.0, -2.0), vec2(0.0, 2.5)),
                                   segment_distance(cq, vec2(0.0, 2.5), vec2(4.0, -2.0)));
                    ui = over(ui, WP_MUTED, coverage(chev - 0.85, dpi));
                }
            }
        } else if tab == 2u {
            ui = wp_pill_box(ui, pt, vec4(1130.0, 114.0, 102.0, 36.0), 15u, true, dpi);
            if pt.x >= 1130.0 && pt.x <= 1232.0 && pt.y >= 114.0 && pt.y <= 150.0 {
                let tw = f32(p.wall_rows[85].z >> 8u);
                tline = 85u;
                tpt = pt - vec2(1130.0 + max(6.0, (102.0 - tw) * 0.5), 132.0);
                ttint = teal;
            }
        }
        if pt.y >= 157.0 && pt.y <= 191.0 && pt.x >= 19.0 {
            let col = u32((pt.x - 19.0) / 122.0);
            if col < 10u {
                let px = 20.0 + f32(col) * 122.0;
                let selected = col == p.wall_catalog.x;
                let hot = p.wall_ui.y == 22u + col;
                ui = wp_pill_box(ui, pt, vec4(px, 158.0, 114.0, 32.0), 22u + col, selected, dpi);
                let line = 75u + col;
                let tw = f32(p.wall_rows[line].z >> 8u);
                tline = line;
                tpt = pt - vec2(px + max(6.0, (114.0 - tw) * 0.5), 174.0);
                ttint = select(select(WP_MUTED, WP_TEXT, hot), teal, selected);
            }
        }
        if tline < 255u {
            ui = wp_line(ui, tpt, tline, ttint);
        }
    } else if tab == 3u {
        let on = (p.wall_ui.z & 4u) != 0u;
        if on { ui = wp_button(ui, pt, vec4(20.0, 114.0, 198.0, 36.0), 9u, WP_ON, WP_TEAL, dpi); }
        else { ui = wp_button(ui, pt, vec4(20.0, 114.0, 198.0, 36.0), 9u, WP_OFF, WP_MUTED, dpi); }
        ui = wp_label(ui, pt, 238.0, 132.0, WP_DURATION, WP_MUTED);
        ui = wp_shape(ui, pt - vec2(302.0, 114.0), vec2(119.0, 36.0), 8.0, panel_c, select(border_c, teal * 0.70, p.wall_ui.y == 10u), dpi);
        ui = wp_number(ui, pt - vec2(356.0, 132.0), p.wall_ui.w, WP_TEXT);
        ui = over(ui, WP_MUTED, wp_glyph(115u, pt - vec2(381.0,123.0)));
        ui = wp_button(ui, pt, vec4(448.0, 114.0, 182.0, 36.0), 11u, WP_ADD, WP_TEAL, dpi);
        ui = wp_button(ui, pt, vec4(641.0, 114.0, 120.0, 36.0), 12u, WP_CLEAR, WP_MUTED, dpi);
    }
    return ui;
}

fn wp_title_line(ui: vec4<f32>, q: vec2<f32>, index: u32, y: f32) -> vec4<f32> {
    let left = 116.0 - f32(p.wall_rows[index].z >> 8u) * 0.5;
    let shade = wp_line(ui, q - vec2(left + 0.5, y + 1.25), index, vec3(0.025));
    return wp_line(shade, q - vec2(left, y), index, WP_TEXT);
}

fn wp_poster_title(ui: vec4<f32>, q: vec2<f32>, layer: i32) -> vec4<f32> {
    if q.x < 8.0 || q.x > 224.0 || q.y < 117.0 || q.y > 147.0 { return ui; }
    let extent = vec2(232.0, 180.0);
    let two = textureSampleLevel(wall_posters, smooth_sampler, vec2(2.5, 162.5) / extent, layer, 0.0).r > 0.5;
    let second = q.y >= 132.0;
    let center = select(132.0, select(124.5, 139.5, second), two);
    let dy = q.y - center;
    if abs(dy) >= select(9.0, 7.5, two) { return ui; }
    let y = select(170.0 + dy, select(165.0, 175.0, second) + clamp(dy * 0.625, -4.5, 4.5), two);
    let mask = textureSampleLevel(wall_posters, smooth_sampler, vec2(q.x, y) / extent, layer, 0.0).r;
    return over(ui, WP_TEXT, mask);
}

fn wp_clip_rgb(pixel: vec2<i32>, layer: i32) -> vec3<f32> {
    // Hap Q stores luma in alpha and two scaled chroma channels in RG.
    // Undo the scale before interpolation; adjacent BC3 blocks can differ.
    let v = textureLoad(wall_loops, clamp(pixel, vec2(0), vec2(511, 351)), layer, 0);
    let scale = floor(v.b * (255.0 / 8.0) + 0.001) + 1.0;
    let chroma = (v.rg - 128.0 / 255.0) / scale;
    return clamp(v.a + vec3(chroma.x - chroma.y, chroma.y, -chroma.x - chroma.y), vec3(0.0), vec3(1.0));
}

fn wp_clip(uv: vec2<f32>, layer: i32) -> vec3<f32> {
    let pixel = uv * vec2(512.0, 352.0) - 0.5;
    let i = vec2<i32>(floor(pixel));
    let f = fract(pixel);
    return mix(mix(wp_clip_rgb(i, layer), wp_clip_rgb(i + vec2(1, 0), layer), f.x),
               mix(wp_clip_rgb(i + vec2(0, 1), layer), wp_clip_rgb(i + vec2(1, 1), layer), f.x), f.y);
}

fn wp_video(uv: vec2<f32>, layer: i32) -> vec3<f32> {
    let y = textureSampleLevel(wall_video_y, smooth_sampler, uv, layer, 0.0).r;
    let c = textureSampleLevel(wall_video_uv, smooth_sampler, uv, layer, 0.0).rg - 0.5;
    let l = 1.16438 * (y - 16.0 / 255.0);
    return clamp(vec3(l + 1.79274 * c.y, l - 0.21325 * c.x - 0.53291 * c.y, l + 2.11240 * c.x), vec3(0.0), vec3(1.0));
}

fn wp_card_art(uv: vec2<f32>, item: vec4<u32>) -> vec3<f32> {
    let size = vec2(232.0, 160.0);
    let loop_layer = item.y >> 16u;
    if loop_layer >= WP_VIDEO_LAYER {
        return wp_video(clamp(uv, vec2(0.5) / vec2(512.0, 352.0), vec2(1.0) - vec2(0.5) / vec2(512.0, 352.0)), i32(loop_layer - WP_VIDEO_LAYER));
    }
    if loop_layer > 0u { return wp_clip(uv, i32(loop_layer - 1u)); }
    if item.x >= 4u {
        let poster_uv = clamp(uv * size, vec2(0.25), size - 0.25) / vec2(232.0, 180.0);
        return textureSampleLevel(wall_posters, smooth_sampler, poster_uv, i32(item.x - 4u), 0.0).rgb;
    }
    if item.x > 0u { return dock_sprite(WP_POSTERS[item.x - 1u], uv * size).rgb; }
    return vec3(0.029, 0.028, 0.10) + (1.0 - uv.y) * vec3(0.031, 0.02, 0.095);
}

fn wp_card(ui: vec4<f32>, q: vec2<f32>, index: u32, dpi: f32) -> vec4<f32> {
    let item = p.wall_rows[index];
    let d = rounded_distance(q, vec2(232.0, 160.0), 10.0);
    let a = coverage(d, dpi);
    let hot = p.wall_ui.y == 32u + item.w;
    let is_current = (item.y & 1u) != 0u;
    let badge = (item.y & 2u) != 0u;
    let added = (item.y & 4u) != 0u;
    let playable = (item.y & 8u) != 0u;
    let shadow = rounded_distance(q - vec2(0.0, select(4.0, 8.0, hot)), vec2(232.0, 160.0), 10.0);
    var out = over(ui, vec3(0.0), select(0.40, 0.70, hot) * gaussian_cdf(-shadow / select(5.0, 8.0, hot)));
    if is_current {
        let halo = exp(-max(d + 1.0, 0.0) * 0.30);
        out = over(out, theme_srgb(vec3(0.0, 0.14, 0.80)), halo * 0.52);
    }
    if a <= 0.0 { return out; }
    let size = vec2(232.0, 160.0);
    let zoom = 1.0 + 0.15 * bitcast<f32>(p.wall_rows[43u + index].x);
    var card = vec4(wp_card_art(vec2(0.5) + (q / size - 0.5) / zoom, item), 1.0);
    if q.y >= 104.0 {
        let grad = smoothstep(104.0, 160.0, q.y);
        card = over(card, vec3(4.0, 4.0, 14.0) / 255.0, grad * 0.90);
        if item.x >= 4u && (item.y & 2048u) != 0u {
            card = wp_poster_title(card, q, i32(item.x - 4u));
        } else {
            let second = 43u + index;
            let two = p.wall_rows[second].z != 0u;
            card = wp_title_line(card, q, index, select(132.0, 124.5, two));
            if two { card = wp_title_line(card, q, second, 139.5); }
        }
    }
    if q.y < 36.0 {
        card = wp_catalog_badges(card, q, item.y, p.wall_sizes[index / 4u][index % 4u], dpi);
    }
    if q.y >= 76.0 && q.y < 102.0 && (item.y & 1024u) != 0u {
        let teal = theme_srgb(WP_TEAL);
        card = wp_chip(card, q - vec2(8.0, 81.0), 74.0, theme_srgb(WP_PANEL), 0.90, teal, 0.40, dpi);
        card = wp_line(card, q - vec2(16.5, 90.0), 88u, teal);
    }
    if p.wall_ui.x == 3u && added {
        let teal = theme_srgb(WP_TEAL);
        let q2 = q - vec2(210.0, 90.0);
        card = wp_shape(card, q2 + 10.0, vec2(20.0), 5.0, theme_srgb(WP_PANEL), teal * 0.72, dpi);
        let d2 = max(abs(q2.y) - 0.7, abs(q2.x) - 4.5);
        card = over(card, teal, coverage(d2, dpi));
    }
    if is_current {
        card = over(card, theme_srgb(vec3(0.012, 0.29, 0.84)), smoothstep(-10.0, -0.1, d) * 0.76);
        card = over(card, theme_srgb(vec3(0.28, 0.52, 1.0)), smoothstep(-2.6, 0.0, d) * 0.9);
        let edge = 1.0 - smoothstep(0.9, 3.4, abs(d));
        let angle = radians(-139.0 + 36.0 * p.home_phase.x);
        let centered = q - vec2(116.0, 80.0);
        let rotated_x = cos(angle) * centered.x - sin(angle) * centered.y + 116.0;
        let gradient_t = clamp(rotated_x / 232.0, 0.0, 1.0);
        let stroke = theme_arc_srgb(home_sample(vec2(0.0, 2304.0), vec2(1024.0, 1.0),
            vec2(gradient_t, 0.5)).rgb);
        card = over(card, stroke, edge * 0.98);
    }
    out = over(out, card.rgb, a);
    let border_col = theme_srgb(select(WP_BORDER, WP_TEAL, hot));
    return over(out, border_col, select(a - coverage(d + 1.35, dpi), 0.0, is_current));
}

fn wp_card_glow(ui: vec4<f32>, grid: vec2<f32>, cell: vec2<f32>, slot: u32, alpha: f32) -> vec4<f32> {
    if slot >= 30u { return ui; }
    let q = grid - vec2(f32(slot % 5u), f32(slot / 5u)) * cell;
    if any(q < vec2(-20.0)) || any(q > vec2(252.0, 180.0)) { return ui; }
    let d = rounded_distance(q, vec2(232.0, 160.0), 10.0);
    return over(ui, theme_srgb(WP_TEAL), alpha * gaussian_cdf(-d / 5.75));
}

fn wp_content(below: vec4<f32>, pt: vec2<f32>, height: f32, dpi: f32) -> vec4<f32> {
    var ui = below;
    if pt.y < 108.0 { return ui; }
    if pt.y >= height - 40.0 {
        let border_c = theme_srgb(WP_BORDER);
        let panel_c = theme_srgb(WP_PANEL);
        let teal = theme_srgb(WP_TEAL);
        let purple = theme_srgb(WP_PURPLE);
        ui = over(ui, border_c, coverage(abs(pt.y - (height - 40.0)) - 0.5, dpi) * 0.6);
        // "Fondo activo:" and its name belong to the window: they open and
        // close with its animation like the rest of the content.
        ui = wp_label(ui, pt, 20.0, height - 20.0, WP_CURRENT, WP_MUTED);
        var fline = 255u;
        var fx = 0.0;
        var ftint = teal;
        if (p.wall_ui.z & 8u) != 0u {
            ui = wp_label(ui, pt, 105.0, height - 20.0, WP_SWITCHING, teal);
        } else if pt.x < 400.0 {
            fline = 30u;
            fx = 105.0;
            ftint = teal;
        }
        if pt.x >= 430.0 && pt.x < 720.0 {
            fline = 32u;
            fx = 432.0;
            ftint = purple;
        }
        if (p.wall_ui.z & 32u) != 0u {
            let y = height - 35.0;
            if p.wall_catalog.y > 1u {
                ui = wp_shape(ui, pt - vec2(1016.0, y), vec2(62.0, 30.0), 7.0, panel_c,
                              select(border_c, teal, p.wall_ui.y == 17u), dpi);
                ui = over(ui, teal, wp_glyph(60u, pt - vec2(1042.0, y + 6.0)));
            }
            if p.wall_catalog.z != 0u {
                ui = wp_shape(ui, pt - vec2(1178.0, y), vec2(62.0, 30.0), 7.0, panel_c,
                              select(border_c, teal, p.wall_ui.y == 18u), dpi);
                ui = over(ui, teal, wp_glyph(62u, pt - vec2(1204.0, y + 6.0)));
            }
            if pt.x >= 1088.0 && pt.x < 1150.0 {
                fline = 87u;
                fx = 1090.0;
                ftint = WP_MUTED;
            }
            ui = wp_number(ui, pt - vec2(1157.0, height - 20.0), p.wall_catalog.y, teal);
        }
        if fline < 255u {
            ui = wp_line(ui, pt - vec2(fx, height - 20.0), fline, ftint);
        }
        return ui;
    }
    let top = f32(p.wall_catalog.w);
    if pt.y < top - 10.0 { return wp_toolbar(ui, pt, dpi); }
    if pt.x >= 1234.0 { return wp_scrollbar(ui, pt, dpi); }
    if p.wall_state.z == 0.0 {
        if p.wall_ui.x == 3u {
            ui = wp_label(ui, pt, 630.0 - WP_EMPTY_LIST.rect.z * 0.5, 213.0, WP_EMPTY_LIST, WP_TEXT);
            return wp_label(ui, pt, 630.0 - WP_LIST_HINT.rect.z * 0.5, 243.0, WP_LIST_HINT, WP_MUTED);
        }
        if p.wall_rows[32].z > 0u {
            return wp_line(ui, pt - vec2(630.0 - f32(p.wall_rows[32].z >> 8u) * 0.5, 244.0), 32u, WP_TEXT);
        }
        return wp_label(ui, pt, 630.0 - WP_NO_RESULTS.rect.z * 0.5, 244.0, WP_NO_RESULTS, WP_TEXT);
    }
    let grid = pt - vec2(20.0, top - p.wall_grid.x);
    let cell = vec2(245.0, 173.0);
    ui = wp_card_glow(ui, grid, cell, p.wall_glows.x, 0.50);
    if p.wall_glows.y != p.wall_glows.x {
        ui = wp_card_glow(ui, grid, cell, p.wall_glows.y, 0.30);
    }
    if grid.y < -6.0 || grid.x < -6.0 || grid.x >= 1220.0 { return ui; }
    let col = floor((grid.x + 6.0) / cell.x);
    let row = floor((grid.y + 6.0) / cell.y);
    let slot = u32(row * 5.0 + col);
    if col >= 5.0 || slot >= u32(p.wall_grid.y) { return ui; }
    return wp_card(ui, grid - vec2(col, row) * cell, slot, dpi);
}

fn wp_settings_toggle(ui: vec4<f32>, at: vec2<f32>, line: u32, hover: u32, icon: bool, dpi: f32) -> vec4<f32> {
    let teal = theme_srgb(WP_TEAL);
    let border = theme_srgb(WP_BORDER);
    let hot = p.wall_ui.y == hover;
    let on = p.wall_rows[line].x != 0u;
    let tint = select(WP_MUTED, teal, hot || on);
    var out = wp_shape(ui, at, vec2(252.0, 34.0), 8.0, theme_srgb(CHROME_FILL),
                       mix(border, tint, select(0.32, 0.85, hot)), dpi);
    out = wp_line(out, at - vec2(14.0, 17.0), line, select(WP_TEXT, teal, hot || on));
    if icon {
        let q = at - vec2(224.0, 10.5);
        let d = min(rounded_distance(q, vec2(3.0, 13.0), 1.0), min(
            rounded_distance(q - vec2(5.0, 3.0), vec2(3.0, 10.0), 1.0),
            rounded_distance(q - vec2(10.0, 1.0), vec2(3.0, 12.0), 1.0)));
        return over(out, tint, coverage(d, dpi));
    }
    let q = at - vec2(230.0, 17.0);
    let d = min(segment_distance(q, vec2(-2.0, -4.0), vec2(2.0, 0.0)),
                segment_distance(q, vec2(2.0, 0.0), vec2(-2.0, 4.0)));
    return over(out, tint, coverage(d - 0.8, dpi));
}

fn wp_settings(below: vec4<f32>, pt: vec2<f32>, dpi: f32) -> vec4<f32> {
    let panel_c = theme_srgb(WP_PANEL);
    let border_c = theme_srgb(WP_BORDER);
    let teal = theme_srgb(WP_TEAL);
    let sound = p.wall_rows[73];
    let has_audio = sound.z > 0u;
    let top = select(148.0, 192.0, has_audio);
    let h = top + 137.0 - 51.0;
    var ui = wp_shape(below, pt - vec2(20.0, 51.0), vec2(284.0, h), 10.0, panel_c, border_c, dpi);
    ui = wp_label(ui, pt, 36.0, 72.0, WP_SETTINGS, WP_TEXT);
    ui = wp_label(ui, pt, 36.0, 104.0, WP_DIM, WP_MUTED);
    ui = wp_number(ui, pt - vec2(268.0, 104.0), u32(round(p.wall_state.w * 100.0)), teal);
    ui = over(ui, teal, wp_glyph(37u, pt - vec2(282.0, 95.0)));
    let x = p.wall_state.w * (252.0 / 0.95);
    let line = pt - vec2(36.0, 124.0);
    ui = over(ui, border_c, coverage(rounded_distance(line, vec2(252.0, 5.0), 2.5), dpi));
    if x > 0.0 { ui = over(ui, teal, coverage(rounded_distance(line, vec2(x, 5.0), 2.5), dpi)); }
    ui = over(ui, teal, coverage(length(line - vec2(x, 2.5)) - 6.0, dpi));
    if has_audio {
        let hot = p.wall_ui.y == 29u;
        let at = pt - vec2(36.0, 148.0);
        let playing = sound.x != 0u;
        let tint = select(WP_MUTED, teal, playing || hot);
        ui = wp_shape(ui, at, vec2(252.0, 34.0), 8.0, theme_srgb(CHROME_FILL),
                      mix(border_c, tint, select(0.25, 0.75, hot)), dpi);
        let speaker = at - vec2(18.0, 17.0);
        if all(abs(speaker) < vec2(12.0)) {
            let d = min(segment_distance(speaker, vec2(-6.0, 0.0), vec2(-4.0, 0.0)) - 1.9,
                        segment_distance(speaker, vec2(-3.0, 0.0), vec2(0.0, 0.0)) - 3.0);
            let wave = abs(length(speaker - vec2(0.0, 0.0)) - 6.3) - 0.85;
            let cross = min(segment_distance(speaker, vec2(4.4, -2.5), vec2(9.1, 2.5)),
                            segment_distance(speaker, vec2(4.4, 2.5), vec2(9.1, -2.5))) - 0.80;
            ui = over(ui, tint, coverage(min(d, select(cross, max(wave, 3.0 - speaker.x), playing)), dpi));
        }
        ui = wp_line(ui, at - vec2(37.0, 17.0), 73u, tint);
    }
    // Transition: cycles Contagio / Fundido / Ninguna (line 74).
    let hot_t = p.wall_ui.y == 3000000u;
    let tat = pt - vec2(36.0, top);
    let ttint = select(WP_MUTED, teal, hot_t);
    ui = wp_shape(ui, tat, vec2(252.0, 34.0), 8.0, theme_srgb(CHROME_FILL),
                  mix(border_c, ttint, select(0.25, 0.75, hot_t)), dpi);
    ui = wp_line(ui, tat - vec2(14.0, 17.0), 74u, select(WP_TEXT, teal, hot_t));
    ui = wp_settings_toggle(ui, pt - vec2(36.0, top + 44.0), 89u, 3000001u, true, dpi);
    ui = wp_settings_toggle(ui, pt - vec2(36.0, top + 88.0), 90u, 3000002u, false, dpi);
    return ui;
}

fn draw_wallpapers(pos: vec2<f32>) -> vec4<f32> {
    let dpi = p.wall_rect.z;
    let size = vec2(1260.0, p.wall_rect.w);
    let center = (pos - p.wall_rect.xy) / dpi - size * 0.5;
    var ui = vec4(0.0);
    if any(abs(center) > size * 0.78 + vec2(150.0, 160.0)) { return ui; }
    let layers = p.wall_crt;
    let screen = layers.panel;
    if screen.z > 0.0 {
        let mapped = tube_map_pt(center, size, layers);
        if mapped.z > 0.5 {
            let pt = mapped.xy;
            let clip_a = tube_clip_mask(pt, size, dpi, layers);
            if clip_a > 0.0 {
                let a = tube_edge(pt, size, 20.0, screen.xy, dpi);
                ui = over(ui, vec3(0.0), 0.95 * gaussian_cdf(-rounded_distance(pt - vec2(0.0, 25.0), size, 20.0) / 40.0));
                if a > 0.0 {
                    let base = vec4(theme_srgb(CHROME_FILL), 1.0);
                    var panel = base;
                    let part = select(select(p.wall_fade.w, p.wall_fade.z, pt.y < 107.0), p.wall_fade.y, pt.y < 59.0);
                    if part > 0.0 {
                        let travel = select(14.0, -6.0, layers.beam.w > 0.0);
                        let content_pt = pt - vec2(0.0, travel * (1.0 - part));
                        if pt.y < 59.0 { panel = mix(base, wp_header(base, content_pt, dpi), part); }
                        else if pt.y < 107.0 { panel = mix(base, wp_tabs(base, content_pt, dpi), part); }
                        else { panel = mix(base, wp_content(base, content_pt, size.y, dpi), part); }
                    }
                    if (p.wall_ui.z & 2u) != 0u && all(pt < vec2(311.0, 336.0)) { panel = wp_settings(panel, pt, dpi); }
                    let stroke = rounded_distance(pt - 1.0, size - 2.0, 20.0);
                    if abs(stroke) < 2.5 {
                        panel = over(panel, theme_srgb(dock_ramp(fract((pt.x - p.dock_phase.x) / 2400.0), 1.0)),
                            coverage(abs(stroke) - 0.9, dpi) * select(1.0, p.wall_fade.y, layers.beam.w > 0.0));
                    }
                    ui = over(ui, panel.rgb, a);
                }
                ui *= clip_a;
            }
        }
    }
    // In WebView2 Wallpapers has no dark/blurred backdrop; the CSS fade
    // applies to the panel and shadow together, below the separate light.
    return tube_light(ui * (screen.z * p.wall_fade.x), center, size, dpi, 20.0, layers);
}

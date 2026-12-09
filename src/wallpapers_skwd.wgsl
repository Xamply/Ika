// Transparent picker drawn between Ika's titlebar and dock.
struct WallPickerVertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) instance: u32,
}

@vertex
fn wall_picker_vertex(@builtin(vertex_index) v: u32, @builtin(instance_index) instance: u32) -> WallPickerVertex {
    if p.skwd_meta.x == 0u {
        let corner = vec2<f32>(f32((v << 1u) & 2u), f32(v & 2u));
        return WallPickerVertex(vec4(corner * 2.0 - 1.0, 0.0, 1.0), 0u);
    }
    let corners = array<vec2<f32>, 6>(vec2(-1.0,-1.0), vec2(1.0,-1.0), vec2(-1.0,1.0),
        vec2(-1.0,1.0), vec2(1.0,-1.0), vec2(1.0,1.0));
    let q = corners[v];
    if instance >= p.skwd_meta.y {
        return WallPickerVertex(vec4(q, 0.0, 1.0), instance);
    }
    let rect = p.skwd_rects[instance];
    let pose = p.skwd_poses[instance];
    let margin = select(12.0, 25.0, p.skwd_meta.x == 5u);
    let c = abs(cos(pose.x));
    let s = abs(sin(pose.x));
    let is_live_slice = p.skwd_meta.x == 1u && p.skwd_art[instance].z == 0u;
    let bend = abs(select(0.0, bitcast<f32>(p.skwd_art[instance].y), is_live_slice));
    let ext = rect.zw + vec2((abs(pose.y) + 0.5 * bend) * rect.z, 0.0);
    let bounds = vec2(c * ext.x + s * ext.y, s * ext.x + c * ext.y) + margin;
    let pixel = p.wall_rect.xy + (rect.xy + q * bounds) * p.wall_rect.z;
    let ndc = pixel / p.screen.xy * vec2(2.0, -2.0) + vec2(-1.0, 1.0);
    return WallPickerVertex(vec4(ndc, 0.0, 1.0), instance);
}

fn skwd_distance(q: vec2<f32>, shape: u32) -> f32 {
    let a = abs(q);
    switch shape {
        case 1u: { return max(a.y, (a.x + 0.5 * a.y)) - 1.0; }
        case 2u: { return max(q.y, (2.0 * a.x - q.y)) - 1.0; }
        case 3u: { return max(-q.y, (2.0 * a.x + q.y)) - 1.0; }
        case 4u: { return a.x + a.y - 1.0; }
        default: { return max(a.x, a.y) - 1.0; }
    }
}

fn skwd_card(pt: vec2<f32>, dpi: f32, ordinal: u32) -> vec4<f32> {
    let rect = p.skwd_rects[ordinal];
    let pose = p.skwd_poses[ordinal];
    let reel = p.skwd_art[ordinal];
    let outgoing = reel.z != 0u;
    let mode = select(p.skwd_meta.x, reel.z, outgoing);
    let classic = mode == 1u;
    let selection = select(0.0, bitcast<f32>(reel.x), classic && !outgoing);
    let bend = select(0.0, bitcast<f32>(reel.y), classic && !outgoing);
    let i = u32(pose.w);
    let opacity = fract(pose.w) * 2.0;
    if opacity <= 0.0 { return vec4(0.0); }
    let sandy = mode == 5u;
    let selected = !outgoing && i == p.skwd_meta.z;
    let hero = sandy && selected && rect.y < p.wall_rect.w * 0.60 && p.skwd_fx.w > 0.0 && p.skwd_fx.x < 1.0;
    var offset = pt - rect.xy;
    var grain_alpha = 1.0;
    if hero {
        let t = p.skwd_fx.x;
        let rest = (1.0 - t) * (1.0 - t);
        let cell = floor((pt - rect.xy) / 4.0);
        let jitter = hash(cell + vec2(19.0, f32(i)));
        let ribbon = floor(offset.y / max(rect.w * 0.20, 1.0));
        let weave = sin(offset.x * 0.022 + ribbon * 1.8 + t * 4.5);
        offset -= rest * vec2((jitter - 0.5) * 42.0 + weave * 22.0, weave * 18.0);
        grain_alpha = smoothstep(jitter * 0.76, jitter * 0.76 + 0.24, t);
    }
    let c = cos(pose.x);
    let s = sin(pose.x);
    var q = vec2((c * offset.x + s * offset.y) / rect.z, (-s * offset.x + c * offset.y) / rect.w);
    // Skwd Wall item.wgsl's optional velocity-driven Slices warp.
    let yn = clamp(q.y, -1.35, 1.35);
    q.x -= bend * 0.5 * yn * yn;
    q.y *= 1.0 + abs(bend) * 0.12 * (1.0 - min(abs(q.x), 1.0));
    q.x -= pose.y * q.y;
    var d = skwd_distance(q, u32(pose.z)) * min(rect.z, rect.w);
    // Skwd Wall's reel cut: keep the texture fixed while opposite edges roll away/in.
    let cut = bitcast<f32>(reel.w);
    if abs(cut) >= 1.0 { return vec4(0.0); }
    if cut > 0.0 { d = max(d, (-1.0 + 2.0 * cut - q.x) * rect.z); }
    if cut < 0.0 { d = max(d, (q.x - 1.0 - 2.0 * cut) * rect.z); }
    let hot = !outgoing && i == p.skwd_meta.w;
    let alpha = coverage(d, dpi);
    if d > select(11.0, 20.0, sandy) { return vec4(0.0); }
    let aspect = (rect.z / rect.w) * (160.0 / 232.0);
    let crop = vec2(min(1.0, aspect), min(1.0, 1.0 / aspect));
    let zoom = 1.0 + select(0.10 * bitcast<f32>(p.wall_rows[43u + i].x), 0.0, outgoing);
    let item = select(p.wall_rows[i], vec4(reel.xy, 0u, 0u), vec4<bool>(outgoing));
    let uv = clamp(0.5 + 0.5 * q * crop / zoom, vec2(0.003), vec2(0.997));
    var out = vec4(0.0, 0.009, 0.019, 0.1) * (0.70 * exp(-max(d, 0.0) * 0.28));
    if sandy && d > -1.5 {
        let g = floor(pt / 3.7);
        let r = hash(g + vec2(f32(i) * 1.97, 33.5));
        let fall = 1.0 - smoothstep(1.0, 18.0, d);
        if r > 0.82 - 0.39 * fall {
            let dust = wp_card_art(uv, item);
            let speck = (1.0 - smoothstep(0.12, 0.49, length(fract(pt / 3.7) - 0.5))) * fall;
            out = over(out, dust, speck * 0.78);
        }
    }
    if alpha <= 0.0 { return out * opacity * grain_alpha; }
    let edge_dim = mix(0.70, 0.42, smoothstep(0.26, 0.50, abs(rect.x * dpi / p.screen.x - 0.5)));
    let dim = select(select(select(0.71, 0.83, mode == 3u), 1.0, hot || selected),
        mix(select(edge_dim, 0.85, hot), 1.0, selection), classic);
    let art = wp_card_art(uv, item) * dim;
    out = over(out, art, alpha);
    let applied = (item.y & 1u) != 0u;
    let focus = select(f32(selected), selection, classic);
    if hot || focus > 0.001 || applied {
        let stroke = alpha - coverage(d + mix(1.1, select(2.0, 2.8, classic), focus), dpi);
        let tint = mix(vec3(0.63, 0.55, 0.68), vec3(0.97, 0.91, 0.96), max(focus, f32(hot)));
        let weight = select(mix(0.66, 1.0, focus), focus, classic && !applied && !hot);
        out = over(out, tint, stroke * max(weight, f32(hot)));
    }
    if classic && rect.z > 14.0 {
        let media = select(select(121u, 122u, (item.y & 16u) != 0u), 123u, (item.y & 34u) != 0u);
        let width = min(34.0, rect.z * 2.0 - 12.0);
        let badge = q * rect.zw - rect.zw + vec2(width + 8.0, 25.0);
        let a = coverage(rounded_distance(badge, vec2(width, 17.0), 2.0), dpi);
        if a > 0.0 {
            out = over(out, vec3(0.045, 0.032, 0.054), a * alpha * 0.93);
            out = over(out, vec3(0.65, 0.55, 0.63), (a - coverage(rounded_distance(badge, vec2(width, 17.0), 2.0) + 1.0, dpi)) * alpha);
            out = skwd_text(out, badge, vec2(width * 0.5, 8.5), media, vec3(0.94, 0.92, 0.95), 0.74);
        }
        if media != 121u {
            let play = q * rect.zw - vec2(rect.z - 15.0, -rect.w + 15.0);
            let ring = length(play) - 8.5;
            out = over(out, vec3(0.044, 0.034, 0.046), coverage(ring, dpi) * alpha * 0.74);
            out = over(out, vec3(0.78, 0.70, 0.76), (coverage(ring, dpi) - coverage(ring + 1.0, dpi)) * alpha);
            let pd = max(-play.x - 2.0, 0.90 * abs(play.y) + 0.63 * play.x - 2.0);
            out = over(out, vec3(0.97, 0.94, 0.98), coverage(pd, dpi) * alpha);
        }
    }
    return out * opacity * grain_alpha;
}

fn skwd_text(ui: vec4<f32>, pt: vec2<f32>, center: vec2<f32>, line: u32, tint: vec3<f32>, scale: f32) -> vec4<f32> {
    let dx = f32(p.wall_rows[line].z >> 8u) * 0.5;
    return wp_line(ui, (pt - center) / scale + vec2(dx, 0.0), line, tint);
}

fn skwd_caption_back(ui: vec4<f32>, pt: vec2<f32>, center: vec2<f32>, width: f32, dpi: f32) -> vec4<f32> {
    let extent = vec2(width + 24.0, 28.0);
    let d = rounded_distance(pt - center + extent * 0.5, extent, 5.0);
    return over(ui, vec3(0.043, 0.032, 0.047), coverage(d, dpi) * 0.83);
}

fn skwd_control(ui: vec4<f32>, pt: vec2<f32>, rect: vec4<f32>, line: u32, chosen: bool, hot: bool, dpi: f32) -> vec4<f32> {
    let q = pt - rect.xy;
    let d = rounded_distance(q, rect.zw, select(6.0, 2.0, p.skwd_meta.x == 1u));
    let a = coverage(d, dpi);
    if a <= 0.0 { return ui; }
    let tint = select(vec3(0.84, 0.79, 0.85), vec3(0.99, 0.95, 0.99), chosen || hot);
    let fill = select(vec3(0.069, 0.056, 0.081), vec3(0.27, 0.18, 0.26), chosen || hot);
    var out = over(ui, fill, a * select(0.67, 0.94, chosen || hot));
    out = over(out, vec3(0.73, 0.63, 0.71), (a - coverage(d + 1.0, dpi)) * select(0.20, 0.54, chosen || hot));
    return skwd_text(out, q, rect.zw * 0.5, line, tint, 1.13);
}

fn skwd_swatch(i: u32) -> vec3<f32> {
    if i >= 12u { return vec3(0.52, 0.50, 0.54); }
    let h = f32(i) * 0.5;
    let rgb = clamp(abs(fract(h / 6.0 + vec3(0.0, 0.666667, 0.333333)) * 6.0 - 3.0) - 1.0,
        vec3(0.0), vec3(1.0));
    return mix(vec3(0.19, 0.13, 0.19), rgb * 0.82, 0.85);
}

fn skwd_toolbar(pt: vec2<f32>, width: f32, dpi: f32) -> vec4<f32> {
    let info = p.skwd_bar[0];
    let mid = width * 0.5;
    var ui = vec4(0.0);
    if pt.y >= info.x - 1.0 && pt.y <= info.x + info.y + 1.0 {
        let qx = pt.x + (pt.y - info.x - info.y * 0.5) * info.z;
        let lifted = u32(info.w) >> 16u;
        for (var j = 0u; j < 28u; j++) {
            let i = select(28u - j, lifted, j == 0u);
            if i == 0u || (j > 0u && i == lifted) { continue; }
            let cell = p.skwd_bar[i];
            if qx < cell.x || qx >= cell.x + cell.y { continue; }
            let flags = u32(cell.z);
            let chosen = (flags & 1u) != 0u;
            let hot = (flags & 2u) != 0u || i == lifted;
            let swatch = (flags & 4u) != 0u;
            let search = (flags & 8u) != 0u;
            let folder = (flags & 16u) != 0u;
            let editable = (flags & 32u) != 0u;
            let q = vec2(qx - cell.x, pt.y - info.x);
            let edge = max(max(-q.y, q.y - info.y), max(-q.x, q.x - cell.y));
            let a = coverage(edge, dpi);
            let fill = select(select(vec3(0.106, 0.085, 0.115), vec3(0.30, 0.20, 0.27), hot),
                vec3(0.95, 0.63, 0.68), chosen);
            ui = over(ui, select(fill, skwd_swatch(u32(cell.w)), swatch), a * select(0.90, 0.97, swatch || chosen));
            let rim = a - coverage(edge + select(1.0, 2.2, swatch && (hot || chosen)), dpi);
            ui = over(ui, select(vec3(0.71, 0.52, 0.60), vec3(1.0, 0.91, 0.93), chosen || hot), rim * select(0.35, 0.95, hot || chosen));
            let ink = select(vec3(0.98, 0.91, 0.94), vec3(0.15, 0.07, 0.10), chosen);
            if editable {
                let grip = abs(q - vec2(cell.y - 5.0, info.y * 0.5));
                ui = over(ui, ink, coverage(max(grip.x - 0.8, grip.y - 5.0), dpi) * 0.52);
            }
            let icon = vec2(pt.x - (cell.x + cell.y * 0.5), q.y - info.y * 0.5);
            if search {
                let d = min(abs(length(icon + vec2(2.0)) - 5.0), segment_distance(icon, vec2(1.5), vec2(7.5))) - 1.1;
                return over(ui, ink, coverage(d, dpi));
            }
            if folder {
                let tab = rounded_distance(vec2(q.x - 11.0, q.y - 10.0), vec2(7.0, 5.0), 1.0);
                let base = rounded_distance(vec2(q.x - 11.0, q.y - 13.0), vec2(15.0, 10.0), 1.0);
                let at = vec2(q.x - cell.y + 12.0, q.y - info.y * 0.5);
                let arrow = max(-at.y - 3.0, abs(at.x) * 1.55 + at.y - 3.0);
                ui = over(ui, ink, coverage(min(min(tab, base), arrow), dpi));
            }
            if swatch { return ui; }
            // Keep labels upright while the cells lean.
            return skwd_text(ui, pt, vec2(cell.x + cell.y * 0.5 + select(0.0, 3.0, folder), info.x + info.y * 0.5),
                u32(cell.w), ink, 0.89);
        }
    }
    if p.skwd_fx.y > 0.0 && pt.y >= 68.0 && pt.y <= 102.0 {
        let state = u32(info.w);
        for (var i = 0u; i < 4u; i++) {
            ui = skwd_control(ui, pt, vec4(mid - 384.0 + 192.0 * f32(i), 69.0, 192.0, 32.0),
                133u + i, (state & 255u) == i, ((state >> 8u) & 255u) == i + 1u, dpi);
        }
    } else if p.skwd_fx.z > 0.0 {
        ui = skwd_control(ui, pt, vec4(mid - 212.0, 69.0, 424.0, 34.0), 106u,
            (p.skwd_chrome.w & 1u) != 0u, false, dpi);
    }
    return ui;
}

fn skwd_controls(pt: vec2<f32>, size: vec2<f32>, dpi: f32) -> vec4<f32> {
    let mid = size.x * 0.5;
    let hot = p.skwd_chrome.z;
    let mode = p.skwd_meta.x;
    let pale = vec3(0.96, 0.92, 0.96);
    var ui = vec4(0.0);
    if pt.y < 105.0 { return skwd_toolbar(pt, size.x, dpi); }
    if pt.y < size.y - 234.0 { return ui; }
    let title_y = size.y - select(select(130.0, 166.0, mode == 3u || mode == 1u), 205.0, mode == 4u);
    let selection = p.wall_rows[p.skwd_meta.z];
    let poster_title = p.wall_rows[107].x != 0u && selection.x >= 4u;
    let title_width = select(f32(p.wall_rows[107].z >> 8u) * 1.38, 232.0 * 1.20, poster_title);
    ui = skwd_caption_back(ui, pt, vec2(mid, title_y), title_width, dpi);
    if poster_title {
        let q = (pt - vec2(mid, title_y)) / 1.20 + vec2(116.0, 132.0);
        ui = wp_poster_title(ui, q, i32(selection.x - 4u));
    } else {
        ui = skwd_text(ui, pt, vec2(mid, title_y), 107u, pale, 1.38);
    }
    if mode == 4u {
        for (var i = 0u; i < 4u; i++) {
            ui = skwd_control(ui, pt, vec4(mid - 244.0 + f32(i) * 124.0, size.y - 182.0, 116.0, 34.0),
                98u + i, p.skwd_chrome.x == i, hot == 20u + i, dpi);
        }
    }
    if mode == 3u || mode == 4u || mode == 1u {
        let count = select(select(6u, 5u, mode == 4u), 2u, mode == 1u);
        let label = select(select(115u, 110u, mode == 4u), 141u, mode == 1u);
        let left = (size.x - 120.0 * f32(count) + 6.0) * 0.5;
        for (var i = 0u; i < count; i++) {
            ui = skwd_control(ui, pt, vec4(left + f32(i) * 120.0, size.y - 142.0, 114.0, 34.0),
                label + i, (p.skwd_chrome.w >> 1u) == i, hot == 50u + i, dpi);
        }
    }
    for (var i = 0u; i < 8u; i++) {
        ui = skwd_control(ui, pt, vec4(mid - 469.0 + f32(i) * 118.0, size.y - 92.0, 112.0, 38.0),
            select(91u + i, 143u, i == 7u), mode == i + 1u, hot == 10u + i, dpi);
    }
    let hint = vec2(mid, size.y - 31.0);
    ui = skwd_control(ui, pt, vec4(mid + 248.0, size.y - 46.0, 91.0, 30.0), 139u, false, hot == 60u, dpi);
    ui = skwd_control(ui, pt, vec4(mid + 344.0, size.y - 46.0, 91.0, 30.0), 140u, false, hot == 61u, dpi);
    ui = skwd_caption_back(ui, pt, hint, f32(p.wall_rows[108].z >> 8u), dpi);
    return skwd_text(ui, pt, hint, 108u, vec3(0.90, 0.85, 0.91), 1.0);
}

fn skwd_fan_still(pt: vec2<f32>, frame: vec2<f32>, item: vec4<u32>) -> vec3<f32> {
    if item.x == 0u { return vec3(0.048, 0.075, 0.077); }
    let extent = textureDimensions(wall_posters, 0);
    let layer = i32(item.x - 1u);
    let metadata_row = i32(extent.y) - 1;
    let header = textureLoad(wall_posters, vec2(0, metadata_row), layer, 0);
    let bytes = round(header * 255.0);
    let src = max(bytes.xz + bytes.yw * 256.0, vec2(1.0));
    let camera = textureLoad(wall_posters, vec2(1, metadata_row), layer, 0).r;
    let default_zoom = select(1.0, bitcast<f32>(p.skwd_chrome.w), round(camera * 255.0) == 1.0);
    let zoom = select(default_zoom, bitcast<f32>(item.y), item.y != 0u);
    // Use the applied scene's saved framing without the moving mouse offset.
    let visible = cover_scale(frame.x / frame.y, src.x / src.y) / zoom;
    let pan = bitcast<vec2<f32>>(item.zw) * ((1.0 - visible) * 0.5);
    let uv = vec2(0.5) + pan + (pt / frame - 0.5) * visible;
    let texel = clamp(uv * src, vec2(0.5), src - 0.5);
    return textureSampleLevel(wall_posters, smooth_sampler, texel / vec2<f32>(extent), layer, 0.0).rgb;
}

fn skwd_fan(pt: vec2<f32>, size: vec2<f32>, dpi: f32) -> vec4<f32> {
    let stage = p.skwd_poses[0];
    let pivot = vec2(size.x, (stage.x + stage.y) * 0.5);
    let dir = vec2(pivot.x - pt.x, pt.y - pivot.y);
    let radius = length(dir);
    let angle = atan2(dir.y, max(dir.x, 0.0001));
    let accent = vec3(0.58, 0.89, 0.81);
    var ui = vec4(0.0);
    if radius >= stage.z - 1.0 {
        for (var i = 0u; i < p.skwd_chrome.x; i++) {
            let wedge = p.skwd_rects[i];
            if angle < wedge.x || angle >= wedge.y { continue; }
            let lower = angle - wedge.x;
            let upper = wedge.y - angle;
            let edge = sin(min(lower, upper)) * radius;
            let hot = i == p.skwd_meta.w;
            let weight = max(wedge.z, select(0.0, 0.45, hot));

            let color = skwd_fan_still(pt, size, p.wall_rows[i]);
            ui = over(ui, color * mix(0.64, 1.0, weight), 1.0);
            ui = over(ui, mix(vec3(0.036, 0.105, 0.10), accent, weight),
                coverage(edge - mix(0.65, 1.6, weight), dpi) * mix(0.66, 0.96, weight));
            break;
        }
    }

    let hot = p.skwd_chrome.z;
    if radius < stage.z + 8.0 {
        let tick = abs(fract(angle * 10.0) - 0.5) * (stage.z / 10.0);
        let ring = abs(radius - stage.z) - 0.7;
        let ticks = max(tick - 0.45, abs(radius - stage.z - 3.5) - 2.0);
        let top = dir.y < 0.0;
        let lit = select(hot == 71u, hot == 70u || stage.w > 0.0, top);
        let base = select(vec3(0.035, 0.065, 0.070), vec3(0.044, 0.115, 0.108), top);
        let disk = coverage(radius - stage.z, dpi);
        ui = over(ui, mix(base, vec3(0.11, 0.31, 0.28), select(0.0, 0.75, lit)), disk);
        ui = over(ui, accent, disk * coverage(abs(dir.y) - 0.55, dpi) * 0.52);
        ui = over(ui, accent, coverage(min(ring, ticks), dpi) * 0.60);
        let ink = vec3(0.91, 0.98, 0.97);
        ui = skwd_text(ui, pt, pivot + vec2(-32.0, -27.0), 144u, ink, 0.97);
        ui = skwd_text(ui, pt, pivot + vec2(-32.0, 27.0), 145u, ink, 0.97);
    }
    if stage.w > 0.0 {
        let menu = p.skwd_poses[1];
        let local = pt - menu.xy;
        if local.x >= 0.0 && local.x < menu.z && local.y >= 0.0 && local.y < 8.0 * menu.w {
            let row = u32(local.y / menu.w);
            ui = skwd_control(ui, pt, vec4(menu.xy + vec2(0.0, f32(row) * menu.w), menu.zw),
                select(91u + row, 143u, row == 7u), row == 7u, hot == 10u + row, dpi);
        }
    }
    return ui;
}

fn skwd_draw(pixel: vec2<f32>, instance: u32) -> vec4<f32> {
    let dpi = p.wall_rect.z;
    let pt = (pixel - p.wall_rect.xy) / dpi;
    let size = vec2(p.screen.x / dpi, p.wall_rect.w);
    if instance >= p.skwd_meta.y { return skwd_controls(pt, size, dpi); }
    return skwd_card(pt, dpi, instance);
}

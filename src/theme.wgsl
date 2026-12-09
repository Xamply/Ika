// OKLCH identity palette remapping for wgpu chrome (Titlebar, Dock, Home toolbar/borders, Wallpapers).
// Matches `src/theme.rs` and legacy `src/theme/palette.js`.

fn th_to_linear(c: f32) -> f32 {
    return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045);
}

fn th_to_gamma(c: f32) -> f32 {
    return select(1.055 * pow(c, 1.0 / 2.4) - 0.055, 12.92 * c, c <= 0.0031308);
}

fn th_signed(d: f32) -> f32 {
    let x = d + 540.0;
    return (x - floor(x / 360.0) * 360.0) - 180.0;
}

fn th_wrap360(h: f32) -> f32 {
    return h - floor(h / 360.0) * 360.0;
}

fn th_rgb_to_oklch(rgb: vec3<f32>) -> vec3<f32> {
    let lr = th_to_linear(clamp(rgb.r, 0.0, 1.0));
    let lg = th_to_linear(clamp(rgb.g, 0.0, 1.0));
    let lb = th_to_linear(clamp(rgb.b, 0.0, 1.0));
    let l = pow(max(0.41222147 * lr + 0.53633254 * lg + 0.05144599 * lb, 0.0), 1.0 / 3.0);
    let m = pow(max(0.21190350 * lr + 0.68069955 * lg + 0.10739696 * lb, 0.0), 1.0 / 3.0);
    let s = pow(max(0.08830246 * lr + 0.28171884 * lg + 0.62997870 * lb, 0.0), 1.0 / 3.0);
    let ok_l = 0.21045426 * l + 0.7936178 * m - 0.004072047 * s;
    let ok_a = 1.9779985 * l - 2.4285922 * m + 0.4505937 * s;
    let ok_b = 0.025904037 * l + 0.78277177 * m - 0.80867577 * s;
    let c = length(vec2(ok_a, ok_b));
    let h = th_wrap360(atan2(ok_b, ok_a) * 57.2957795 + 360.0);
    return vec3(ok_l, c, h);
}

fn th_oklch_linear(l_val: f32, c_val: f32, h_deg: f32) -> vec3<f32> {
    let rad = radians(h_deg);
    let a = c_val * cos(rad);
    let b = c_val * sin(rad);
    let l1 = l_val + 0.39633778 * a + 0.21580376 * b;
    let m1 = l_val - 0.10556135 * a - 0.06385417 * b;
    let s1 = l_val - 0.08948418 * a - 1.2914855 * b;
    let l = l1 * l1 * l1;
    let m = m1 * m1 * m1;
    let s = s1 * s1 * s1;
    return vec3(
        4.0767417 * l - 3.3077116 * m + 0.23096993 * s,
        -1.2684380 * l + 2.6097574 * m - 0.34131940 * s,
        -0.0041960863 * l - 0.7034186 * m + 1.70761470 * s,
    );
}

fn th_in_gamut(lin: vec3<f32>) -> bool {
    return all(lin >= vec3(-0.001)) && all(lin <= vec3(1.001));
}

fn th_oklch_to_srgb(l_val: f32, c_val: f32, h_deg: f32) -> vec3<f32> {
    var lin = th_oklch_linear(l_val, c_val, h_deg);
    if !th_in_gamut(lin) {
        var lo = 0.0;
        var hi = c_val;
        for (var i = 0; i < 8; i++) {
            let mid = 0.5 * (lo + hi);
            if th_in_gamut(th_oklch_linear(l_val, mid, h_deg)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lin = th_oklch_linear(l_val, lo, h_deg);
    }
    let cl = clamp(lin, vec3(0.0), vec3(1.0));
    return vec3(th_to_gamma(cl.r), th_to_gamma(cl.g), th_to_gamma(cl.b));
}

fn th_arc_hue(h: f32) -> f32 {
    let raw_dx = th_signed(h - 300.0);
    let dx = select(raw_dx, clamp(raw_dx, -32.0, 32.0), p.theme[1].w > 0.5);
    let x = 300.0 + dx;
    if p.theme[0].w < 1.5 {
        return p.theme[0].x + dx * p.theme[0].y;
    }
    // Solar Magma stops: [102, 88, 58, 30] across [238, 272, 300, 335]
    if x <= 272.0 {
        return mix(102.0, 88.0, (x - 238.0) / 34.0);
    }
    if x <= 300.0 {
        return mix(88.0, 58.0, (x - 272.0) / 28.0);
    }
    return mix(58.0, 30.0, (x - 300.0) / 35.0);
}

fn th_target_hue(l: f32, h: f32) -> f32 {
    let a = th_arc_hue(h);
    if p.theme[0].w < 1.5 {
        return a;
    }
    var hh = 24.0;
    if l >= 0.92 {
        hh = 100.0;
    } else if l >= 0.80 {
        hh = mix(84.0, 100.0, smoothstep(0.80, 0.92, l));
    } else if l >= 0.66 {
        hh = mix(58.0, 84.0, smoothstep(0.66, 0.80, l));
    } else if l >= 0.50 {
        hh = mix(38.0, 58.0, smoothstep(0.50, 0.66, l));
    } else if l >= 0.30 {
        hh = mix(24.0, 38.0, smoothstep(0.30, 0.50, l));
    }
    let w = min(1.0, 1.0 - smoothstep(0.34, 0.50, l) + smoothstep(0.80, 0.93, l));
    return a + (hh - a) * w;
}

fn th_remap_lch(l: f32, c: f32, h: f32) -> vec3<f32> {
    let is_auto = p.theme[1].w > 0.5;
    let surf_l = select(l, l + 0.05 * (1.0 - min(l / 0.40, 1.0)), is_auto);
    let surf_c = select(c * p.theme[1].y, max(c, 0.03) * 1.15, is_auto);
    let surf = th_oklch_to_srgb(surf_l, surf_c, th_wrap360(p.theme[1].x + 0.25 * th_signed(h - 285.0)));
    if l < 0.14 {
        return surf;
    }
    let h2 = th_wrap360(th_target_hue(l, h));
    // Boost lightness gently toward the gamut cusp for warm and lime/yellow hues,
    // and give automatic themes a balanced brightness/chroma lift so dark themes stay lively.
    let warm_lift = smoothstep(35.0, 145.0, abs(th_signed(h2 - 285.0))) * 0.10 * smoothstep(0.06, 0.22, c);
    let lime_lift = smoothstep(55.0, 98.0, h2) * (1.0 - smoothstep(138.0, 165.0, h2)) * 0.24 * smoothstep(0.06, 0.22, c);
    let auto_lift = select(0.0, 0.11 * smoothstep(0.04, 0.18, c), is_auto);
    let vivid_l = clamp(l + (warm_lift + lime_lift + auto_lift) * (1.0 - l), 0.0, select(0.98, 0.88, is_auto));
    let vivid = th_oklch_to_srgb(vivid_l, c * select(1.12, 1.18, is_auto), h2);
    return mix(surf, vivid, smoothstep(0.14, 0.42, l));
}

fn theme_srgb(rgb: vec3<f32>) -> vec3<f32> {
    if p.theme[0].w <= 0.0 {
        return rgb;
    }
    let lch = th_rgb_to_oklch(rgb);
    let l = lch.x;
    let c = lch.y;
    let h = lch.z;
    if c < 0.045 && !(l < 0.30 && c >= 0.02 && h > 230.0 && h < 330.0) {
        return rgb;
    }
    if h >= 135.0 && h < 225.0 {
        if l < 0.30 && h >= 166.0 {
            return th_oklch_to_srgb(l, c * p.theme[1].y, th_wrap360(p.theme[1].x + 0.25 * th_signed(h - 285.0)));
        }
        let h2 = th_wrap360(p.theme[0].z + 0.25 * th_signed(h - 155.0));
        return th_oklch_to_srgb(l, c * 1.08, h2);
    }
    if h >= 10.0 && h < 135.0 {
        return rgb;
    }
    return th_remap_lch(l, c, h);
}

fn theme_premul(ui: vec4<f32>) -> vec4<f32> {
    if p.theme[0].w <= 0.0 || ui.a <= 0.0005 {
        return ui;
    }
    let rgb = clamp(ui.rgb / ui.a, vec3(0.0), vec3(1.0));
    return vec4(theme_srgb(rgb) * ui.a, ui.a);
}

fn theme_arc_srgb(rgb: vec3<f32>) -> vec3<f32> {
    if p.theme[0].w <= 0.0 {
        return rgb;
    }
    let lch = th_rgb_to_oklch(rgb);
    return th_remap_lch(lch.x, lch.y, lch.z);
}

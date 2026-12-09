//! OKLCH identity palette remapping & automatic wallpaper theme extraction.
//! Ported 1:1 from legacy `src/theme/palette.js` and `src/theme/auto.js`.

use egui::Color32;
use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock};

pub const DEFAULT_THEME: &str = "indigo";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoThemeDef {
    pub hue: f32,
    pub arc: f32,
    pub accent: f32,
    pub surface_h: f32,
    pub surface_c: f32,
    pub h2: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeDef {
    pub id: &'static str,
    pub name: &'static str,
    pub tag: &'static str,
    pub hue: Option<f32>,
    pub arc: f32,
    pub stops: Option<[f32; 4]>, // sky, indigo, violet, fuchsia
    pub heat: bool,              // Solar Magma lightness-to-hue ramp
    pub accent: f32,
    pub surface_h: f32,
    pub surface_c: f32,
    pub pill_role: Option<f32>,
    pub preview_bg: [[u8; 3]; 3],
}

pub const THEMES: &[ThemeDef] = &[
    ThemeDef {
        id: "indigo",
        name: "Cyber Índigo",
        tag: "Predeterminado",
        hue: None,
        arc: 1.0,
        stops: None,
        heat: false,
        accent: 155.0,
        surface_h: 285.0,
        surface_c: 1.0,
        pill_role: None,
        preview_bg: [[7, 8, 38], [18, 18, 65], [28, 28, 92]],
    },
    ThemeDef {
        id: "crimson-coral",
        name: "Crimson Coral",
        tag: "Destello Coral Neón",
        hue: Some(42.0),
        arc: 0.6,
        stops: None,
        heat: false,
        accent: 95.0,
        surface_h: 22.0,
        surface_c: 0.9,
        pill_role: None,
        preview_bg: [[24, 3, 7], [49, 6, 14], [74, 8, 21]],
    },
    ThemeDef {
        id: "crimson-amber",
        name: "Crimson Fuego",
        tag: "Destello Ámbar / Magma",
        hue: Some(50.0),
        arc: 1.0,
        stops: None,
        heat: false,
        accent: 205.0,
        surface_h: 45.0,
        surface_c: 0.75,
        pill_role: Some(96.0),
        preview_bg: [[24, 3, 7], [49, 9, 6], [74, 15, 5]],
    },
    ThemeDef {
        id: "crimson-ruby",
        name: "Crimson Rubí",
        tag: "Destello Rubí Profundo",
        hue: Some(34.0),
        arc: 0.5,
        stops: None,
        heat: false,
        accent: 85.0,
        surface_h: 15.0,
        surface_c: 1.1,
        pill_role: None,
        preview_bg: [[24, 3, 7], [49, 5, 16], [74, 6, 24]],
    },
    ThemeDef {
        id: "pink",
        name: "Cyber Sakura",
        tag: "Rosa Neón",
        hue: Some(350.0),
        arc: 1.4,
        stops: None,
        heat: false,
        accent: 165.0,
        surface_h: 340.0,
        surface_c: 0.85,
        pill_role: None,
        preview_bg: [[25, 5, 20], [54, 7, 41], [82, 9, 61]],
    },
    ThemeDef {
        id: "green",
        name: "Matrix Esmeralda",
        tag: "Verde Neón",
        hue: Some(150.0),
        arc: -1.0,
        stops: None,
        heat: false,
        accent: 345.0,
        surface_h: 160.0,
        surface_c: 0.8,
        pill_role: None,
        preview_bg: [[2, 20, 8], [5, 46, 22], [8, 71, 36]],
    },
    ThemeDef {
        id: "cyan",
        name: "Celeste Neón",
        tag: "Hielo Eléctrico",
        hue: Some(267.5),
        arc: 0.45,
        stops: None,
        heat: false,
        accent: 338.0,
        surface_h: 267.5,
        surface_c: 1.15,
        pill_role: None,
        preview_bg: [[2, 16, 26], [5, 42, 64], [8, 67, 102]],
    },
    ThemeDef {
        id: "orange",
        name: "Solar Magma",
        tag: "Atardecer",
        hue: Some(58.0),
        arc: 1.0,
        stops: Some([102.0, 88.0, 58.0, 30.0]),
        heat: true,
        accent: 98.0,
        surface_h: 34.0,
        surface_c: 0.95,
        pill_role: None,
        preview_bg: [[24, 8, 2], [58, 22, 4], [92, 36, 6]],
    },
    ThemeDef {
        id: "aurora",
        name: "Aurora Boreal",
        tag: "Verde y Violeta",
        hue: Some(165.0),
        arc: -1.0,
        stops: None,
        heat: false,
        accent: 305.0,
        surface_h: 230.0,
        surface_c: 1.1,
        pill_role: None,
        preview_bg: [[13, 8, 33], [23, 56, 74], [31, 20, 78]],
    },
];

pub fn normalize_id(id: &str) -> &'static str {
    let id = if id == "crimson" { "crimson-coral" } else { id };
    THEMES
        .iter()
        .find(|t| t.id == id)
        .map_or(DEFAULT_THEME, |t| t.id)
}

pub fn theme_index(id: &str) -> usize {
    let norm = normalize_id(id);
    THEMES.iter().position(|t| t.id == norm).unwrap_or(0)
}

pub fn next_theme_id(current: &str, step: isize) -> &'static str {
    let idx = theme_index(current) as isize;
    let n = THEMES.len() as isize;
    let next = (idx + step).rem_euclid(n) as usize;
    THEMES[next].id
}

#[derive(Clone, Copy, PartialEq)]
pub enum ActiveTheme {
    Preset(usize),
    Auto(AutoThemeDef),
}

impl Default for ActiveTheme {
    fn default() -> Self {
        Self::Preset(0)
    }
}

impl ActiveTheme {
    pub fn from_settings(id: &str, auto: bool, auto_def: Option<AutoThemeDef>) -> Self {
        if auto && let Some(def) = auto_def {
            Self::Auto(def)
        } else {
            Self::Preset(theme_index(id))
        }
    }

    pub fn is_default(self) -> bool {
        matches!(self, Self::Preset(0))
    }

    /// Packed uniform `[2 x vec4<f32>]` for `theme.wgsl`:
    /// `u[0] = [hue, arc, accent, mode]` (`mode`: 0 = indigo/off, 1 = arc, 2 = solar magma stops+heat)
    /// `u[1] = [surface_h, surface_c, pill_role_or_neg1, 0.0]`
    pub fn uniforms(self) -> [[f32; 4]; 2] {
        match self {
            Self::Preset(0) => [[0.0; 4]; 2],
            Self::Preset(i) => {
                let t = &THEMES[i.min(THEMES.len() - 1)];
                let Some(hue) = t.hue else {
                    return [[0.0; 4]; 2];
                };
                let mode = if t.heat { 2.0 } else { 1.0 };
                [
                    [hue, t.arc, t.accent, mode],
                    [t.surface_h, t.surface_c, t.pill_role.unwrap_or(-1.0), 0.0],
                ]
            }
            Self::Auto(def) => [
                [def.hue, def.arc, def.accent, 1.0],
                [def.surface_h, def.surface_c, -1.0, 1.0],
            ],
        }
    }
}

#[inline]
fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn to_gamma(c: f32) -> f32 {
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

pub fn rgb_to_oklch([r, g, b]: [u8; 3]) -> [f32; 3] {
    let lr = to_linear(r as f32 / 255.0);
    let lg = to_linear(g as f32 / 255.0);
    let lb = to_linear(b as f32 / 255.0);
    let l = (0.41222147 * lr + 0.53633254 * lg + 0.05144599 * lb).cbrt();
    let m = (0.2119035 * lr + 0.68069955 * lg + 0.10739696 * lb).cbrt();
    let s = (0.08830246 * lr + 0.28171884 * lg + 0.6299787 * lb).cbrt();
    let ok_l = 0.21045426 * l + 0.7936178 * m - 0.004072047 * s;
    let ok_a = 1.9779985 * l - 2.4285922 * m + 0.4505937 * s;
    let ok_b = 0.025904037 * l + 0.78277177 * m - 0.80867577 * s;
    let c = ok_a.hypot(ok_b);
    let h = (ok_b.atan2(ok_a).to_degrees() + 360.0) % 360.0;
    [ok_l, c, h]
}

#[inline]
fn oklch_to_linear([l_val, c_val, h_deg]: [f32; 3]) -> [f32; 3] {
    let rad = h_deg.to_radians();
    let a = c_val * rad.cos();
    let b = c_val * rad.sin();
    let l = (l_val + 0.39633778 * a + 0.21580376 * b).powi(3);
    let m = (l_val - 0.10556135 * a - 0.06385417 * b).powi(3);
    let s = (l_val - 0.08948418 * a - 1.2914855 * b).powi(3);
    [
        4.0767417 * l - 3.3077116 * m + 0.23096993 * s,
        -1.268438 * l + 2.6097574 * m - 0.3413194 * s,
        -0.0041960863 * l - 0.7034186 * m + 1.7076147 * s,
    ]
}

#[inline]
fn in_gamut(lin: [f32; 3]) -> bool {
    lin[0] >= -0.0005
        && lin[0] <= 1.0005
        && lin[1] >= -0.0005
        && lin[1] <= 1.0005
        && lin[2] >= -0.0005
        && lin[2] <= 1.0005
}

pub fn oklch_to_rgb([l_val, c_val, h_deg]: [f32; 3]) -> [u8; 3] {
    let mut lin = oklch_to_linear([l_val, c_val, h_deg]);
    if !in_gamut(lin) {
        let mut lo = 0.0;
        let mut hi = c_val;
        for _ in 0..20 {
            let mid = 0.5 * (lo + hi);
            if in_gamut(oklch_to_linear([l_val, mid, h_deg])) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lin = oklch_to_linear([l_val, lo, h_deg]);
    }
    lin.map(|v| (to_gamma(v.clamp(0.0, 1.0)).clamp(0.0, 1.0) * 255.0).round() as u8)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Accent,
    Surface,
    Arc,
}

fn family_of(rgb: [u8; 3]) -> Option<Family> {
    let [l, c, h] = rgb_to_oklch(rgb);
    if c < 0.045 && !(l < 0.30 && c >= 0.02 && h > 230.0 && h < 330.0) {
        return None;
    }
    if (135.0..225.0).contains(&h) {
        return Some(if l < 0.30 && h >= 166.0 {
            Family::Surface
        } else {
            Family::Accent
        });
    }
    if !(225.0..360.0).contains(&h) && !(0.0..10.0).contains(&h) {
        return None;
    }
    Some(if l < 0.30 { Family::Surface } else { Family::Arc })
}

struct CuspTable {
    cusps: [[f32; 2]; 360],
}

fn cusp_table() -> &'static CuspTable {
    static TABLE: OnceLock<CuspTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut cusps = [[0.5, 0.1]; 360];
        for (deg, slot) in cusps.iter_mut().enumerate() {
            let mut best = [0.5_f32, 0.0_f32];
            let mut l = 0.20_f32;
            while l <= 0.9901 {
                let mut lo = 0.0_f32;
                let mut hi = 0.4_f32;
                for _ in 0..16 {
                    let mid = 0.5 * (lo + hi);
                    let lin = oklch_to_linear([l, mid, deg as f32]);
                    if lin.iter().all(|&v| (0.0..=1.0).contains(&v)) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                if lo > best[1] {
                    best = [l, lo];
                }
                l += 0.01;
            }
            *slot = best;
        }
        CuspTable { cusps }
    })
}

fn max_chroma(l: f32, h: f32) -> f32 {
    let hh = h.round().rem_euclid(360.0);
    let ll = (l * 200.0).round() / 200.0;
    let mut lo = 0.0_f32;
    let mut hi = 0.4_f32;
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        if in_gamut(oklch_to_linear([ll, mid, hh])) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

#[inline]
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn signed(d: f32) -> f32 {
    (d + 540.0).rem_euclid(360.0) - 180.0
}

fn move_hue([l, c, h]: [f32; 3], h2: f32) -> [u8; 3] {
    let table = cusp_table();
    let [ls, cs] = table.cusps[(h.round() as isize).rem_euclid(360) as usize];
    let [lt, _] = table.cusps[(h2.round() as isize).rem_euclid(360) as usize];
    let lift = 0.3 + 0.55 * smooth(0.74, 0.95, lt);
    let vivid = (c / cs.max(1e-4)).min(1.0);
    let l_rel = if l <= ls {
        (l / ls.max(1e-4)) * lt
    } else {
        lt + ((l - ls) / (1.0 - ls).max(1e-4)) * (1.0 - lt)
    };
    let l2 = (l + lift * vivid * vivid * (l_rel - l)).min(l.max(l_rel));
    let sat = (c / max_chroma(l, h).max(1e-4)).min(1.0);
    oklch_to_rgb([l2, sat * max_chroma(l2, h2), h2.rem_euclid(360.0)])
}

fn arc_hue_auto(hue: f32, arc: f32, h: f32) -> f32 {
    hue + signed(h - 300.0).clamp(-32.0, 32.0) * arc
}

fn arc_hue(hue: f32, arc: f32, stops: Option<[f32; 4]>, h: f32) -> f32 {
    const VIOLET: f32 = 300.0;
    const KNOTS: [f32; 4] = [238.0, 272.0, 300.0, 335.0];
    let x = VIOLET + signed(h - VIOLET);
    let Some(st) = stops else {
        return hue + (x - VIOLET) * arc;
    };
    let mut ys = [0.0_f32; 4];
    ys[0] = st[0];
    for i in 1..4 {
        ys[i] = ys[i - 1] + signed(st[i] - ys[i - 1]);
    }
    let mut i = 0;
    while i < 2 && x > KNOTS[i + 1] {
        i += 1;
    }
    let t = (x - KNOTS[i]) / (KNOTS[i + 1] - KNOTS[i]);
    ys[i] + (ys[i + 1] - ys[i]) * t
}

fn heat_hue(hue: f32, arc: f32, stops: Option<[f32; 4]>, l: f32, h: f32) -> f32 {
    const K: [[f32; 2]; 5] = [
        [0.30, 24.0],
        [0.50, 38.0],
        [0.66, 58.0],
        [0.80, 84.0],
        [0.92, 100.0],
    ];
    let mut hh = K[0][1];
    if l >= K[4][0] {
        hh = K[4][1];
    } else {
        for i in 0..4 {
            if l >= K[i][0] && l < K[i + 1][0] {
                let t = smooth(K[i][0], K[i + 1][0], l);
                hh = K[i][1] + (K[i + 1][1] - K[i][1]) * t;
                break;
            }
        }
    }
    let a = arc_hue(hue, arc, stops, h);
    let w = (1.0 - smooth(0.34, 0.50, l) + smooth(0.80, 0.93, l)).min(1.0);
    a + (hh - a) * w
}

fn mix_lab(x: [u8; 3], y: [u8; 3], t: f32) -> [u8; 3] {
    let to_lab = |rgb| {
        let [l, c, h] = rgb_to_oklch(rgb);
        let r = h.to_radians();
        [l, c * r.cos(), c * r.sin()]
    };
    let a = to_lab(x);
    let b = to_lab(y);
    let m = [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ];
    oklch_to_rgb([
        m[0],
        m[1].hypot(m[2]),
        (m[2].atan2(m[1]).to_degrees() + 360.0) % 360.0,
    ])
}

fn auto_surface_rgb([l, c, h]: [f32; 3], surface_h: f32) -> [u8; 3] {
    let surf_l = l + 0.05 * (1.0 - (l / 0.40).min(1.0));
    let surf_c = c.max(0.03) * 1.15;
    oklch_to_rgb([surf_l, surf_c, surface_h + 0.25 * signed(h - 285.0)])
}

fn auto_vivid_l([l, c, _]: [f32; 3]) -> f32 {
    (l + 0.10 * smooth(0.04, 0.18, c) * (1.0 - l)).min(0.88)
}

pub fn themed_rgb_raw(
    rgb: [u8; 3],
    hue: f32,
    arc: f32,
    stops: Option<[f32; 4]>,
    heat: bool,
    accent: f32,
    surface_h: f32,
    surface_c: f32,
    auto_boost: bool,
) -> [u8; 3] {
    let Some(fam) = family_of(rgb) else {
        return rgb;
    };
    let [l, c, h] = rgb_to_oklch(rgb);
    if fam == Family::Accent {
        let boosted_l = if auto_boost { (l + 0.06 * (1.0 - l)).min(0.90) } else { l };
        return move_hue([boosted_l, c, h], accent + 0.25 * signed(h - 155.0));
    }
    let surface = if auto_boost {
        auto_surface_rgb([l, c, h], surface_h)
    } else {
        oklch_to_rgb([l, c * surface_c, surface_h + 0.25 * signed(h - 285.0)])
    };
    if fam == Family::Surface && !(205.0..=360.0).contains(&h) {
        return surface;
    }
    let target_h = if heat {
        heat_hue(hue, arc, stops, l, h)
    } else if auto_boost {
        arc_hue_auto(hue, arc, h)
    } else {
        arc_hue(hue, arc, stops, h)
    };
    let vl = if auto_boost { auto_vivid_l([l, c, h]) } else { l };
    let vc = if auto_boost { c * 1.12 } else { c };
    let vivid = move_hue([vl, vc, h], target_h);
    let t = smooth(0.14, 0.42, l);
    if t >= 1.0 {
        vivid
    } else if t <= 0.0 {
        surface
    } else {
        mix_lab(surface, vivid, t)
    }
}

fn themed_arc_rgb(
    rgb: [u8; 3],
    hue: f32,
    arc: f32,
    stops: Option<[f32; 4]>,
    heat: bool,
    surface_h: f32,
    surface_c: f32,
    auto_boost: bool,
) -> [u8; 3] {
    let [l, c, h] = rgb_to_oklch(rgb);
    let surface = if auto_boost {
        auto_surface_rgb([l, c, h], surface_h)
    } else {
        oklch_to_rgb([l, c * surface_c, surface_h + 0.25 * signed(h - 285.0)])
    };
    let target_h = if heat {
        heat_hue(hue, arc, stops, l, h)
    } else if auto_boost {
        arc_hue_auto(hue, arc, h)
    } else {
        arc_hue(hue, arc, stops, h)
    };
    let vl = if auto_boost { auto_vivid_l([l, c, h]) } else { l };
    let vc = if auto_boost { c * 1.12 } else { c };
    let vivid = move_hue([vl, vc, h], target_h);
    let t = smooth(0.14, 0.42, l);
    if t >= 1.0 {
        vivid
    } else if t <= 0.0 {
        surface
    } else {
        mix_lab(surface, vivid, t)
    }
}

/// Samples `#cardGodStrokeGrad` (`instance-icon-stroke.rgb`, `t` in `0.0..=1.0`),
/// keeping the exact selected-instance gradient for Cyber Índigo and remapping
/// all stops seamlessly into `active` for every other theme.
pub fn card_god_stroke_rgb(t_01: f32, active: ActiveTheme) -> [u8; 3] {
    const RAMP: &[u8; 256 * 3] = include_bytes!("profile/instance-icon-stroke.rgb");
    let pos = t_01.clamp(0.0, 1.0) * 255.0;
    let i = (pos as usize).min(255);
    let j = (i + 1).min(255);
    let f = pos.fract();
    let base = [0, 1, 2].map(|ch| {
        let a = f32::from(RAMP[i * 3 + ch]);
        let b = f32::from(RAMP[j * 3 + ch]);
        (a + (b - a) * f).round() as u8
    });
    match active {
        ActiveTheme::Preset(0) => base,
        ActiveTheme::Preset(idx) => {
            let t = &THEMES[idx.min(THEMES.len() - 1)];
            let Some(hue) = t.hue else { return base };
            themed_arc_rgb(base, hue, t.arc, t.stops, t.heat, t.surface_h, t.surface_c, false)
        }
        ActiveTheme::Auto(def) => {
            themed_arc_rgb(base, def.hue, def.arc, None, false, def.surface_h, def.surface_c, true)
        }
    }
}

pub fn preview_dots(theme_idx: usize) -> [[u8; 3]; 3] {
    const BASE: [[u8; 3]; 3] = [[168, 85, 247], [56, 189, 248], [217, 70, 239]];
    let t = &THEMES[theme_idx.min(THEMES.len() - 1)];
    let Some(hue) = t.hue else {
        return BASE;
    };
    BASE.map(|rgb| {
        themed_rgb_raw(
            rgb,
            hue,
            t.arc,
            t.stops,
            t.heat,
            t.accent,
            t.surface_h,
            t.surface_c,
            false,
        )
    })
}

pub fn map_rgb(rgb: [u8; 3], active: ActiveTheme) -> [u8; 3] {
    match active {
        ActiveTheme::Preset(0) => rgb,
        ActiveTheme::Preset(i) => {
            let t = &THEMES[i.min(THEMES.len() - 1)];
            let Some(hue) = t.hue else { return rgb };
            themed_rgb_raw(
                rgb,
                hue,
                t.arc,
                t.stops,
                t.heat,
                t.accent,
                t.surface_h,
                t.surface_c,
                false,
            )
        }
        ActiveTheme::Auto(def) => themed_rgb_raw(
            rgb,
            def.hue,
            def.arc,
            None,
            false,
            def.accent,
            def.surface_h,
            def.surface_c,
            true,
        ),
    }
}

struct ColorCache {
    active: ActiveTheme,
    entries: std::collections::HashMap<u32, [u8; 3]>,
}

/// Fast memoized remap for `egui::Color32` (handles premultiplied alpha accurately).
pub fn map_color32(color: Color32, active: ActiveTheme) -> Color32 {
    if active.is_default() || color.a() == 0 {
        return color;
    }
    let a = color.a();
    let [r, g, b] = if a == 255 {
        [color.r(), color.g(), color.b()]
    } else {
        let inv = 255.0 / a as f32;
        [
            ((color.r() as f32 * inv).round().clamp(0.0, 255.0)) as u8,
            ((color.g() as f32 * inv).round().clamp(0.0, 255.0)) as u8,
            ((color.b() as f32 * inv).round().clamp(0.0, 255.0)) as u8,
        ]
    };
    let key = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    static CACHE: OnceLock<Mutex<ColorCache>> = OnceLock::new();
    let lock = CACHE.get_or_init(|| {
        Mutex::new(ColorCache {
            active: ActiveTheme::Preset(0),
            entries: std::collections::HashMap::with_capacity(256),
        })
    });
    let mapped = if let Ok(mut guard) = lock.lock() {
        if guard.active != active {
            guard.active = active;
            guard.entries.clear();
        }
        if let Some(&hit) = guard.entries.get(&key) {
            hit
        } else {
            let out = map_rgb([r, g, b], active);
            if guard.entries.len() < 4096 {
                guard.entries.insert(key, out);
            }
            out
        }
    } else {
        map_rgb([r, g, b], active)
    };
    Color32::from_rgba_unmultiplied(mapped[0], mapped[1], mapped[2], a)
}

/// Remaps tessellated `egui` primitives in place for all UI meshes (`TextureId::default()`
/// and monochrome icon atlases), skipping photos/covers/skins (`preserve_textures`).
pub fn apply_to_primitives(
    jobs: &mut [egui::ClippedPrimitive],
    active: ActiveTheme,
    preserve_textures: &[egui::TextureId],
) {
    if active.is_default() {
        return;
    }
    for job in jobs {
        let egui::epaint::Primitive::Mesh(mesh) = &mut job.primitive else {
            continue;
        };
        if mesh.texture_id != egui::TextureId::default()
            && preserve_textures.contains(&mesh.texture_id)
        {
            continue;
        }
        for v in &mut mesh.vertices {
            v.color = map_color32(v.color, active);
        }
    }
}

/// Extracts dominant OKLCH theme parameters from RGBA8 or BGRA8 pixels (`stride_px >= 1`).
pub fn theme_from_pixels(px: &[u8], bgra: bool, stride_px: usize) -> Option<AutoThemeDef> {
    const BINS: usize = 72;
    let mut hist_all = [0.0_f64; BINS];
    let mut hist_vivid = [0.0_f64; BINS];
    let mut total_all = 0.0_f64;
    let mut vivid_px = 0_usize;
    let mut sampled_px = 0_usize;
    let step = stride_px.max(1) * 4;
    let mut i = 0;
    while i + 3 < px.len() {
        let rgb = if bgra {
            [px[i + 2], px[i + 1], px[i]]
        } else {
            [px[i], px[i + 1], px[i + 2]]
        };
        sampled_px += 1;
        let [l, c, h] = rgb_to_oklch(rgb);
        let bin = ((h / (360.0 / BINS as f32)).floor() as usize) % BINS;
        if (0.12..=0.97).contains(&l) && c >= 0.03 {
            let w = (c as f64).powf(2.0) * (0.4 + l as f64);
            hist_all[bin] += w;
            total_all += w;
        }
        if (0.22..=0.96).contains(&l) && c >= 0.145 {
            let wv = ((c - 0.08) as f64).powf(2.6) * (0.35 + (l as f64).powf(0.8));
            hist_vivid[bin] += wv;
            vivid_px += 1;
        }
        i += step;
    }
    if total_all < 1e-3 {
        return None;
    }
    let smooth_hist = |hist: &[f64; BINS]| -> [f64; BINS] {
        let mut smoothed = [0.0_f64; BINS];
        for idx in 0..BINS {
            let mut s = 0.0;
            for k in -3_isize..=3 {
                let b = (idx as isize + k).rem_euclid(BINS as isize) as usize;
                s += hist[b] * (4 - k.abs()) as f64;
            }
            smoothed[idx] = s;
        }
        smoothed
    };
    let sm_all = smooth_hist(&hist_all);
    let sm_viv = smooth_hist(&hist_vivid);
    let peak_of = |smoothed: &[f64; BINS], skip: Option<f32>| -> Option<usize> {
        let mut best: Option<usize> = None;
        for idx in 0..BINS {
            let h = idx as f32 * (360.0 / BINS as f32);
            if let Some(sk) = skip
                && signed(h - sk).abs() < 50.0
            {
                continue;
            }
            if best.is_none_or(|b| smoothed[idx] > smoothed[b]) {
                best = Some(idx);
            }
        }
        best
    };
    let use_vivid = vivid_px >= (sampled_px / 120).max(8);
    let primary_sm = if use_vivid { &sm_viv } else { &sm_all };
    let p1 = peak_of(primary_sm, None).filter(|&b| primary_sm[b] > 0.0)
        .or_else(|| peak_of(&sm_all, None))?;
    let h1 = p1 as f32 * (360.0 / BINS as f32) + 2.5;
    let p2_ref = peak_of(&sm_all, None).unwrap_or(p1);
    let p2 = peak_of(&sm_all, Some(h1));
    let h2 = p2
        .filter(|&idx| sm_all[idx] > sm_all[p2_ref] * 0.22)
        .map(|idx| idx as f32 * (360.0 / BINS as f32) + 2.5);

    // Keep the tonal arc concentrated around the hero color so animated borders
    // shimmer smoothly within one harmonious family (never swinging into clashing blues).
    // Preserve the +48 deg cohesive accent shift so blue wallpapers retain their pink/orchid
    // accent and vice-versa without dragging far complementary blues into borders.
    let green_band = (95.0..=180.0).contains(&h1);
    let mut arc = if green_band { -0.52_f32 } else { 0.50_f32 };
    let accent = (h1 + 48.0).rem_euclid(360.0);
    if let Some(second) = h2 {
        let d = signed(second - h1);
        if d.abs() <= 50.0 {
            arc = (d / 65.0).clamp(-0.55, 0.55);
            if arc.abs() < 0.38 {
                arc = (if arc >= 0.0 { 1.0 } else { -1.0 }) * 0.38;
            }
        }
    }
    let surface_h = if (95.0..=145.0).contains(&h1) {
        (h1 + 14.0).rem_euclid(360.0)
    } else {
        h1
    };
    Some(AutoThemeDef {
        hue: h1,
        arc,
        accent,
        surface_h,
        surface_c: 1.05,
        h2,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indigo_is_exact_identity() {
        for sample in [[4, 4, 22], [168, 85, 247], [0, 245, 212], [239, 68, 68], [255, 255, 255]] {
            assert_eq!(map_rgb(sample, ActiveTheme::Preset(0)), sample);
        }
    }

    #[test]
    fn themes_remap_violet_and_preserve_neutrals_and_errors() {
        for i in 1..THEMES.len() {
            let mapped = map_rgb([168, 85, 247], ActiveTheme::Preset(i));
            assert_ne!(mapped, [168, 85, 247], "theme {} must remap violet", THEMES[i].id);
            // Pure white and neutral slate stay unchanged.
            assert_eq!(map_rgb([255, 255, 255], ActiveTheme::Preset(i)), [255, 255, 255]);
            assert_eq!(map_rgb([148, 163, 184], ActiveTheme::Preset(i)), [148, 163, 184]);
            // Semantic red error stays unchanged.
            assert_eq!(map_rgb([239, 68, 68], ActiveTheme::Preset(i)), [239, 68, 68]);
        }
    }

    #[test]
    fn auto_theme_extracts_dominant_wallpaper_hue() {
        let mut cobalt = Vec::with_capacity(64 * 4);
        for _ in 0..64 {
            cobalt.extend_from_slice(&[24, 92, 235, 255]);
        }
        let def = theme_from_pixels(&cobalt, false, 1).expect("cobalt theme");
        assert!(def.hue > 230.0 && def.hue < 280.0, "expected blue hue, got {}", def.hue);
        assert!(theme_from_pixels(&[128, 128, 128, 255].repeat(32), false, 1).is_none());

        // A large washed-out sky blue background with vivid neon lime accents should pick lime.
        let mut sky_lime = Vec::with_capacity(200 * 4);
        for _ in 0..180 {
            sky_lime.extend_from_slice(&[135, 195, 245, 255]);
        }
        for _ in 0..20 {
            sky_lime.extend_from_slice(&[165, 240, 20, 255]);
        }
        let lime_def = theme_from_pixels(&sky_lime, false, 1).expect("lime accent theme");
        assert!(
            lime_def.hue > 105.0 && lime_def.hue < 145.0,
            "expected lime hue over pastel sky, got {}",
            lime_def.hue
        );

        // A pink hero wallpaper with blue background must keep animated borders harmonious pink (never blue).
        let mut pink_blue = Vec::with_capacity(200 * 4);
        for _ in 0..120 {
            pink_blue.extend_from_slice(&[245, 70, 175, 255]);
        }
        for _ in 0..80 {
            pink_blue.extend_from_slice(&[55, 165, 250, 255]);
        }
        let pink_def = theme_from_pixels(&pink_blue, false, 1).expect("pink theme");
        assert!(pink_def.hue > 315.0 || pink_def.hue < 15.0, "expected pink hue, got {}", pink_def.hue);
        assert!(
            signed(pink_def.accent - pink_def.hue).abs() <= 50.0,
            "auto accent should stay harmonious near hero hue: {:?}",
            pink_def
        );
        for step in 0..=16 {
            let [r, g, b] = card_god_stroke_rgb(step as f32 / 16.0, ActiveTheme::Auto(pink_def));
            let [_, _, h] = rgb_to_oklch([r, g, b]);
            assert!(
                !(160.0..=285.0).contains(&h),
                "pink auto animated border stop {step} drifted into blue/cyan (hue={h})"
            );
        }

        // Cyan animated border pills (Crear/Editar Instancia, Grupos, Amigos, Wallpapers)
        // must keep all stops in one harmonious accent family without splitting to blue.
        let indigo_pink_accent = theme_from_pixels(&cobalt, false, 1).expect("indigo pink accent");
        for stop in [
            [7, 101, 115],
            [0, 168, 181],
            [0, 240, 230],
            [126, 252, 246],
            [0, 229, 223],
            [8, 145, 178],
            [7, 56, 67],
            [0, 235, 226],
        ] {
            let mapped = map_rgb(stop, ActiveTheme::Auto(indigo_pink_accent));
            let [_, _, h] = rgb_to_oklch(mapped);
            assert!(
                h >= 285.0 && h <= 345.0,
                "cyan pill stop {:?} split out of pink accent band: mapped={:?} (hue={h})",
                stop,
                mapped
            );
        }
    }

    #[test]
    fn preview_dots_match_legacy_palette_js() {
        assert_eq!(preview_dots(0), [[168, 85, 247], [56, 189, 248], [217, 70, 239]]);
        let expected_pink: [[u8; 3]; 3] = [[242, 40, 146], [105, 167, 248], [241, 85, 93]];
        let got_pink = preview_dots(4);
        for d in 0..3 {
            for c in 0..3 {
                assert!(
                    (i16::from(got_pink[d][c]) - i16::from(expected_pink[d][c])).abs() <= 2,
                    "pink dot {d} ch {c}: got {:?}, expected {:?}",
                    got_pink,
                    expected_pink
                );
            }
        }
    }
}

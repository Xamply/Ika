//! The Gestor's icons: the very SVG paths of `src/sections/manager.js` (24x24 viewBox, round
//! strokes), parsed once and stroked with egui.

use egui::{Color32, Painter, Pos2, Shape, Stroke, pos2};
use std::collections::HashMap;
use std::sync::OnceLock;

pub const STAR_FILLED: &str = "M12 2l3.09 6.26L22 9.27l-5 4.87 1.18 6.88L12 17.77l-6.18 3.25L7 14.14 2 9.27l6.91-1.01L12 2z";
pub const DOTS: &str = "M12 5.5h.01M12 12h.01M12 18.5h.01";
pub const COPY: &str = "M9 9h10a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V10a1 1 0 0 1 1-1zM5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1";
pub const TRASH: &str = "M4 7h16M10 11v6M14 11v6M5.5 7l1 12a2 2 0 0 0 2 2h7a2 2 0 0 0 2-2l1-12M9 7V4h6v3";
pub const CHEV_DOWN: &str = "M6 9l6 6l6-6";
pub const CHEV_RIGHT: &str = "m9 6 6 6-6 6";
pub const CHECK: &str = "M5 12.5l4.5 4.5L19 7";
pub const REFRESH: &str = "M20 11a8 8 0 0 0-14.6-4.5M4 4v4h4M4 13a8 8 0 0 0 14.6 4.5M20 20v-4h-4";
pub const LAYERS: &str = "M12 3l9 4.5l-9 4.5l-9-4.5zM3 12l9 4.5l9-4.5M3 16.5l9 4.5l9-4.5";
pub const POWER: &str = "M7 7h10a5 5 0 0 1 0 10H7A5 5 0 0 1 7 7zM7 10a2 2 0 1 0 0 4a2 2 0 1 0 0-4z";
pub const PUZZLE: &str = "M10 4a2 2 0 1 1 4 0v1h3a1 1 0 0 1 1 1v3h1a2 2 0 1 1 0 4h-1v3a1 1 0 0 1-1 1h-3v-1a2 2 0 1 0-4 0v1H7a1 1 0 0 1-1-1v-3H5a2 2 0 1 1 0-4h1V6a1 1 0 0 1 1-1h3z";
pub const SUN: &str = "M12 4V2M12 22v-2M4 12H2M22 12h-2M5.6 5.6 4.2 4.2M19.8 19.8l-1.4-1.4M5.6 18.4l-1.4 1.4M19.8 4.2l-1.4 1.4M12 7a5 5 0 1 0 0 10a5 5 0 1 0 0-10z";
pub const IMAGE: &str = "M4 16l4.586-4.586a2 2 0 012.828 0L16 16m-2-2l1.586-1.586a2 2 0 012.828 0L20 14m-6-6h.01M6 20h12a2 2 0 002-2V6a2 2 0 00-2-2H6a2 2 0 00-2 2v12a2 2 0 002 2z";
pub const CUBE: &str = "M12 3l8 4.5v9L12 21l-8-4.5v-9zM12 12l8-4.5M12 12v9M12 12L4 7.5";
pub const ANVIL: &str = "M3 7h13l3 3v1h-6v3l3 4H7l3-4v-3H6a3 3 0 0 1-3-3z";
pub const COFFEE: &str = "M5 9h11v5a5 5 0 0 1-5 5H10a5 5 0 0 1-5-5zM16 10h1.5a2.5 2.5 0 0 1 0 5H16M8.5 3c-1 1.2 1 2 0 3.5M12 3c-1 1.2 1 2 0 3.5";
pub const CLOUD: &str = "M7 18h10a4 4 0 0 0 .5-8a6 6 0 0 0-11.5 1.5A3.5 3.5 0 0 0 7 18zM12 11v5M9.5 14l2.5 2.5l2.5-2.5";
pub const TOOL: &str = "M14.5 3.5a5 5 0 0 0-4.3 7.1l-6.7 6.7a1.9 1.9 0 0 0 2.7 2.7l6.7-6.7a5 5 0 0 0 7.1-4.3l-3 1.5l-2.5-.5l-.5-2.5z";
pub const COG: &str = "M12 8.5a3.5 3.5 0 1 0 0 7a3.5 3.5 0 1 0 0-7zM12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1";
pub const FOLDER: &str = "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z";
pub const UPLOAD: &str = "M12 15V4M7.5 8.5L12 4l4.5 4.5M5 15v4h14v-4";
pub const DOWNLOAD: &str = "M12 4v11M7.5 10.5 12 15l4.5-4.5M5 19h14";
pub const DL_ARROW: &str = "M12 4v11M7.5 10.5 12 15l4.5-4.5";
pub const DL_TRAY: &str = "M5 19h14";
pub const EXTERNAL: &str = "M14 5h5v5M19 5l-8 8M11 6H6v12h12v-5";
pub const EDIT: &str = "M4 20h4L19 9l-4-4L4 16zM14 6l4 4";
pub const X: &str = "M6 6l12 12M18 6L6 18";
pub const FILE: &str = "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5M9 13h6M9 17h4";
pub const INFO: &str = "M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18zM12 11v5M12 7.5h.01";
pub const UP: &str = "m6 15 6-6 6 6";
pub const DOWN: &str = "m6 9 6 6 6-6";
pub const PLUS: &str = "M12 5v14M5 12h14";
pub const MINUS: &str = "M5 12h14";
pub const SEND: &str = "M22 2L11 13M22 2l-7 20-4-9-9-4 20-7z";
pub const SEARCH: &str = "M11 4a7 7 0 1 0 0 14a7 7 0 1 0 0-14zM20 20l-4-4";
pub const GRID: &str = "M4 4h6.5v6.5H4zM13.5 4H20v6.5h-6.5zM4 13.5h6.5V20H4zM13.5 13.5H20V20h-6.5z";
pub const CLOCK: &str = "M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0-20zM12 6v6l4 2";
// the layer labels' icons, in parts (LAYER_ICONS)
pub const L_PACK_TOP: &str = "M12 3l9 4.5l-9 4.5l-9-4.5z";
pub const L_PACK_MID: &str = "M3 12l9 4.5l9-4.5";
pub const L_PACK_BOT: &str = "M3 16.5l9 4.5l9-4.5";
pub const L_SPARKS: &str = "M21.5 2.5l-1.6 1.6M22.5 7h-2M17 1.5v2";
pub const L_PAGE: &str = "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8zM14 3v5h5";
pub const L_LINE1: &str = "M9 13h6";
pub const L_LINE2: &str = "M9 17h4";
pub const L_CUBE: &str = "M12 3l8 4.5v9L12 21l-8-4.5v-9z";

/// Polylines of a path in its 24x24 space (each subpath one list, `true` when closed).
pub type Lines = Vec<(Vec<Pos2>, bool)>;

fn cache() -> &'static std::sync::Mutex<HashMap<&'static str, std::sync::Arc<Lines>>> {
    static C: OnceLock<std::sync::Mutex<HashMap<&'static str, std::sync::Arc<Lines>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

pub fn lines(d: &'static str) -> std::sync::Arc<Lines> {
    let mut c = cache().lock().unwrap();
    c.entry(d).or_insert_with(|| std::sync::Arc::new(parse(d))).clone()
}

fn numbers(s: &str) -> Vec<f32> {
    // SVG number grammar: "4.586-4.586", ".5.5", "012.828" (arc flags packed)
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'-' || c == b'+' || c == b'.' || c.is_ascii_digit() {
            let start = i;
            i += 1;
            let mut dot = c == b'.';
            while i < b.len() {
                let d = b[i];
                if d.is_ascii_digit() {
                    i += 1;
                } else if d == b'.' && !dot {
                    dot = true;
                    i += 1;
                } else if (d == b'e' || d == b'E') && i + 1 < b.len() {
                    i += 1;
                    if b[i] == b'-' || b[i] == b'+' {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            out.push(s[start..i].parse().unwrap_or(0.0));
        } else {
            i += 1;
        }
    }
    out
}

/// Arc flags may be written without separators ("0 012.828"): split such numbers.
fn arc_args(raw: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let toks: Vec<f32> = numbers(raw);
    // re-tokenise when flags were packed: walk the string char by char per arc parameter
    let b = raw.as_bytes();
    let mut i = 0;
    let mut param = 0;
    let mut tmp = String::new();
    let flush = |tmp: &mut String, out: &mut Vec<f32>| {
        if !tmp.is_empty() {
            out.push(tmp.parse().unwrap_or(0.0));
            tmp.clear();
        }
    };
    while i < b.len() {
        let c = b[i] as char;
        let p = param % 7;
        if p == 3 || p == 4 {
            if c == '0' || c == '1' {
                out.push(if c == '1' { 1.0 } else { 0.0 });
                param += 1;
            }
            i += 1;
            continue;
        }
        if c == '-' || c == '+' {
            if !tmp.is_empty() && !tmp.ends_with('e') {
                flush(&mut tmp, &mut out);
                param += 1;
                if param % 7 == 3 || param % 7 == 4 {
                    continue;
                }
            }
            tmp.push(c);
        } else if c.is_ascii_digit() || c == 'e' {
            tmp.push(c);
        } else if c == '.' {
            if tmp.contains('.') {
                flush(&mut tmp, &mut out);
                param += 1;
            }
            tmp.push(c);
        } else if !tmp.is_empty() {
            flush(&mut tmp, &mut out);
            param += 1;
        }
        i += 1;
    }
    if !tmp.is_empty() {
        out.push(tmp.parse().unwrap_or(0.0));
    }
    if out.len() % 7 == 0 { out } else { toks }
}

fn arc(out: &mut Vec<Pos2>, p0: Pos2, rx: f32, ry: f32, rot: f32, large: bool, sweep: bool, p1: Pos2) {
    if rx.abs() < 1e-4 || ry.abs() < 1e-4 {
        out.push(p1);
        return;
    }
    let (s, c) = rot.to_radians().sin_cos();
    let dx = (p0.x - p1.x) / 2.0;
    let dy = (p0.y - p1.y) / 2.0;
    let x1 = c * dx + s * dy;
    let y1 = -s * dx + c * dy;
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    let l = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if l > 1.0 {
        rx *= l.sqrt();
        ry *= l.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut k = (num / den.max(1e-9)).sqrt();
    if large == sweep {
        k = -k;
    }
    let cx1 = k * rx * y1 / ry;
    let cy1 = -k * ry * x1 / rx;
    let cx = c * cx1 - s * cy1 + (p0.x + p1.x) / 2.0;
    let cy = s * cx1 + c * cy1 + (p0.y + p1.y) / 2.0;
    let ang = |ux: f32, uy: f32| uy.atan2(ux);
    let t0 = ang((x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dt = ang((-x1 - cx1) / rx, (-y1 - cy1) / ry) - t0;
    let tau = std::f32::consts::TAU;
    if sweep && dt < 0.0 {
        dt += tau;
    } else if !sweep && dt > 0.0 {
        dt -= tau;
    }
    let n = ((dt.abs() / tau) * 32.0).ceil().max(4.0) as usize;
    for i in 1..=n {
        let t = t0 + dt * i as f32 / n as f32;
        let (st, ct) = t.sin_cos();
        out.push(pos2(cx + rx * ct * c - ry * st * s, cy + rx * ct * s + ry * st * c));
    }
}

pub fn parse(d: &str) -> Lines {
    let mut out: Lines = Vec::new();
    let mut cur: Vec<Pos2> = Vec::new();
    let mut p = pos2(0.0, 0.0);
    let mut start = p;
    let mut last_ctrl: Option<Pos2> = None;
    let b = d.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if !c.is_ascii_alphabetic() {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && !(b[j] as char).is_ascii_alphabetic() {
            j += 1;
        }
        let args_s = &d[i + 1..j];
        let rel = c.is_ascii_lowercase();
        let up = c.to_ascii_uppercase();
        let args = if up == 'A' { arc_args(args_s) } else { numbers(args_s) };
        let at = |p: Pos2, x: f32, y: f32| if rel { pos2(p.x + x, p.y + y) } else { pos2(x, y) };
        match up {
            'M' => {
                if cur.len() > 1 {
                    out.push((std::mem::take(&mut cur), false));
                }
                cur.clear();
                for (k, ch) in args.chunks(2).enumerate() {
                    if ch.len() < 2 {
                        break;
                    }
                    p = at(p, ch[0], ch[1]);
                    if k == 0 {
                        start = p;
                    }
                    cur.push(p);
                }
                last_ctrl = None;
            }
            'L' => {
                for ch in args.chunks(2) {
                    if ch.len() < 2 {
                        break;
                    }
                    p = at(p, ch[0], ch[1]);
                    cur.push(p);
                }
                last_ctrl = None;
            }
            'H' => {
                for x in &args {
                    p = pos2(if rel { p.x + x } else { *x }, p.y);
                    cur.push(p);
                }
                last_ctrl = None;
            }
            'V' => {
                for y in &args {
                    p = pos2(p.x, if rel { p.y + y } else { *y });
                    cur.push(p);
                }
                last_ctrl = None;
            }
            'C' | 'S' | 'Q' | 'T' => {
                let n = match up {
                    'C' => 6,
                    'S' | 'Q' => 4,
                    _ => 2,
                };
                for ch in args.chunks(n) {
                    if ch.len() < n {
                        break;
                    }
                    let p0 = p;
                    let (c1, c2, end) = match up {
                        'C' => (at(p, ch[0], ch[1]), at(p, ch[2], ch[3]), at(p, ch[4], ch[5])),
                        'S' => {
                            let c1 = last_ctrl.map_or(p, |q| pos2(2.0 * p.x - q.x, 2.0 * p.y - q.y));
                            (c1, at(p, ch[0], ch[1]), at(p, ch[2], ch[3]))
                        }
                        'Q' => {
                            let q = at(p, ch[0], ch[1]);
                            let e = at(p, ch[2], ch[3]);
                            (pos2(p.x + 2.0 / 3.0 * (q.x - p.x), p.y + 2.0 / 3.0 * (q.y - p.y)), pos2(e.x + 2.0 / 3.0 * (q.x - e.x), e.y + 2.0 / 3.0 * (q.y - e.y)), e)
                        }
                        _ => {
                            let e = at(p, ch[0], ch[1]);
                            (p, e, e)
                        }
                    };
                    for s in 1..=12 {
                        let t = s as f32 / 12.0;
                        let m = 1.0 - t;
                        let x = m * m * m * p0.x + 3.0 * m * m * t * c1.x + 3.0 * m * t * t * c2.x + t * t * t * end.x;
                        let y = m * m * m * p0.y + 3.0 * m * m * t * c1.y + 3.0 * m * t * t * c2.y + t * t * t * end.y;
                        cur.push(pos2(x, y));
                    }
                    last_ctrl = Some(c2);
                    p = end;
                }
            }
            'A' => {
                for ch in args.chunks(7) {
                    if ch.len() < 7 {
                        break;
                    }
                    let end = at(p, ch[5], ch[6]);
                    arc(&mut cur, p, ch[0], ch[1], ch[2], ch[3] != 0.0, ch[4] != 0.0, end);
                    p = end;
                }
                last_ctrl = None;
            }
            'Z' => {
                if cur.len() > 1 {
                    out.push((std::mem::take(&mut cur), true));
                }
                p = start;
                cur = vec![p];
                last_ctrl = None;
            }
            _ => {}
        }
        i = j;
    }
    if cur.len() > 1 {
        out.push((cur, false));
    }
    // dots: "h.01" paths become tiny segments, drawn as round dots by the stroke
    out
}

/// Strokes a path into `size` points centred on `c` (round caps and joins, like the SVGs).
pub fn draw(p: &Painter, d: &'static str, c: Pos2, size: f32, color: Color32, width: f32) {
    draw_xf(p, d, c, size, color, width, |q| q);
}

/// As `draw`, with a transform of the 24x24 points first (the hover motions of the label icons).
pub fn draw_xf(p: &Painter, d: &'static str, c: Pos2, size: f32, color: Color32, width: f32, xf: impl Fn(Pos2) -> Pos2) {
    let k = size / 24.0;
    let w = width * k;
    let map = |q: Pos2| {
        let q = xf(q);
        pos2(c.x + (q.x - 12.0) * k, c.y + (q.y - 12.0) * k)
    };
    for (pts, closed) in lines(d).iter() {
        let pts: Vec<Pos2> = pts.iter().map(|&q| map(q)).collect();
        if pts.len() == 2 && pts[0].distance(pts[1]) < 0.5 * k.max(0.01) {
            p.circle_filled(pts[0], w * 0.5, color);
            continue;
        }
        for q in &pts {
            p.circle_filled(*q, w * 0.5, color);
        }
        if *closed {
            p.add(Shape::closed_line(pts, Stroke::new(w, color)));
        } else {
            p.add(Shape::line(pts, Stroke::new(w, color)));
        }
    }
}

/// Fills a closed path (filled star, play).
pub fn fill(p: &Painter, d: &'static str, c: Pos2, size: f32, color: Color32) {
    let k = size / 24.0;
    for (pts, _) in lines(d).iter() {
        let pts: Vec<Pos2> = pts.iter().map(|q| pos2(c.x + (q.x - 12.0) * k, c.y + (q.y - 12.0) * k)).collect();
        // concave outlines (the star) as a fan from their centre
        let n = pts.len();
        if n < 3 {
            continue;
        }
        let ctr = pts.iter().fold(egui::Vec2::ZERO, |a, q| a + q.to_vec2()) / n as f32;
        let mut mesh = egui::Mesh::default();
        mesh.vertices.push(egui::epaint::Vertex { pos: ctr.to_pos2(), uv: egui::epaint::WHITE_UV, color });
        for q in &pts {
            mesh.vertices.push(egui::epaint::Vertex { pos: *q, uv: egui::epaint::WHITE_UV, color });
        }
        for i in 0..n as u32 {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n as u32);
        }
        p.add(Shape::mesh(mesh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_legacy_icons() {
        for d in [DOTS, COPY, TRASH, REFRESH, POWER, PUZZLE, SUN, IMAGE, CUBE, COFFEE, CLOUD, TOOL, COG, FOLDER, FILE, INFO, SEND, SEARCH, CLOCK] {
            let l = parse(d);
            assert!(!l.is_empty(), "{d}");
            for (pts, _) in &l {
                for q in pts {
                    assert!(q.x > -2.0 && q.x < 26.0 && q.y > -2.0 && q.y < 26.0, "{d}: {q:?}");
                }
            }
        }
        // "a2 2 0 012.828 0": flags packed against the next number
        let l = parse(IMAGE);
        assert!(l.iter().all(|(pts, _)| pts.iter().all(|q| q.x <= 20.5)));
    }
}

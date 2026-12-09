//! Crisp vector icons matching every SVG in Comparador (index.html & comparador.js).

use egui::{Color32, Painter, Pos2, Rect, Stroke, pos2, vec2};
use std::f32::consts::TAU;

fn pt(center: Pos2, scale: f32, x: f32, y: f32) -> Pos2 {
    pos2(center.x + (x - 12.0) * scale, center.y + (y - 12.0) * scale)
}

/// 3D Isometric cube (Mods icon) — viewBox 0 0 24 24.
pub fn cube(p: &Painter, center: Pos2, size: f32, color: Color32, stroke_w: f32) {
    let s = size / 24.0;
    let st = Stroke::new(stroke_w, color);
    let hex = [
        pt(center, s, 12.0, 3.0),
        pt(center, s, 21.0, 8.0),
        pt(center, s, 21.0, 16.0),
        pt(center, s, 12.0, 21.0),
        pt(center, s, 3.0, 16.0),
        pt(center, s, 3.0, 8.0),
    ];
    for i in 0..6 {
        p.line_segment([hex[i], hex[(i + 1) % 6]], st);
    }
    let mid = pt(center, s, 12.0, 12.1);
    p.line_segment([pt(center, s, 3.3, 7.3), mid], st);
    p.line_segment([pt(center, s, 20.7, 7.3), mid], st);
    p.line_segment([mid, pt(center, s, 12.0, 21.0)], st);
}

/// Layered diamond stack (Texturas icon) — viewBox 0 0 24 24.
pub fn layers(p: &Painter, center: Pos2, size: f32, color: Color32, stroke_w: f32) {
    let s = size / 24.0;
    let st = Stroke::new(stroke_w, color);
    let top = [
        pt(center, s, 12.0, 2.0),
        pt(center, s, 22.0, 7.0),
        pt(center, s, 12.0, 12.0),
        pt(center, s, 2.0, 7.0),
    ];
    for i in 0..4 {
        p.line_segment([top[i], top[(i + 1) % 4]], st);
    }
    p.line_segment([pt(center, s, 2.0, 12.0), pt(center, s, 12.0, 17.0)], st);
    p.line_segment([pt(center, s, 12.0, 17.0), pt(center, s, 22.0, 12.0)], st);
    p.line_segment([pt(center, s, 2.0, 17.0), pt(center, s, 12.0, 22.0)], st);
    p.line_segment([pt(center, s, 12.0, 22.0), pt(center, s, 22.0, 17.0)], st);
}

/// Sun with rays (Shaders icon) — viewBox 0 0 24 24.
pub fn sun(p: &Painter, center: Pos2, size: f32, color: Color32, stroke_w: f32) {
    let s = size / 24.0;
    let st = Stroke::new(stroke_w, color);
    p.circle_stroke(center, 4.6 * s, st);
    for i in 0..8 {
        let a = (i as f32 / 8.0) * TAU;
        let (sn, cs) = a.sin_cos();
        let a0 = pos2(center.x + cs * 7.6 * s, center.y + sn * 7.6 * s);
        let a1 = pos2(center.x + cs * 10.2 * s, center.y + sn * 10.2 * s);
        p.line_segment([a0, a1], st);
    }
}

/// Diagonal chain link (Mods iguales icon in KPI & center summary) — rotated -45 deg.
pub fn chain(p: &Painter, center: Pos2, size: f32, color: Color32, stroke_w: f32) {
    let s = size / 24.0;
    let st = Stroke::new(stroke_w, color);
    let rot = -std::f32::consts::FRAC_PI_4;
    let (sn, cs) = rot.sin_cos();
    let xform = |x: f32, y: f32| -> Pos2 {
        pos2(center.x + (x * cs - y * sn) * s, center.y + (x * sn + y * cs) * s)
    };
    for cx in [-3.4_f32, 3.4_f32] {
        // Capsule: width 11.0, height 7.4 -> rx = 3.7, straight half = 1.8
        let r = 3.5_f32;
        let h = 2.0_f32;
        let mut pts = Vec::with_capacity(20);
        for i in 0..=8 {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32 / 8.0);
            pts.push(xform(cx + h + r * a.cos(), r * a.sin()));
        }
        for i in 0..=8 {
            let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32 / 8.0);
            pts.push(xform(cx - h + r * a.cos(), r * a.sin()));
        }
        for i in 0..pts.len() {
            p.line_segment([pts[i], pts[(i + 1) % pts.len()]], st);
        }
    }
}

/// Hexagon with checkmark (Mods iguales sidebar icon).
pub fn hex_check(p: &Painter, center: Pos2, size: f32, color: Color32, stroke_w: f32) {
    let s = size / 24.0;
    let st = Stroke::new(stroke_w, color);
    let hex = [
        pt(center, s, 12.0, 2.8),
        pt(center, s, 20.0, 7.4),
        pt(center, s, 20.0, 16.6),
        pt(center, s, 12.0, 21.2),
        pt(center, s, 4.0, 16.6),
        pt(center, s, 4.0, 7.4),
    ];
    for i in 0..6 {
        p.line_segment([hex[i], hex[(i + 1) % 6]], st);
    }
    p.line_segment([pt(center, s, 8.5, 12.0), pt(center, s, 11.0, 14.5)], st);
    p.line_segment([pt(center, s, 11.0, 14.5), pt(center, s, 15.5, 9.5)], st);
}

/// Circle with diagonal slash (Mods deshabilitados icon).
pub fn disabled(p: &Painter, center: Pos2, size: f32, color: Color32, stroke_w: f32) {
    let s = size / 24.0;
    let st = Stroke::new(stroke_w, color);
    p.circle_stroke(center, 9.0 * s, st);
    p.line_segment([pt(center, s, 5.7, 5.7), pt(center, s, 18.3, 18.3)], st);
}

/// 2x2 rounded squares grid (Por categorías icon).
pub fn grid4(p: &Painter, center: Pos2, size: f32, color: Color32, stroke_w: f32) {
    let s = size / 24.0;
    let st = Stroke::new(stroke_w, color);
    for (x, y) in [(3.0, 3.0), (14.0, 3.0), (14.0, 14.0), (3.0, 14.0)] {
        let r = Rect::from_min_size(pt(center, s, x, y), vec2(7.0 * s, 7.0 * s));
        p.rect_stroke(r, 1.5 * s, st, egui::StrokeKind::Middle);
    }
}

/// Bulleted list (Todos los mods icon).
pub fn list_bullets(p: &Painter, center: Pos2, size: f32, color: Color32, stroke_w: f32) {
    let s = size / 24.0;
    let st = Stroke::new(stroke_w, color);
    for y in [6.0, 12.0, 18.0] {
        p.circle_filled(pt(center, s, 4.0, y), 1.5 * s, color);
        p.line_segment([pt(center, s, 8.0, y), pt(center, s, 21.0, y)], st);
    }
}

/// Git-compare / version diff icon (Diferencias de versión).
pub fn version_diff(p: &Painter, center: Pos2, size: f32, color: Color32, stroke_w: f32) {
    let s = size / 24.0;
    let st = Stroke::new(stroke_w, color);
    p.circle_stroke(pt(center, s, 6.0, 6.0), 3.0 * s, st);
    p.circle_stroke(pt(center, s, 18.0, 18.0), 3.0 * s, st);
    // Top-right branch
    p.line_segment([pt(center, s, 13.0, 6.0), pt(center, s, 16.0, 6.0)], st);
    p.line_segment([pt(center, s, 16.0, 6.0), pt(center, s, 18.0, 8.0)], st);
    p.line_segment([pt(center, s, 18.0, 8.0), pt(center, s, 18.0, 15.0)], st);
    // Bottom-left branch
    p.line_segment([pt(center, s, 11.0, 18.0), pt(center, s, 8.0, 18.0)], st);
    p.line_segment([pt(center, s, 8.0, 18.0), pt(center, s, 6.0, 16.0)], st);
    p.line_segment([pt(center, s, 6.0, 16.0), pt(center, s, 6.0, 9.0)], st);
}

/// Balance scales emblem inside Center Summary circle (viewBox 0 0 44 44).
pub fn balance_scales(p: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size / 44.0;
    let q = |x: f32, y: f32| pos2(center.x + (x - 22.0) * s, center.y + (y - 22.0) * s);
    let st_bold = Stroke::new(2.2 * s, color);
    let st_thin = Stroke::new(1.6 * s, color);

    // Top diamond finial
    let diamond = vec![q(22.0, 6.5), q(24.0, 9.5), q(22.0, 12.5), q(20.0, 9.5)];
    p.add(egui::Shape::convex_polygon(diamond, color, Stroke::NONE));

    // Pillar & crossbeam
    p.line_segment([q(22.0, 12.5), q(22.0, 33.0)], st_bold);
    p.line_segment([q(10.0, 16.5), q(34.0, 16.5)], st_bold);

    // Left & right scale pans
    let pan_fill = Color32::from_rgba_unmultiplied(129, 140, 248, 64);
    for cx in [10.0_f32, 34.0_f32] {
        p.line_segment([q(cx, 16.5), q(cx - 4.5, 25.5)], st_thin);
        p.line_segment([q(cx, 16.5), q(cx + 4.5, 25.5)], st_thin);
        let mut bowl = vec![q(cx - 5.5, 25.5), q(cx + 5.5, 25.5)];
        for i in 0..=8 {
            let a = std::f32::consts::PI * (i as f32 / 8.0);
            bowl.push(q(cx + 5.5 * a.cos(), 25.5 + 5.5 * a.sin()));
        }
        p.add(egui::Shape::convex_polygon(bowl.clone(), pan_fill, Stroke::NONE));
        p.line_segment([q(cx - 5.5, 25.5), q(cx + 5.5, 25.5)], st_thin);
        for i in 2..bowl.len() - 1 {
            p.line_segment([bowl[i], bowl[i + 1]], st_thin);
        }
    }

    // Base steps
    p.line_segment([q(16.0, 33.5), q(28.0, 33.5)], st_bold);
    p.line_segment([q(14.0, 36.0), q(30.0, 36.0)], st_bold);
}

/// Chevron down (or flipped up when `open == true`).
pub fn chevron_down(p: &Painter, center: Pos2, size: f32, color: Color32, open: bool) {
    let s = size / 24.0;
    let st = Stroke::new(2.1 * s.max(0.65), color);
    let dy = if open { -1.0 } else { 1.0 };
    let a = pos2(center.x - 6.0 * s, center.y - 3.0 * s * dy);
    let b = pos2(center.x, center.y + 3.0 * s * dy);
    let c = pos2(center.x + 6.0 * s, center.y - 3.0 * s * dy);
    p.line_segment([a, b], st);
    p.line_segment([b, c], st);
}

/// Chevron right (`>`).
pub fn chevron_right(p: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size / 24.0;
    let st = Stroke::new(2.1 * s.max(0.65), color);
    let a = pos2(center.x - 3.0 * s, center.y - 6.0 * s);
    let b = pos2(center.x + 3.0 * s, center.y);
    let c = pos2(center.x - 3.0 * s, center.y + 6.0 * s);
    p.line_segment([a, b], st);
    p.line_segment([b, c], st);
}

/// Chevron left (`<`).
pub fn chevron_left(p: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size / 24.0;
    let st = Stroke::new(2.1 * s.max(0.65), color);
    let a = pos2(center.x + 3.0 * s, center.y - 6.0 * s);
    let b = pos2(center.x - 3.0 * s, center.y);
    let c = pos2(center.x + 3.0 * s, center.y + 6.0 * s);
    p.line_segment([a, b], st);
    p.line_segment([b, c], st);
}

/// Search magnifying glass.
pub fn search(p: &Painter, center: Pos2, size: f32, color: Color32) {
    crate::search_icon::draw(p, center, size, color);
}

/// Copy icon (two overlapping squares).
pub fn copy(p: &Painter, center: Pos2, size: f32, color: Color32) {
    let s = size / 24.0;
    let st = Stroke::new(1.8 * s.max(0.65), color);
    let r = Rect::from_min_size(pt(center, s, 9.0, 9.0), vec2(12.0 * s, 12.0 * s));
    p.rect_stroke(r, 2.0 * s, st, egui::StrokeKind::Middle);
    p.line_segment([pt(center, s, 5.0, 15.0), pt(center, s, 3.0, 15.0)], st);
    p.line_segment([pt(center, s, 3.0, 15.0), pt(center, s, 3.0, 3.0)], st);
    p.line_segment([pt(center, s, 3.0, 3.0), pt(center, s, 15.0, 3.0)], st);
    p.line_segment([pt(center, s, 15.0, 3.0), pt(center, s, 15.0, 5.0)], st);
}

/// Circular reload arrow (optionally rotated by `angle`).
pub fn reload(p: &Painter, center: Pos2, size: f32, color: Color32, angle: f32) {
    use std::f32::consts::FRAC_PI_2;
    let r = size * 0.375;
    let st = Stroke::new((size * 0.105).clamp(1.4, 2.0), color);
    let start = angle + 0.55;
    let end = angle + TAU - 0.78;
    let steps = 24;
    let mut arc_pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let a = start + (end - start) * (i as f32 / steps as f32);
        arc_pts.push(pos2(center.x + r * a.cos(), center.y + r * a.sin()));
    }
    p.add(egui::Shape::line(arc_pts, st));

    let rad = vec2(end.cos(), end.sin());
    let tang = vec2((end + FRAC_PI_2).cos(), (end + FRAC_PI_2).sin());
    let base_c = center + rad * r;
    let tip = base_c + tang * (size * 0.22);
    let wing_out = base_c + rad * (size * 0.16) - tang * (size * 0.04);
    let wing_in = base_c - rad * (size * 0.16) - tang * (size * 0.04);
    p.add(egui::Shape::convex_polygon(
        vec![wing_out, tip, wing_in],
        color,
        Stroke::NONE,
    ));
}

/// Close X button icon.
pub fn close_x(p: &Painter, center: Pos2, size: f32, color: Color32) {
    let h = size * 0.36;
    let st = Stroke::new(1.6, color);
    p.line_segment([pos2(center.x - h, center.y - h), pos2(center.x + h, center.y + h)], st);
    p.line_segment([pos2(center.x + h, center.y - h), pos2(center.x - h, center.y + h)], st);
}

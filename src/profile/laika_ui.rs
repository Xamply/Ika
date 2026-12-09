//! `Acerca de Ika Launcher`: warm night cinematic tribute to Laika + Reset Settings footer.
//! Ported 1:1 from legacy `src/laika.js` and `.laika-tribute` in `src/style.css`.

use super::{
    Profile,
    windows_ui::{Actions, AppAction, button, circular_rounded, dialog_stroke, label, outline, photo, rect, shadow},
};
use crate::i18n::t;
use egui::{
    Align2, Color32, FontFamily, FontId, Mesh, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2,
    vec2,
};
use std::time::Instant;

fn clamp_rounded(q: Pos2, r: Rect, rad: f32) -> Pos2 {
    let rad = rad.min(0.5 * r.width().min(r.height())).max(0.0);
    let inner = r.shrink(rad);
    let clamped = pos2(
        q.x.clamp(inner.left(), inner.right()),
        q.y.clamp(inner.top(), inner.bottom()),
    );
    let delta = q - clamped;
    let len = delta.length();
    if len > rad && len > 1e-6 {
        clamped + delta * (rad / len)
    } else {
        q
    }
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn paint_sky_backdrop(p: &Painter, r: Rect, rad: f32) {
    // Match `.laika-tribute` (`radial-gradient(120% 80% at 50% 0%, #140d0c 0%, #08060b 55%, #050407 100%)`)
    // and `.lk-horizon` (`radial-gradient(60% 55% at 50% 100%, rgba(232,160,76,0.16) 0%, rgba(232,160,76,0.05) 45%, transparent 70%)`).
    const NX: usize = 20;
    const NY: usize = 26;
    let mut mesh = Mesh::default();
    let sky_rx = (r.width() * 0.60).max(1.0);
    let sky_ry = (r.height() * 0.80).max(1.0);
    let hor_rx = (r.width() * 0.60 * 0.70).max(1.0);
    let hor_ry = (r.height() * 0.30 * 0.70).max(1.0);
    let cx = r.center().x;

    for iy in 0..=NY {
        let fy = iy as f32 / NY as f32;
        for ix in 0..=NX {
            let fx = ix as f32 / NX as f32;
            let raw = pos2(r.left() + r.width() * fx, r.top() + r.height() * fy);
            let pt = clamp_rounded(raw, r, rad);

            let sd = ((pt.x - cx) / sky_rx).hypot((pt.y - r.top()) / sky_ry).clamp(0.0, 1.0);
            let sky = if sd < 0.55 {
                lerp_rgb([20.0, 13.0, 12.0], [8.0, 6.0, 11.0], sd / 0.55)
            } else {
                lerp_rgb([8.0, 6.0, 11.0], [5.0, 4.0, 7.0], (sd - 0.55) / 0.45)
            };

            let hd = ((pt.x - cx) / hor_rx).hypot((r.bottom() - pt.y) / hor_ry);
            let hor_a = if hd < 0.45 {
                0.16 - (0.16 - 0.05) * (hd / 0.45)
            } else if hd < 1.0 {
                0.05 * (1.0 - (hd - 0.45) / 0.55)
            } else {
                0.0
            };
            let rgb = lerp_rgb(sky, [232.0, 160.0, 76.0], hor_a);
            mesh.colored_vertex(
                pt,
                Color32::from_rgb(
                    rgb[0].round().clamp(0.0, 255.0) as u8,
                    rgb[1].round().clamp(0.0, 255.0) as u8,
                    rgb[2].round().clamp(0.0, 255.0) as u8,
                ),
            );
        }
    }
    let stride = (NX + 1) as u32;
    for iy in 0..NY as u32 {
        for ix in 0..NX as u32 {
            let a = iy * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(b, d, c);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

fn paint_radial_glow(
    p: &Painter,
    center: Pos2,
    rx: f32,
    ry: f32,
    rgb: [u8; 3],
    stops: &[(f32, f32)],
) {
    const SEGS: usize = 40;
    if stops.is_empty() {
        return;
    }
    let mut mesh = Mesh::default();
    let color_at = |a: f32| {
        Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], (a * 255.0).round().clamp(0.0, 255.0) as u8)
    };
    mesh.colored_vertex(center, color_at(stops[0].1));
    for &(frac, alpha) in stops.iter().skip(1) {
        let col = color_at(alpha);
        for s in 0..SEGS {
            let ang = s as f32 * std::f32::consts::TAU / SEGS as f32;
            mesh.colored_vertex(center + vec2(ang.cos() * rx * frac, ang.sin() * ry * frac), col);
        }
    }
    for s in 0..SEGS {
        let next = (s + 1) % SEGS;
        mesh.add_triangle(0, 1 + s as u32, 1 + next as u32);
    }
    for ring in 0..stops.len().saturating_sub(2) {
        let b0 = 1 + (ring * SEGS) as u32;
        let b1 = 1 + ((ring + 1) * SEGS) as u32;
        for s in 0..SEGS {
            let next = ((s + 1) % SEGS) as u32;
            let s = s as u32;
            mesh.add_triangle(b0 + s, b1 + s, b1 + next);
            mesh.add_triangle(b0 + s, b1 + next, b0 + next);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

fn paint_ambient_glow(
    p: &Painter,
    tex: egui::TextureId,
    area: Rect,
    bounds: Rect,
    rad: f32,
    alpha: f32,
) {
    const SEGS: usize = 40;
    const RINGS: [(f32, f32); 4] = [(0.0, 1.0), (0.38, 0.58), (0.72, 0.16), (1.0, 0.0)];
    let center = pos2(area.center().x, area.top() + area.height() * 0.30);
    let rx = area.width() * 0.72;
    let ry = area.height() * 0.42;
    let src = Rect::from_center_size(center, vec2(rx * 2.0, ry * 2.0));
    let mut mesh = Mesh::with_texture(tex);
    let vertex_at = |raw: Pos2, weight: f32| {
        let pt = clamp_rounded(raw, bounds, rad);
        let uv = pos2(
            ((pt.x - src.left()) / src.width()).clamp(0.0, 1.0),
            ((pt.y - src.top()) / src.height()).clamp(0.0, 1.0),
        );
        egui::epaint::Vertex {
            pos: pt,
            uv,
            color: Color32::from_white_alpha((alpha * weight * 255.0).round().clamp(0.0, 255.0) as u8),
        }
    };
    mesh.vertices.push(vertex_at(center, RINGS[0].1));
    for &(frac, weight) in RINGS.iter().skip(1) {
        for s in 0..SEGS {
            let ang = s as f32 * std::f32::consts::TAU / SEGS as f32;
            let raw = center + vec2(ang.cos() * rx * frac, ang.sin() * ry * frac);
            mesh.vertices.push(vertex_at(raw, weight));
        }
    }
    for s in 0..SEGS {
        let next = (s + 1) % SEGS;
        mesh.add_triangle(0, 1 + s as u32, 1 + next as u32);
    }
    for ring in 0..2 {
        let b0 = 1 + (ring * SEGS) as u32;
        let b1 = 1 + ((ring + 1) * SEGS) as u32;
        for s in 0..SEGS {
            let next = ((s + 1) % SEGS) as u32;
            let s = s as u32;
            mesh.add_triangle(b0 + s, b1 + s, b1 + next);
            mesh.add_triangle(b0 + s, b1 + next, b0 + next);
        }
    }
    p.add(egui::Shape::mesh(mesh));
}

fn serif(size: f32, italic: bool) -> FontId {
    let name = if italic { "ika-serif-italic" } else { "ika-serif" };
    FontId::new(size, FontFamily::Name(name.into()))
}

fn ease_out(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn fade_in(elapsed: f32, delay: f32, dur: f32, skip: bool) -> f32 {
    if skip {
        1.0
    } else {
        ease_out((elapsed - delay) / dur.max(0.01))
    }
}

fn paint_paw(p: &Painter, center: Pos2, angle_deg: f32, alpha: f32) {
    if alpha <= 0.01 {
        return;
    }
    let a8 = (alpha * 108.0).clamp(0.0, 255.0) as u8;
    let col = Color32::from_rgba_unmultiplied(243, 192, 107, a8);
    let rot = Vec2::angled(angle_deg.to_radians());
    let map = |dx: f32, dy: f32| -> Pos2 {
        let rx = dx * rot.x - dy * rot.y;
        let ry = dx * rot.y + dy * rot.x;
        center + vec2(rx, ry)
    };
    p.circle_filled(map(0.0, 3.2), 4.0, col);
    for (tx, ty) in [(-5.4, -2.0), (-2.0, -5.0), (2.0, -5.0), (5.4, -2.0)] {
        p.circle_filled(map(tx, ty), 2.0, col);
    }
}

impl Profile {
    pub(super) fn laika_ui(&mut self, ui: &mut Ui, area: Rect, border_phase: f32, cmd: &mut Actions) {
        let art = self.art.as_ref().unwrap();
        let now = Instant::now();
        let started = *self.dialog.laika_started.get_or_insert(now);
        let elapsed = now.saturating_duration_since(started).as_secs_f32();
        let skip = self.reduced_motion || self.dialog.laika_skipped;

        if !self.reduced_motion {
            ui.ctx().request_repaint();
        }

        let p = ui.painter().with_clip_rect(area);
        let inner_area = area.shrink(1.4);
        let inner_r = 19.6;
        let clip_pts = circular_rounded(ui.painter(), inner_area, inner_r, inner_r, inner_r, inner_r);

        // 1. Warm night sky base + soft horizon glow (`#140d0c -> #08060b -> #050407`)
        paint_sky_backdrop(&p, inner_area, inner_r);
        // Ambient blurred warmth (`laika-glow.webp`) with smooth radial falloff to 0
        let amb_alpha = fade_in(elapsed, 0.2, 3.8, skip) * 0.22;
        if amb_alpha > 0.005 {
            let glow = art.laika_glow(ui.ctx());
            paint_ambient_glow(&p, glow.id(), area, inner_area, inner_r, amb_alpha);
        }

        // 2. Twinkling stars + rising golden motes
        let sky_fade = if skip { 1.0 } else { (elapsed / 1.6).min(1.0) };
        for i in 0..95_i32 {
            let fx = ((i * 3889 + 7) % 8191) as f32 / 8191.0;
            let fy_raw = ((i * 5219 + 17) % 7559) as f32 / 7559.0;
            let fy = fy_raw.powf(1.6);
            let pos = area.min + vec2(area.width() * (0.04 + 0.92 * fx), area.height() * (0.04 + 0.90 * fy));
            let tw_speed = 0.5 + (i % 11) as f32 * 0.11;
            let ph = (i * 97) as f32 * 0.13;
            let tw = if self.reduced_motion {
                0.85
            } else {
                0.55 + 0.45 * (elapsed * tw_speed + ph).sin()
            };
            let base_a = (0.30 + (i % 6) as f32 * 0.09) * (1.0 - fy * 0.55);
            let a = (base_a * tw * sky_fade * 255.0).clamp(0.0, 255.0) as u8;
            let col = if i % 3 == 0 {
                Color32::from_rgba_unmultiplied(255, 226, 176, a)
            } else {
                Color32::from_rgba_unmultiplied(255, 248, 238, a)
            };
            p.circle_filled(pos, 0.55 + (i % 4) as f32 * 0.24, col);
        }

        if !self.reduced_motion {
            for m in 0..20_i32 {
                let seed = (m * 1301 + 43) as f32;
                let bx = 0.08 + ((m * 499 + 11) % 840) as f32 / 1000.0;
                let speed = 0.018 + (m % 7) as f32 * 0.004;
                let prog = (elapsed * speed + (m as f32 * 0.17)).fract();
                let y_frac = 1.02 - prog * 0.78;
                let sway = (elapsed * 0.6 + seed).sin() * (6.0 + (m % 5) as f32 * 2.0);
                let mp = pos2(area.left() + area.width() * bx + sway, area.top() + area.height() * y_frac);
                let life_a = ((1.0 - prog) * 1.4).min(1.0) * (prog * 4.5).min(1.0) * 0.55 * sky_fade;
                let mr = 1.2 + (m % 3) as f32 * 0.5;
                p.circle_filled(mp, mr * 3.2, Color32::from_rgba_unmultiplied(255, 217, 154, (life_a * 42.0) as u8));
                p.circle_filled(mp, mr, Color32::from_rgba_unmultiplied(255, 226, 176, (life_a * 185.0) as u8));
            }
        }

        // 3. Shooting star (`0.7s .. 2.4s`) landing on her 4-ray star at `(50%, 9%)`
        let star_pos = pos2(area.center().x, area.top() + area.height() * 0.09);
        if !skip && elapsed > 0.7 && elapsed < 2.4 {
            let k = ((elapsed - 0.7) / 1.2).clamp(0.0, 1.0);
            let e = 1.0 - (1.0 - k).powi(3);
            let p0 = pos2(area.left() + area.width() * 0.08, area.top() - area.height() * 0.02);
            let cur = p0.lerp(star_pos, e);
            let dir = (star_pos - p0).normalized();
            let tail_len = 130.0 * (1.0 - k * 0.7);
            let fade = if elapsed > 1.9 { 1.0 - (elapsed - 1.9) / 0.5 } else { 1.0 };
            for seg in 0..8 {
                let f0 = seg as f32 / 8.0;
                let f1 = (seg + 1) as f32 / 8.0;
                let sa = ((1.0 - f0) * fade * 210.0).clamp(0.0, 255.0) as u8;
                p.line_segment(
                    [cur - dir * (tail_len * f0), cur - dir * (tail_len * f1)],
                    Stroke::new(1.6 * (1.0 - f0 * 0.6), Color32::from_rgba_unmultiplied(255, 240, 210, sa)),
                );
            }
            p.circle_filled(cur, 7.5, Color32::from_rgba_unmultiplied(255, 217, 154, (fade * 80.0) as u8));
            p.circle_filled(cur, 2.5, Color32::from_rgba_unmultiplied(255, 248, 235, (fade * 245.0) as u8));
        }

        let star_born = fade_in(elapsed, 1.9, 1.2, skip);
        if star_born > 0.01 {
            let breathe = if self.reduced_motion {
                1.0
            } else {
                0.85 + 0.15 * ((elapsed - 3.3).max(0.0) * 1.4).sin()
            };
            let sa = star_born * breathe;
            paint_radial_glow(
                &p,
                star_pos,
                34.0,
                34.0,
                [255, 217, 154],
                &[(0.0, sa * 0.55), (0.35, sa * 0.14), (0.75, 0.0)],
            );
            for axis in [vec2(17.0, 0.0), vec2(0.0, 17.0)] {
                let perp = vec2(-axis.y, axis.x).normalized() * 0.7;
                let mut ray = Mesh::default();
                let mid_c = Color32::from_rgba_unmultiplied(255, 236, 200, (sa * 215.0) as u8);
                let tip_c = Color32::TRANSPARENT;
                ray.colored_vertex(star_pos - perp, mid_c);
                ray.colored_vertex(star_pos + perp, mid_c);
                ray.colored_vertex(star_pos + axis, tip_c);
                ray.colored_vertex(star_pos - axis, tip_c);
                ray.add_triangle(0, 1, 2);
                ray.add_triangle(0, 3, 1);
                p.add(egui::Shape::mesh(ray));
            }
            p.circle_filled(star_pos, 2.5, Color32::from_rgba_unmultiplied(255, 246, 230, (sa * 255.0) as u8));
        }

        // 4. Portrait (`176x176` scaled to window height, crossfading `laika-1.webp` & `laika-2.webp` every 9s)
        let factor = (area.height() / 680.0).clamp(0.68, 1.0);
        let center_x = area.center().x;
        let side = 168.0 * factor;
        let portrait_y = area.top() + 200.0 * factor;
        let portrait = Rect::from_center_size(pos2(center_x, portrait_y), Vec2::splat(side));
        let port_a = fade_in(elapsed, 1.5, 2.0, skip);
        if port_a > 0.01 {
            let halo_pulse = if self.reduced_motion {
                1.0
            } else {
                0.90 + 0.10 * (elapsed * 1.15).sin()
            };
            let halo_r = side * 0.5 + 34.0 * factor;
            let ha = port_a * halo_pulse;
            paint_radial_glow(
                &p,
                portrait.center(),
                halo_r,
                halo_r,
                [243, 192, 107],
                &[(0.0, ha * 0.34), (0.58, ha * 0.18), (0.80, ha * 0.05), (1.0, 0.0)],
            );
            let cycle = elapsed / 9.0;
            let idx = (cycle.floor() as usize) % 2;
            let sub_t = (cycle.fract() * 9.0 / 2.2).clamp(0.0, 1.0);
            let laika1 = art.laika(ui.ctx());
            let laika2 = art.laika2(ui.ctx());
            let (primary, secondary, blend) = if elapsed < 9.0 || self.reduced_motion {
                (&laika1, &laika2, 0.0)
            } else if idx == 1 {
                (&laika1, &laika2, ease_out(sub_t))
            } else {
                (&laika2, &laika1, ease_out(sub_t))
            };
            let pts = circular_rounded(ui.painter(), portrait, side * 0.5, side * 0.5, side * 0.5, side * 0.5);
            photo(
                &p,
                primary.id(),
                portrait,
                super::FULL_UV,
                &pts,
                Color32::from_white_alpha((port_a * 255.0) as u8),
            );
            if blend > 0.01 {
                photo(
                    &p,
                    secondary.id(),
                    portrait,
                    super::FULL_UV,
                    &pts,
                    Color32::from_white_alpha((port_a * blend * 255.0) as u8),
                );
            }
            p.circle_stroke(
                portrait.center(),
                side * 0.5,
                Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 217, 154, (port_a * 192.0) as u8)),
            );
            p.circle_stroke(
                portrait.center(),
                side * 0.5 + 5.0,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(243, 192, 107, (port_a * 26.0) as u8)),
            );
        }

        // 5. Eyebrow, Name (`La` + lit `ika`), Note, Words & Signature
        let eye_a = fade_in(elapsed, 2.8, 1.4, skip);
        if eye_a > 0.01 {
            let eye = t("En memoria de").to_uppercase();
            let spaced: String = eye.chars().map(|c| format!("{c} ")).collect();
            label(
                &p,
                pos2(center_x, portrait.bottom() + 26.0 * factor),
                Align2::CENTER_CENTER,
                spaced.trim(),
                10.5,
                true,
                Color32::from_rgba_unmultiplied(243, 192, 107, (eye_a * 195.0) as u8),
            );
        }

        let name_a = fade_in(elapsed, 3.3, 1.3, skip);
        if name_a > 0.01 {
            let named_k = fade_in(elapsed, 5.2, 1.6, skip);
            let name_y = portrait.bottom() + 68.0 * factor;
            let name_sz = 62.0 * factor;
            let f_name = serif(name_sz, true);
            let la_col = Color32::from_rgba_unmultiplied(
                247,
                236,
                220,
                (name_a * (1.0 - 0.62 * named_k) * 255.0) as u8,
            );
            let ika_col = Color32::from_rgba_unmultiplied(
                (247.0 + 8.0 * named_k) as u8,
                (236.0 - 19.0 * named_k) as u8,
                (220.0 - 66.0 * named_k) as u8,
                (name_a * 255.0) as u8,
            );
            let g_la = p.layout_no_wrap("La".into(), f_name.clone(), la_col);
            let g_ika = p.layout_no_wrap("ika".into(), f_name.clone(), ika_col);
            let total_w = g_la.size().x + g_ika.size().x;
            let start_x = center_x - total_w * 0.5;
            let top_y = name_y - g_la.size().y * 0.5;
            p.galley(pos2(start_x, top_y), g_la, la_col);
            if named_k > 0.05 {
                let glow_col = Color32::from_rgba_unmultiplied(243, 192, 107, (name_a * named_k * 88.0) as u8);
                let g_glow = p.layout_no_wrap("ika".into(), f_name, glow_col);
                p.galley(pos2(start_x + total_w - g_ika.size().x, top_y + 1.0), g_glow, glow_col);
            }
            p.galley(pos2(start_x + total_w - g_ika.size().x, top_y), g_ika, ika_col);
        }

        let note_a = fade_in(elapsed, 5.6, 1.4, skip);
        if note_a > 0.01 {
            p.text(
                pos2(center_x, portrait.bottom() + 112.0 * factor),
                Align2::CENTER_CENTER,
                t("Ika lleva su nombre."),
                serif(17.5 * factor, true),
                Color32::from_rgba_unmultiplied(255, 217, 154, (note_a * 220.0) as u8),
            );
        }

        let lines = [
            (7.0, 154.0, "Todo este proyecto existe gracias a ella."),
            (8.6, 180.0, "Fue la mejor compañera que pude tener."),
            (10.2, 206.0, "Hoy es una estrella más en este cielo,"),
            (10.2, 229.0, "y cada vez que abres Ika, sigue brillando."),
        ];
        for &(delay, off_y, line) in &lines {
            let la = fade_in(elapsed, delay, 1.8, skip);
            if la > 0.01 {
                p.text(
                    pos2(center_x, portrait.bottom() + off_y * factor),
                    Align2::CENTER_CENTER,
                    t(line),
                    serif(19.0 * factor, false),
                    Color32::from_rgba_unmultiplied(247, 236, 220, (la * 232.0) as u8),
                );
            }
        }

        let sign_a = fade_in(elapsed, 12.4, 1.6, skip);
        if sign_a > 0.01 {
            p.text(
                pos2(center_x, portrait.bottom() + 270.0 * factor),
                Align2::CENTER_CENTER,
                t("Con amor, Faally"),
                serif(17.0 * factor, true),
                Color32::from_rgba_unmultiplied(217, 185, 143, (sign_a * 220.0) as u8),
            );
        }

        // 6. Her 7 paw prints walking gently left -> right across the bottom
        let paw_specs: [(f32, f32, f32, f32); 7] = [
            (0.13, 2.0, 100.0, 5.0),
            (0.23, 17.0, 80.0, 5.55),
            (0.34, 3.0, 100.0, 6.10),
            (0.45, 18.0, 80.0, 6.65),
            (0.56, 4.0, 100.0, 7.20),
            (0.67, 18.0, 80.0, 7.75),
            (0.78, 4.0, 100.0, 8.30),
        ];
        if !self.reduced_motion {
            for &(xf, bot, rot, delay) in &paw_specs {
                if elapsed >= delay {
                    let cyc = ((elapsed - delay) % 15.0) / 15.0;
                    let pa = if cyc < 0.08 {
                        cyc / 0.08
                    } else if cyc < 0.34 {
                        1.0 - (cyc - 0.08) / 0.26
                    } else {
                        0.0
                    };
                    paint_paw(
                        &p,
                        pos2(area.left() + area.width() * xf, area.bottom() - 48.0 - bot),
                        rot,
                        pa,
                    );
                }
            }
        }

        // 7. Register background skip hitbox BEFORE corner/footer buttons so buttons always win hit-testing.
        let stage_click = (!skip && !self.dialog.confirm_reset)
            .then(|| ui.interact(area, ui.id().with("lk-stage-skip"), Sense::click()));

        let back_r = rect(area.min, 16.0, 16.0, 34.0, 34.0);
        let close_r = rect(area.right_top(), -50.0, 16.0, 34.0, 34.0);
        let back_resp = (!self.dialog.confirm_reset).then(|| {
            ui.interact(back_r, ui.id().with("lk-back"), Sense::click())
                
        });
        let close_resp = (!self.dialog.confirm_reset).then(|| {
            ui.interact(close_r, ui.id().with("lk-close"), Sense::click())
                
        });

        let back_hot = back_resp.as_ref().is_some_and(egui::Response::hovered);
        let close_hot = close_resp.as_ref().is_some_and(egui::Response::hovered);
        for (br, hot) in [(back_r, back_hot), (close_r, close_hot)] {
            p.circle_filled(
                br.center(),
                17.0,
                Color32::from_rgba_unmultiplied(247, 236, 220, if hot { 36 } else { 16 }),
            );
        }
        let bc = back_r.center() + if back_hot { vec2(-1.5, 0.0) } else { Vec2::ZERO };
        let bcol = if back_hot {
            Color32::from_rgb(247, 236, 220)
        } else {
            Color32::from_rgba_unmultiplied(247, 236, 220, 155)
        };
        p.add(egui::Shape::line(
            vec![bc + vec2(2.5, -5.0), bc + vec2(-2.5, 0.0), bc + vec2(2.5, 5.0)],
            Stroke::new(2.0, bcol),
        ));
        let cc = close_r.center();
        let ccol = if close_hot {
            Color32::from_rgb(247, 236, 220)
        } else {
            Color32::from_rgba_unmultiplied(247, 236, 220, 155)
        };
        p.line_segment([cc - vec2(5.0, 5.0), cc + vec2(5.0, 5.0)], Stroke::new(2.0, ccol));
        p.line_segment([cc + vec2(-5.0, 5.0), cc + vec2(5.0, -5.0)], Stroke::new(2.0, ccol));

        let foot_a = fade_in(elapsed, 13.4, 1.4, skip);
        let mut reset_rect = Rect::NOTHING;
        let mut reset_clicked = false;
        if foot_a > 0.05 {
            let ver = format!("Ika Launcher · v{}", env!("CARGO_PKG_VERSION"));
            let rst_txt = t("Restablecer configuración");
            let foot_y = area.bottom() - 22.0;
            let foot_col = Color32::from_rgba_unmultiplied(185, 165, 140, (foot_a * 145.0) as u8);
            let f_foot = super::windows_ui::font(11.0, false);
            let g_ver = p.layout_no_wrap(format!("{ver}  ·  "), f_foot.clone(), foot_col);
            let g_rst = p.layout_no_wrap(rst_txt.clone().into_owned(), f_foot.clone(), foot_col);
            let tot = g_ver.size().x + g_rst.size().x;
            let x0 = center_x - tot * 0.5;
            p.galley(pos2(x0, foot_y - g_ver.size().y * 0.5), g_ver.clone(), foot_col);
            reset_rect = Rect::from_min_size(
                pos2(x0 + g_ver.size().x, foot_y - 10.0),
                vec2(g_rst.size().x + 8.0, 20.0),
            );
            let r_resp = (!self.dialog.confirm_reset)
                .then(|| ui.interact(reset_rect, ui.id().with("lk-reset-btn"), Sense::click()));
            let r_hot = r_resp.as_ref().is_some_and(egui::Response::hovered);
            let r_col = if r_hot {
                Color32::from_rgba_unmultiplied(248, 113, 113, (foot_a * 255.0) as u8)
            } else {
                foot_col
            };
            p.text(
                pos2(x0 + g_ver.size().x, foot_y),
                Align2::LEFT_CENTER,
                &rst_txt,
                f_foot,
                r_col,
            );
            reset_clicked = r_resp.is_some_and(|r| r.clicked());
        }

        if back_resp.is_some_and(|r| r.clicked()) {
            self.dialog.page = None;
            self.dialog.laika_started = None;
            self.dialog.laika_skipped = false;
            self.dialog.confirm_reset = false;
            self.dirty = true;
        } else if close_resp.is_some_and(|r| r.clicked()) {
            cmd.close = true;
        } else if reset_clicked {
            self.dialog.confirm_reset = true;
            self.dirty = true;
        } else if stage_click.is_some_and(|s| {
            s.clicked()
                && s.interact_pointer_pos().is_some_and(|pt| {
                    !back_r.contains(pt) && !close_r.contains(pt) && !reset_rect.contains(pt)
                })
        }) {
            self.dialog.laika_skipped = true;
            self.dirty = true;
        }

        dialog_stroke(ui.painter(), area, 21.0, 1.8, border_phase);

        // Confirmation dialog for `Restablecer configuración`
        if self.dialog.confirm_reset {
            let _ = ui.interact(area, ui.id().with("lk-reset-backdrop"), Sense::click());
            p.add(egui::Shape::convex_polygon(
                clip_pts,
                Color32::from_black_alpha(165),
                Stroke::NONE,
            ));
            let modal = Rect::from_center_size(area.center(), vec2((area.width() - 36.0).min(410.0), 174.0));
            shadow(&p, modal, 14.0, 20);
            outline(
                &p,
                modal,
                14.0,
                Color32::from_rgb(12, 10, 24),
                Color32::from_rgba_unmultiplied(168, 85, 247, 130),
            );
            label(
                &p,
                modal.min + vec2(20.0, 22.0),
                Align2::LEFT_TOP,
                &t("RESTABLECER CONFIGURACIÓN"),
                13.5,
                true,
                Color32::from_rgb(248, 113, 113),
            );
            let msg = t("¿Restaurar los ajustes del launcher a sus valores predeterminados?");
            let mg = p.layout(
                msg.into_owned(),
                super::windows_ui::font(14.0, false),
                Color32::from_rgb(235, 240, 253),
                modal.width() - 40.0,
            );
            p.galley(modal.min + vec2(20.0, 52.0), mg, Color32::from_rgb(235, 240, 253));

            let btn_ok = rect(modal.right_bottom(), -128.0, -48.0, 108.0, 34.0);
            let btn_cancel = rect(modal.right_bottom(), -244.0, -48.0, 106.0, 34.0);
            if button(ui, btn_cancel, &t("Cancelar"), false) {
                self.dialog.confirm_reset = false;
                self.dirty = true;
            }
            if button(ui, btn_ok, &t("Restablecer"), true) {
                let _ = self.ui_settings.reset_to_defaults();
                self.clock_snapshot.style = crate::home_widgets::Style::Pixel;
                self.clock_snapshot.scale = 1.0;
                self.clock_snapshot.clock_24h = false;
                if let Some(c) = &mut self.console {
                    c.set_appearance(true, true);
                }
                cmd.app = Some(AppAction::ResetDefaults);
                self.dialog.confirm_reset = false;
                self.dirty = true;
            }
        }
    }
}

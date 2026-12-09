//! The painting and the input of Servidores. Sizes and colours are those of the .server-* rules
//! of the WebView2 stylesheet (CSS pixels are logical points here).

use super::data::{self, CATEGORIES, Server};
use super::{Card, Focus, Modal, Selection, Servidores};
use crate::comparador::{lerp_color, rounded_rect_pts};
use crate::gestor::icons as ic;
use egui::epaint::{PathStroke, RectShape};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Color32, FontFamily, FontId, Galley, Id, Order, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, TextureId, Ui, Vec2, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;
use std::time::Instant;
use winit::window::Window;

// The SVG paths of servers.js (24x24 viewBox, round strokes).
const PEOPLE: &str = "M6 8a3 3 0 1 0 6 0a3 3 0 1 0 -6 0M3 20v-3a6 6 0 0 1 12 0v3M17 5a3 3 0 0 1 0 6M19 14a5 5 0 0 1 2 4v2";
const WIFI: &str = "M2 8.5a16 16 0 0 1 20 0M5 12a11 11 0 0 1 14 0M8 15.5a6 6 0 0 1 8 0M12 19h.01";
const CLOCK: &str = "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0M12 7v5l3 2";
const GLOBE: &str = "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0M3 12h18M12 3a15 15 0 0 1 0 18M12 3a15 15 0 0 0 0 18";
const OWNED: &str = "M5 4h14a2 2 0 0 1 2 2v2a2 2 0 0 1 -2 2H5a2 2 0 0 1 -2 -2V6a2 2 0 0 1 2 -2zM7 7h.01M11 7h6M11 19H5a2 2 0 0 1 -2 -2v-2a2 2 0 0 1 2 -2h6M7 16h.01M14.5 14a2.5 2.5 0 1 0 5 0a2.5 2.5 0 1 0 -5 0M13 21a4 4 0 0 1 8 0";
const ARROW: &str = "M5 12h14M13 6l6 6l-6 6";
const ARROW_LEFT: &str = "M19 12H5M11 18l-6 -6l6 -6";
const CREATE_SERVER: &str = "M2 3h14v8H2zM2 13h14v8H2zM5 7h.01M9 7h4M5 17h.01M9 17h4M20 14v7M16.5 17.5h7";
const PUBLISH: &str = "M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0M9 11l3 -3l3 3M12 8v8";
const LOCK: &str = "M7 11h10a2 2 0 0 1 2 2v6a2 2 0 0 1 -2 2H7a2 2 0 0 1 -2 -2v-6a2 2 0 0 1 2 -2zM8 11V7a4 4 0 0 1 8 0v4";
const SURVIVAL: &str = "M14 3h7v7L9 20l-5 -5L14 3zM3 21l4 -4M2 12l10 10M16 8l-8 8";
const PVP: &str = "M14 4l6 6M4 20l6 -6M5 7l12 12M14 4l3 -3l4 4l-3 3M3 17l4 4l3 -3l-4 -4l-3 3z";
const CLOSE: &str = "M6 6l12 12M18 6L6 18";

const BG: u32 = 0x040416;

fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn hexa(c: u32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied((c >> 16) as u8, (c >> 8) as u8, c as u8, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn fade(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ika-semibold".into()))
}

fn heavy(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ika-heavy".into()))
}

fn minecraft(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Minecraftia".into()))
}

fn stops(list: &[(f32, Color32)], t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mut prev = list[0];
    for &(at, c) in list {
        if t <= at {
            let span = (at - prev.0).max(1e-5);
            return lerp_color(prev.1, c, (t - prev.0) / span);
        }
        prev = (at, c);
    }
    prev.1
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(4)
}

/// A rounded rectangle as a grid, each vertex coloured by "color" (gradients, masks and tints)
/// and optionally textured with "uv" (an image in cover position).
fn rr_mesh(p: &Painter, r: Rect, rad: f32, tex: Option<(TextureId, Rect)>, color: &dyn Fn(Pos2) -> Color32) {
    if !r.is_positive() {
        return;
    }
    let rad = rad.clamp(0.0, r.width().min(r.height()) * 0.5);
    let mut xs = Vec::with_capacity(48);
    const NC: usize = 8;
    for i in 0..=NC {
        let a = i as f32 / NC as f32 * FRAC_PI_2;
        xs.push(r.left() + rad * (1.0 - a.cos()));
    }
    let span = r.width() - 2.0 * rad;
    let mid = (span / 24.0).ceil().clamp(1.0, 96.0) as usize;
    for i in 1..mid {
        xs.push(r.left() + rad + span * i as f32 / mid as f32);
    }
    for i in (0..=NC).rev() {
        let a = i as f32 / NC as f32 * FRAC_PI_2;
        xs.push(r.right() - rad * (1.0 - a.cos()));
    }
    xs.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    let ny = ((r.height() / 20.0).ceil() as usize).clamp(2, 48);
    let inset = |x: f32| {
        let dx = if x < r.left() + rad {
            r.left() + rad - x
        } else if x > r.right() - rad {
            x - (r.right() - rad)
        } else {
            0.0
        };
        rad - (rad * rad - dx * dx).max(0.0).sqrt()
    };
    let mut mesh = tex.map_or_else(egui::Mesh::default, |(id, _)| egui::Mesh::with_texture(id));
    for &x in &xs {
        let k = inset(x);
        for j in 0..=ny {
            let y = egui::lerp((r.top() + k)..=(r.bottom() - k), j as f32 / ny as f32);
            let pos = pos2(x, y);
            let uv = tex.map_or(egui::epaint::WHITE_UV, |(_, uv)| {
                pos2(uv.left() + uv.width() * (x - r.left()) / r.width(), uv.top() + uv.height() * (y - r.top()) / r.height())
            });
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: color(pos) });
        }
    }
    let rows = ny as u32 + 1;
    for c in 0..xs.len().saturating_sub(1) as u32 {
        for j in 0..ny as u32 {
            let a = c * rows + j;
            let b = (c + 1) * rows + j;
            mesh.add_triangle(a, b, a + 1);
            mesh.add_triangle(b, b + 1, a + 1);
        }
    }
    p.add(Shape::mesh(mesh));
}

/// background-size: cover (or "auto 100%" with fit_height) at "pos" (0..1 on each axis).
fn cover_uv(tex: Vec2, r: Rect, pos: Vec2, fit_height: bool) -> Rect {
    let scale = if fit_height { r.height() / tex.y } else { (r.width() / tex.x).max(r.height() / tex.y) };
    let vis = vec2((r.width() / (tex.x * scale)).min(1.0), r.height() / (tex.y * scale));
    let min = pos2((1.0 - vis.x) * pos.x, (1.0 - vis.y) * pos.y);
    Rect::from_min_size(min, vis)
}

fn contain(tex: Vec2, r: Rect) -> Rect {
    let s = (r.width() / tex.x).min(r.height() / tex.y);
    Rect::from_center_size(r.center(), tex * s)
}

fn galley(p: &Painter, text: &str, font: FontId, color: Color32, max_w: f32, spacing: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
    job.wrap = TextWrapping::truncate_at_width(max_w.max(1.0));
    p.layout_job(job)
}

fn wrapped(p: &Painter, text: &str, font: FontId, color: Color32, max_w: f32, rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat { font_id: font, color, ..Default::default() });
    job.wrap = TextWrapping { max_width: max_w.max(1.0), max_rows: rows, break_anywhere: false, overflow_character: Some('…') };
    p.layout_job(job)
}

/// text-shadow: 0 2px 6px #000b and its wider siblings, approximated by two offset copies.
fn shadowed(p: &Painter, at: Pos2, g: Arc<Galley>, color: Color32) {
    p.galley_with_override_text_color(at + vec2(0.0, 2.0), g.clone(), Color32::from_black_alpha(150));
    p.galley_with_override_text_color(at + vec2(0.0, 1.0), g.clone(), Color32::from_black_alpha(90));
    p.galley(at, g, color);
}

fn icon(p: &Painter, d: &'static str, c: Pos2, size: f32, color: Color32, width: f32) {
    ic::draw(p, d, c, size, color, width);
}

/// The animated cyan border of .server-featured-pill (a 260 px gradient sliding left in 4.2 s).
fn featured_pill(p: &Painter, at: Pos2, text: &str, t: f32, solid: Option<Color32>) -> Rect {
    let g = galley(p, text, bold(14.0), hex(0x06f3e8), 600.0, 0.56);
    let r = Rect::from_min_size(at, vec2(g.size().x + 36.0, g.size().y + 18.0));
    let rad = r.height() * 0.5;
    match solid {
        Some(c) => {
            p.rect_filled(r, rad, c);
        }
        None => rr_mesh(p, r, rad, None, &|q| {
            lerp_color(Color32::from_rgba_unmultiplied(0, 155, 165, 61), Color32::from_rgba_unmultiplied(5, 32, 48, 209), (q.x - r.left()) / r.width())
        }),
    }
    p.add(RectShape::filled(r.shrink(2.0), rad, Color32::from_rgba_unmultiplied(0, 240, 230, 14)).with_blur_width(14.0));
    let shift = (t / 4.2).fract() * 260.0;
    let origin = r.left();
    let grad = move |q: Pos2| {
        let u = ((q.x - origin + shift) / 260.0).rem_euclid(1.0);
        stops(
            &[(0.0, hex(0x076573)), (0.18, hex(0x00a8b5)), (0.36, hex(0x00f0e6)), (0.5, hex(0x7efcf6)), (0.64, hex(0x00e5df)), (0.82, hex(0x0891b2)), (1.0, hex(0x076573))],
            u,
        )
    };
    let pts = rounded_rect_pts(r.shrink(0.5), rad, rad, rad, rad);
    p.add(Shape::closed_line(pts.clone(), PathStroke::new_uv(3.0, move |_, q| fade(grad(q), 0.3))));
    p.add(Shape::closed_line(pts, PathStroke::new_uv(1.0, move |_, q| grad(q))));
    p.galley_with_override_text_color(pos2(r.left() + 18.0, r.top() + 10.0), g.clone(), hexa(0x06f3e8, 0.28));
    p.galley(pos2(r.left() + 18.0, r.top() + 9.0), g, hex(0x06f3e8));
    r
}

/// #dockGradTrayTop: the dock tray's violet hairline (user space, repeating every 2400 px).
fn tray_color(x: f32) -> Color32 {
    let u = (x / 2400.0).rem_euclid(1.0);
    stops(
        &[(0.0, hex(0x171370)), (0.1, hex(0x4108a5)), (0.2, hex(0x4b02a7)), (0.3, hex(0x21117e)), (0.4, hex(0x18145a)), (0.5, hex(0x19163f)), (0.6, hex(0x18145e)), (1.0, hex(0x171370))],
        u,
    )
}

fn tray_hairline(p: &Painter, r: Rect, rad: f32) {
    let pts = rounded_rect_pts(r.shrink(0.5), rad, rad, rad, rad);
    p.add(Shape::closed_line(pts.clone(), PathStroke::new_uv(3.2, |_, q| fade(tray_color(q.x).gamma_multiply(1.6), 0.3))));
    p.add(Shape::closed_line(pts, PathStroke::new_uv(1.4, |_, q| tray_color(q.x).gamma_multiply(1.6))));
}

/// #cardGodStrokeGrad: the pink selection border, 0..320 px of the card then its last colour.
fn god_border(p: &Painter, r: Rect, rad: f32, width: f32) {
    let left = r.left();
    let pts = rounded_rect_pts(r.shrink(width * 0.5), rad, rad, rad, rad);
    p.add(Shape::closed_line(
        pts,
        PathStroke::new_uv(width, move |_, q| {
            stops(
                &[
                    (0.0, hex(0xff4ed2)), (0.1, hex(0xff43a8)), (0.2, hex(0xff38ff)), (0.3, hex(0xec69ff)), (0.4, hex(0xda9eff)), (0.5, hex(0xffb4f9)),
                    (0.6, hex(0xffb2ff)), (0.7, hex(0xff85f0)), (0.8, hex(0xffa7e9)), (0.9, hex(0xff81b1)), (1.0, hex(0xff8e96)),
                ],
                (q.x - left) / 320.0,
            )
        }),
    ));
}

/// A rounded square turned by "angle" (the symbols of the side cards).
fn rotated_square(p: &Painter, c: Pos2, size: f32, rad: f32, angle: f32, fill: Color32) {
    let (s, co) = angle.sin_cos();
    let pts = rounded_rect_pts(Rect::from_center_size(c, vec2(size, size)), rad, rad, rad, rad)
        .into_iter()
        .map(|q| {
            let d = q - c;
            pos2(c.x + d.x * co - d.y * s, c.y + d.x * s + d.y * co)
        })
        .collect();
    p.add(Shape::convex_polygon(pts, fill, Stroke::NONE));
}

fn rotated_icon(p: &Painter, d: &'static str, c: Pos2, size: f32, angle: f32, color: Color32, width: f32) {
    let (s, co) = angle.sin_cos();
    ic::draw_xf(p, d, c, size, color, width, move |q| {
        let dx = q.x - 12.0;
        let dy = q.y - 12.0;
        pos2(12.0 + dx * co - dy * s, 12.0 + dx * s + dy * co)
    });
}

/// The look of the five informative cards of the carousel.
struct SideCard {
    eyebrow: &'static str,
    title: &'static str,
    text: &'static str,
    label: &'static str,
    symbol: &'static str,
    angle: f32,
    tint: (u32, f32, u32),
    position: f32,
    button: Option<(u32, u32)>,
}

fn side_card(card: Card) -> SideCard {
    let deg = |d: f32| d.to_radians();
    match card {
        Card::Join => SideCard { eyebrow: "LA AVENTURA TE ESPERA", title: "Encuentra tu lugar", text: "Todo es mejor cuando juegas en compañía.", label: "Agregar servidor", symbol: PEOPLE, angle: deg(10.0), tint: (0x602aac, 0.4, 0xd0a3ff), position: 0.9, button: None },
        Card::Create => SideCard { eyebrow: "TU PROPIO MUNDO", title: "Crea tu servidor", text: "Configura Paper, Fabric o Vanilla en segundos.", label: "Crear servidor", symbol: CREATE_SERVER, angle: deg(-6.0), tint: (0x7c3aed, 0.33, 0xc4b5fd), position: 0.45, button: None },
        Card::Survival => SideCard { eyebrow: "MODALIDAD DESTACADA", title: "Mundo Survival", text: "Explora, recolecta recursos y construye con amigos.", label: "Explorar survival", symbol: SURVIVAL, angle: deg(8.0), tint: (0x059669, 0.33, 0x6ee7b7), position: 0.3, button: Some((0x059669, 0x10b981)) },
        Card::Minigames => SideCard { eyebrow: "COMPITE Y GANA", title: "Minijuegos & PVP", text: "Demuestra tu habilidad en arenas y combates rápidos.", label: "Ver minijuegos", symbol: PVP, angle: deg(-12.0), tint: (0xdc2626, 0.33, 0xfca5a5), position: 0.6, button: Some((0xdc2626, 0xef4444)) },
        _ => SideCard { eyebrow: "COMUNIDAD GLOBAL", title: "Publica tu servidor", text: "Haz visible tu servidor en Descubrir para recibir jugadores.", label: "Publicar servidor", symbol: PUBLISH, angle: deg(10.0), tint: (0x0284c7, 0.33, 0x7dd3fc), position: 0.75, button: Some((0x0284c7, 0x0ea5e9)) },
    }
}

enum Act {
    Shift(i32),
    Jump(usize),
    SelectHero,
    Join,
    Create,
    Publish,
}

impl Servidores {
    fn tex(&mut self, key: &str) -> Option<(TextureId, Vec2)> {
        self.texture(key).map(|t| (t.id(), t.size_vec2()))
    }

    fn image(&mut self, p: &Painter, key: &str, r: Rect, rad: f32, pos: Vec2, fit_height: bool) -> bool {
        let Some((id, size)) = self.tex(key) else { return false };
        rr_mesh(p, r, rad, Some((id, cover_uv(size, r, pos, fit_height))), &|_| Color32::WHITE);
        true
    }

    pub fn paint(&mut self, ctx: &egui::Context, window: &Window, now: Instant) {
        self.hit.clear();
        self.modal_open = false;
        if !self.active {
            return;
        }
        let dt = now.saturating_duration_since(self.last_frame).as_secs_f32().clamp(0.0, 0.1);
        self.last_frame = now;
        let size = window.inner_size();
        let dpi = crate::ui_scale(window);
        let (win_w, win_h) = (size.width as f32 / dpi, size.height as f32 / dpi);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(win_w, win_h));
        // below the titlebar's tab bar (it ends near y = 72), as the legacy layout; then the dock's clearance
        let dock = (crate::dock::reserved_height(window) / dpi - 10.0).max(138.0);
        let area = Rect::from_min_max(pos2(24.0, 120.0), pos2(win_w - 24.0, (win_h - dock).max(120.0 + 360.0)));
        let t = now.saturating_duration_since(self.epoch).as_secs_f32();
        let opacity = self.opacity.clamp(0.0, 1.0);
        self.hit.push(area.expand2(vec2(16.0, 0.0)));
        let mut acts = Vec::new();
        egui::Area::new(Id::new("servidores-section"))
            .order(Order::Middle)
            .fixed_pos(Pos2::ZERO)
            .default_size(screen.size())
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.multiply_opacity(opacity);
                // a click on the section's free space clears the selection
                if ui.interact(area, Id::new("srv-free"), Sense::click()).clicked() && self.modal.is_none() {
                    self.selected = Selection::None;
                    self.showcase_selected = false;
                    self.auto_from = now;
                }
                let show_h = (win_h * 0.46).clamp(300.0, 480.0).min(area.height() * 0.5);
                let showcase = Rect::from_min_size(area.min, vec2(area.width(), show_h));
                self.paint_showcase(ui, showcase, t, now, &mut acts);
                let dots = Rect::from_min_size(pos2(area.left(), showcase.bottom() + 6.0), vec2(area.width(), 19.0));
                self.paint_indicators(ui, dots, &mut acts);
                let bar_w = 740f32.min(area.width() - 32.0);
                let bar = Rect::from_min_size(pos2(area.center().x - bar_w * 0.5, dots.bottom() + 12.0), vec2(bar_w, 58.0));
                self.paint_bar(ui, bar, &mut acts);
                let catalog = Rect::from_min_max(pos2(area.left(), bar.bottom() + 10.0), area.max);
                self.paint_catalog(ui, catalog, dt);
                self.paint_notice(ui, area);
            });
        for act in acts {
            match act {
                Act::Shift(d) => self.shift(d, now),
                Act::Jump(i) => {
                    if let Some(pos) = self.order.iter().position(|c| *c == Card::ALL[i]) {
                        let steps = pos as i32 - 1;
                        for _ in 0..steps.unsigned_abs() {
                            self.shift(steps.signum(), now);
                        }
                    }
                }
                Act::SelectHero => {
                    if let Some(i) = self.servers.iter().position(Server::is_cretania) {
                        self.selected = Selection::Server(i);
                    }
                    self.showcase_selected = true;
                }
                Act::Join => self.open_editor(false),
                Act::Create => self.open_editor(true),
                Act::Publish => self.open_publish(),
            }
        }
        if self.modal.is_some() {
            self.paint_modal(ctx, screen);
        }
    }

    fn paint_showcase(&mut self, ui: &mut Ui, r: Rect, t: f32, now: Instant, acts: &mut Vec<Act>) {
        let unit = (r.width() - 32.0) / 4.6;
        let cols = [
            Rect::from_min_size(r.min, vec2(unit, r.height())),
            Rect::from_min_size(pos2(r.left() + unit + 16.0, r.top()), vec2(unit * 2.6, r.height())),
            Rect::from_min_size(pos2(r.right() - unit, r.top()), vec2(unit, r.height())),
        ];
        let hover_any = self.modal.is_none() && ui.input(|i| i.pointer.hover_pos()).is_some_and(|q| r.expand2(vec2(16.0, 0.0)).contains(q));
        if hover_any != self.showcase_hovered {
            self.showcase_hovered = hover_any;
            self.auto_from = now;
        }
        let settle = self.settle.and_then(|(at, offset)| {
            let k = now.saturating_duration_since(at).as_secs_f32() / 0.38;
            (k < 1.0).then(|| (ease_out(k), offset))
        });
        if settle.is_none() {
            self.settle = None;
        }
        for slot in 0..3 {
            let card = self.order[slot];
            let center = slot == 1;
            let col = cols[slot];
            let mut rect = if center { col } else { Rect::from_center_size(col.center(), vec2(col.width(), col.height() * 0.78)) };
            let mut alpha = 1.0;
            if let Some((k, offset)) = settle {
                rect = rect.translate(vec2(offset * (1.0 - k), 0.0));
                alpha = egui::lerp((if center { 0.58 } else { 0.72 })..=1.0, k);
            }
            let mut p = ui.painter().clone();
            p.multiply_opacity(alpha);
            let resp = ui.interact(rect, Id::new(("srv-card", card as u8)), Sense::click());
            let mut act = None;
            match card {
                Card::Hero => self.paint_hero(&p, rect, center, t),
                Card::Hosting => self.paint_hosting(&p, rect, center, t),
                _ => act = self.paint_side(ui, &p, rect, card, center),
            }
            if center {
                // .server-showcase-progress: 2 px at the bottom, filling in the auto-advance time
                let track = Rect::from_min_max(pos2(rect.left() + 20.0, rect.bottom() - 2.0), pos2(rect.right() - 20.0, rect.bottom()));
                p.rect_filled(track, 0.0, Color32::from_white_alpha(20));
                if self.auto_running() && !self.reduced_motion {
                    let k = (now.saturating_duration_since(self.auto_from).as_secs_f32() / 3.0).clamp(0.0, 1.0);
                    let fill = Rect::from_min_size(track.min, vec2(track.width() * k, 2.0));
                    rr_mesh(&p, fill, 0.0, None, &|q| fade(lerp_color(hex(0x5820ff), hex(0x8f6aff), (q.x - track.left()) / track.width()), 0.85));
                }
                if self.showcase_selected && card == Card::Hero {
                    god_border(&p, rect, 20.0, 4.0);
                }
            }
            if let Some(a) = act {
                acts.push(a);
            } else if resp.clicked() {
                match (slot, card) {
                    (0, _) => acts.push(Act::Shift(-1)),
                    (2, _) => acts.push(Act::Shift(1)),
                    (_, Card::Hero) => acts.push(Act::SelectHero),
                    _ => {}
                }
            }
        }
        // the arrows: a ring of a turning conic gradient around a dark disc
        for dir in [-1, 1] {
            let c = pos2(if dir < 0 { r.left() - 16.0 + 36.0 } else { r.right() + 16.0 - 36.0 }, r.center().y);
            let rect = Rect::from_center_size(c, vec2(72.0, 72.0));
            self.hit.push(rect);
            let resp = ui.interact(rect, Id::new(("srv-arrow", dir)), Sense::click());
            let p = ui.painter();
            p.add(RectShape::filled(rect.translate(vec2(0.0, 6.0)), 36.0, hexa(0x080311, 0.5)).with_blur_width(24.0));
            let turn = if self.reduced_motion { 0.0 } else { (t / 14.0).fract() * TAU };
            let mut mesh = egui::Mesh::default();
            let n = 72u32;
            for i in 0..=n {
                let a = i as f32 / n as f32 * TAU;
                let rel = (a - turn).rem_euclid(TAU).to_degrees();
                let col = if rel <= 90.0 {
                    lerp_color(hex(0x3a1a91), hex(0xa144e8), rel / 90.0)
                } else if rel <= 180.0 {
                    lerp_color(hex(0xa144e8), hex(0x3a1a91), (rel - 90.0) / 90.0)
                } else {
                    hex(0x3a1a91)
                };
                let (s, co) = (a - FRAC_PI_2).sin_cos();
                mesh.colored_vertex(c + vec2(co, s) * 36.0, col);
                mesh.colored_vertex(c + vec2(co, s) * 33.5, col);
                if i > 0 {
                    let k = i * 2;
                    mesh.add_triangle(k - 2, k - 1, k);
                    mesh.add_triangle(k - 1, k + 1, k);
                }
            }
            p.add(Shape::mesh(mesh));
            p.circle_filled(c, 34.0, if resp.hovered() { hex(BG) } else { hexa(BG, 0.9) });
            icon(p, if dir < 0 { ARROW_LEFT } else { ARROW }, c, 32.0, hex(0xf2dcff), 1.8);
            if resp.clicked() {
                acts.push(Act::Shift(dir));
            }
        }
    }

    fn paint_hero(&mut self, p: &Painter, r: Rect, center: bool, t: f32) {
        p.add(RectShape::filled(r.translate(vec2(0.0, 10.0)), 20.0, Color32::from_black_alpha(50)).with_blur_width(30.0));
        if !self.image(p, "/creta.png", r, 20.0, vec2(0.5, 0.46), false) {
            p.rect_filled(r, 20.0, hex(BG));
        }
        rr_mesh(p, r, 20.0, None, &|q| {
            stops(&[(0.0, hex(BG)), (0.24, hexa(BG, 0.91)), (0.62, hexa(BG, 0.145)), (1.0, hexa(BG, 0.27))], (q.x - r.left()) / r.width())
        });
        let complete = self.status.complete().map(|(a, b, v)| (a, b, v.to_owned()));
        let players = complete.as_ref().map_or("— / —".to_owned(), |(a, b, _)| format!("{a} / {b}"));
        let version = complete.as_ref().map_or("—".to_owned(), |(_, _, v)| v.clone());
        let ping = complete.as_ref().and(self.status.ping_ms).map_or("— ms".to_owned(), |ms| format!("{ms} ms"));
        let played = self.status.seconds_played.map_or("—".to_owned(), data::format_playtime);
        let logo = self.tex("/logocret-420.webp");
        let desc = "El servidor con Create mas grande de Minecraft, naves voladoras y un motor propio.";
        if center {
            let x = r.left() + 36.0;
            let max_w = r.width() - 72.0;
            let pill_h = 14.0 * 1.3 + 18.0;
            let title = galley(p, "Cretania", minecraft(40.0), Color32::WHITE, max_w, 0.0);
            let text = galley(p, desc, bold(18.0), Color32::WHITE, max_w, 0.0);
            let fixed = pill_h + 10.0 - 20.0 + 10.0 + title.size().y + 10.0 + text.size().y + 10.0 + 26.0;
            let logo_side = (r.width() * 0.33).clamp(170.0, 280.0).min(r.height() - 40.0 - fixed).max(60.0);
            let total = fixed + logo_side;
            let mut y = r.center().y - total * 0.5;
            featured_pill(p, pos2(x, y + 6.0), "SERVIDORES DESTACADOS", t, None);
            y += pill_h + 10.0;
            if let Some((id, size)) = logo {
                let fit = contain(size, Rect::from_min_size(pos2(x, y), vec2(logo_side, logo_side)));
                p.image(id, fit, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
            y += logo_side - 20.0 + 10.0;
            shadowed(p, pos2(x, y), title.clone(), Color32::WHITE);
            y += title.size().y + 10.0;
            shadowed(p, pos2(x, y), text.clone(), Color32::WHITE);
            y += text.size().y + 10.0;
            let mut bx = x;
            let cy = y + 13.0;
            for (sym, strong, small) in [(Some(PEOPLE), players.as_str(), "Jugando"), (None, version.as_str(), "Minecraft"), (Some(WIFI), ping.as_str(), ""), (Some(CLOCK), played.as_str(), "")] {
                if let Some(sym) = sym {
                    icon(p, sym, pos2(bx + 10.0, cy), 20.0, hex(0xd6c9e6), 1.8);
                    bx += 26.0;
                }
                let g = galley(p, strong, bold(18.0), Color32::WHITE, 300.0, 0.0);
                let w = g.size().x;
                shadowed(p, pos2(bx, cy - g.size().y * 0.5), g, Color32::WHITE);
                bx += w;
                if !small.is_empty() {
                    let g = galley(p, small, regular(16.0), hex(0xcbb9df), 300.0, 0.48);
                    let w = g.size().x;
                    p.galley(pos2(bx + 6.0, cy - g.size().y * 0.5 + 1.0), g, hex(0xcbb9df));
                    bx += 6.0 + w;
                }
                bx += 10.0;
            }
        } else {
            featured_pill(p, pos2(r.left() + 16.0, r.top() + 22.0), "SERVIDORES DESTACADOS", t, None);
            let x = r.left() + 34.0;
            let max_w = r.width() - 52.0;
            let mut y = r.bottom() - 22.0;
            let cy = y - 13.0;
            let mut bx = x;
            for (sym, strong) in [(PEOPLE, players.as_str()), (ic::CUBE, version.as_str())] {
                icon(p, sym, pos2(bx + 10.0, cy), 20.0, hex(0xd6c9e6), 1.8);
                bx += 26.0;
                let g = galley(p, strong, bold(18.0), Color32::WHITE, 200.0, 0.0);
                let w = g.size().x;
                shadowed(p, pos2(bx, cy - g.size().y * 0.5), g, Color32::WHITE);
                bx += w + 12.0;
            }
            y -= 26.0 + 10.0;
            let text = galley(p, desc, bold(15.0), Color32::WHITE, max_w, 0.0);
            y -= text.size().y;
            shadowed(p, pos2(x, y), text, Color32::WHITE);
            let title = galley(p, "Cretania", minecraft(28.0), Color32::WHITE, max_w, 0.0);
            y -= 10.0 + title.size().y;
            shadowed(p, pos2(x, y), title, Color32::WHITE);
            if let Some((id, size)) = logo {
                let max_h = (r.height() - 160.0).max(36.0);
                let w = max_w.min(220.0);
                let h = (w * size.y / size.x).min(max_h);
                let w = h * size.x / size.y;
                y -= 10.0 + 12.0 + h;
                if y > r.top() + 60.0 {
                    p.image(id, Rect::from_min_size(pos2(x, y), vec2(w, h)), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                }
            }
        }
    }

    fn paint_hosting(&mut self, p: &Painter, r: Rect, center: bool, t: f32) {
        p.rect_filled(r, 20.0, hex(0x080808));
        if center {
            self.image(p, "/servers/tickhosting-banner.webp", r, 20.0, vec2(0.5, 0.5), false);
            featured_pill(p, pos2(r.left() + 36.0, r.top() + 28.0), "OFFICIAL HOSTING PARTNER", t, Some(hex(0x132831)));
        } else {
            self.image(p, "/servers/tickhosting-side-blur.webp", r, 20.0, vec2(0.5, 0.5), false);
            if let Some((id, size)) = self.tex("/servers/tickhosting-side.webp") {
                let fit = contain(size, r);
                let (top, h) = (fit.top(), fit.height());
                rr_mesh(p, fit, 0.0, Some((id, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)))), &|q| {
                    let v = (q.y - top) / h;
                    Color32::from_white_alpha(((v.min(1.0 - v) / 0.1).clamp(0.0, 1.0) * 255.0) as u8)
                });
            }
            featured_pill(p, pos2(r.left() + 16.0, r.top() + 22.0), "OFFICIAL HOSTING PARTNER", t, Some(hex(0x132831)));
        }
    }

    fn paint_side(&mut self, ui: &mut Ui, p: &Painter, r: Rect, card: Card, center: bool) -> Option<Act> {
        let s = side_card(card);
        let act = match card {
            Card::Create => Act::Create,
            Card::Community => Act::Publish,
            _ => Act::Join,
        };
        let (tint, tint_a, fg) = s.tint;
        if center {
            p.add(RectShape::filled(r.translate(vec2(0.0, 10.0)), 20.0, Color32::from_black_alpha(50)).with_blur_width(30.0));
            if !self.image(p, "/servers/community-hero.webp", r, 20.0, vec2(0.5, 0.5), false) {
                p.rect_filled(r, 20.0, hex(BG));
            }
            rr_mesh(p, r, 20.0, None, &|q| {
                stops(&[(0.0, hexa(BG, 0.98)), (0.35, hexa(BG, 0.87)), (0.7, hexa(BG, 0.5)), (1.0, hexa(BG, 0.73))], (q.x - r.left()) / r.width())
            });
            let sym = pos2(r.right() - 56.0 - 65.0, r.center().y);
            p.add(RectShape::filled(Rect::from_center_size(sym, vec2(130.0, 130.0)), 34.0, hexa(0x8e39e6, 0.33)).with_blur_width(60.0));
            rotated_square(p, sym, 130.0, 34.0, 6f32.to_radians(), hexa(tint, tint_a));
            rotated_icon(p, s.symbol, sym, 68.0, 6f32.to_radians(), hex(fg), 1.8);
            let x = r.left() + 48.0;
            let max_w = 520f32.min(r.width() - 96.0 - 200.0);
            let eyebrow = galley(p, s.eyebrow, heavy(11.0), hex(0xc4b5fd), max_w, 2.0);
            let title = galley(p, s.title, heavy(38.0), Color32::WHITE, max_w, 0.0);
            let text = wrapped(p, s.text, regular(16.0), hex(0xddd4ed), max_w.min(480.0), 2);
            let label = galley(p, s.label, bold(13.0), Color32::WHITE, 300.0, 0.3);
            let btn = vec2(label.size().x + 12.0 + 18.0 + 48.0, label.size().y + 24.0);
            let total = eyebrow.size().y + 14.0 + title.size().y + 14.0 + text.size().y + 14.0 + 6.0 + btn.y;
            let mut y = r.center().y - total * 0.5;
            p.galley(pos2(x, y), eyebrow.clone(), hex(0xc4b5fd));
            y += eyebrow.size().y + 14.0;
            shadowed(p, pos2(x, y), title.clone(), Color32::WHITE);
            y += title.size().y + 14.0;
            shadowed(p, pos2(x, y), text.clone(), hex(0xddd4ed));
            y += text.size().y + 14.0 + 6.0;
            let b = Rect::from_min_size(pos2(x, y), btn);
            let resp = ui.interact(b, Id::new(("srv-side-btn", card as u8)), Sense::click());
            let hot = resp.hovered();
            let b = b.translate(vec2(0.0, if hot { -2.0 } else { 0.0 }));
            if card == Card::Create {
                p.rect_filled(b, 12.0, hex(0x070518));
                tray_hairline(p, b, 12.0);
            } else {
                let (a, c) = s.button.unwrap_or((0x7c3aed, 0x5820ff));
                let glow = hexa(c, if hot { 0.65 } else { 0.45 });
                p.add(RectShape::filled(b.translate(vec2(0.0, 4.0)), 12.0, glow).with_blur_width(20.0));
                let (a, c) = if hot && s.button.is_none() { (0x8b5cf6, 0x6d28d9) } else { (a, c) };
                rr_mesh(p, b, 12.0, None, &|q| {
                    let k = ((q.x - b.left()) / b.width() * 0.7 + (q.y - b.top()) / b.height() * 0.3).clamp(0.0, 1.0);
                    lerp_color(hex(a), hex(c), k)
                });
            }
            p.galley(pos2(b.left() + 24.0, b.center().y - label.size().y * 0.5), label.clone(), Color32::WHITE);
            icon(p, ARROW, pos2(b.left() + 24.0 + label.size().x + 12.0 + 9.0 + if hot { 4.0 } else { 0.0 }, b.center().y), 18.0, Color32::WHITE, 1.8);
            return resp.clicked().then_some(act);
        }
        if !self.image(p, "/servers/community-hero.webp", r, 20.0, vec2(s.position, 0.5), true) {
            p.rect_filled(r, 20.0, hex(BG));
        }
        rr_mesh(p, r, 20.0, None, &|q| stops(&[(0.0, hexa(BG, 0.44)), (0.9, hex(BG)), (1.0, hex(BG))], (q.y - r.top()) / r.height()));
        let sym = pos2(r.center().x, r.top() + r.height() * 0.12 + 44.0);
        p.add(RectShape::filled(Rect::from_center_size(sym, vec2(88.0, 88.0)), 25.0, hexa(0x8e39e6, 0.2)).with_blur_width(50.0));
        rotated_square(p, sym, 88.0, 25.0, s.angle, hexa(tint, tint_a));
        rotated_icon(p, s.symbol, sym, 46.0, s.angle, hex(fg), 1.8);
        let x = r.left() + 24.0;
        let w = r.width() - 48.0;
        let label = galley(p, s.label, bold(12.0), hex(0xe4c7ff), w - 30.0, 0.0);
        let text = wrapped(p, s.text, regular(12.0), hex(0xbdaccd), w, 3);
        let title = wrapped(p, s.title, bold(24.0), hex(0xf1e7ff), w, 2);
        let eyebrow = galley(p, s.eyebrow, bold(9.0), hex(0xc59ce7), w, 1.4);
        let mut y = r.bottom() - 24.0 - label.size().y;
        let b = Rect::from_min_max(pos2(x, y - 10.0), pos2(x + w, y + label.size().y));
        let resp = ui.interact(b, Id::new(("srv-side-btn", card as u8)), Sense::click());
        p.galley(pos2(x, y), label.clone(), hex(0xe4c7ff));
        icon(p, ARROW, pos2(x + w - 10.0, y + label.size().y * 0.5), 20.0, hex(0xe4c7ff), 1.8);
        y -= 10.0 + 12.0 + text.size().y;
        p.galley(pos2(x, y), text.clone(), hex(0xbdaccd));
        y -= 12.0 + title.size().y;
        p.galley(pos2(x, y), title.clone(), hex(0xf1e7ff));
        y -= 12.0 + eyebrow.size().y;
        p.galley(pos2(x, y), eyebrow, hex(0xc59ce7));
        resp.clicked().then_some(act)
    }

    fn paint_indicators(&mut self, ui: &mut Ui, r: Rect, acts: &mut Vec<Act>) {
        let active = Card::ALL.iter().position(|c| *c == self.order[1]).unwrap_or(0);
        let widths: Vec<f32> = (0..Card::ALL.len()).map(|i| if i == active { 34.0 } else { 24.0 }).collect();
        let total = widths.iter().sum::<f32>() + 7.0 * (widths.len() - 1) as f32;
        let mut x = r.center().x - total * 0.5;
        let p = ui.painter().clone();
        for (i, w) in widths.into_iter().enumerate() {
            let d = Rect::from_min_size(pos2(x, r.center().y - 5.0), vec2(w, 10.0));
            let on = i == active;
            p.add(RectShape::filled(d, 5.0, hexa(0x5820ff, if on { 0.6 } else { 0.27 })).with_blur_width(if on { 12.0 } else { 8.0 }));
            p.rect_filled(d, 5.0, if on { hex(0x5820ff) } else { hexa(0x5820ff, 0.55) });
            self.hit.push(d.expand(3.0));
            if ui.interact(d.expand(3.0), Id::new(("srv-dot", i)), Sense::click()).clicked() && !on {
                acts.push(Act::Jump(i));
            }
            x += w + 7.0;
        }
    }

    fn paint_bar(&mut self, ui: &mut Ui, r: Rect, acts: &mut Vec<Act>) {
        self.hit.push(r);
        let p = ui.painter().clone();
        p.add(RectShape::filled(r, r.height() * 0.5, hexa(0x9d38f2, 0.11)).with_blur_width(18.0));
        p.rect_filled(r, r.height() * 0.5, hexa(BG, 0.94));
        let inner = r.shrink2(vec2(11.0, 8.0));
        // search, create and publish in three equal parts, so "Crear servidor" sits in the centre
        let unit = (inner.width() - 42.0) / 150.0;
        let search = Rect::from_min_size(inner.min, vec2(unit * 50.0, inner.height()));
        let create = Rect::from_min_size(pos2(search.right() + 21.0, inner.top()), vec2(unit * 50.0, inner.height()));
        let publish = Rect::from_min_size(pos2(create.right() + 21.0, inner.top()), vec2(unit * 50.0, inner.height()));
        for x in [search.right() + 10.5, create.right() + 10.5] {
            let cy = r.center().y;
            rr_mesh(&p, Rect::from_center_size(pos2(x, cy), vec2(1.0, 26.0)), 0.0, None, &|q| hexa(0xa969e6, 0.4 * (1.0 - (q.y - cy).abs() / 13.0)));
        }
        let te_id = Id::new("srv-search");
        let focused = ui.memory(|m| m.has_focus(te_id));
        p.rect_filled(search, search.height() * 0.5, hex(0x08081c));
        if focused {
            p.rect_stroke(search.expand(1.0), search.height() * 0.5 + 1.0, Stroke::new(2.0, hex(0xa568dc)), StrokeKind::Outside);
        }
        crate::search_icon::draw(&p, pos2(search.left() + 15.0 + 11.0, search.center().y), 22.0, Color32::WHITE);
        let input = Rect::from_min_max(pos2(search.left() + 47.0, search.top()), pos2(search.right() - 12.0, search.bottom()));
        let before = self.query.clone();
        ui.put(
            input,
            egui::TextEdit::singleline(&mut self.query)
                .id(te_id)
                .hint_text(egui::RichText::new("Buscar servidores…").font(regular(17.0)).color(Color32::WHITE))
                .font(regular(17.0))
                .text_color(hex(0xf7f0ff))
                .char_limit(253)
                .vertical_align(egui::Align::Center)
                .margin(egui::Margin::symmetric(0, 2))
                .frame(egui::Frame::NONE)
                .desired_width(input.width()),
        );
        if self.query != before {
            self.selected = Selection::None;
            self.scroll_target = 0.0;
        }
        let cr = ui.interact(create, Id::new("srv-bar-create"), Sense::click());
        let c2 = if cr.is_pointer_button_down_on() { create.shrink2(create.size() * 0.015) } else if cr.hovered() { create.expand2(create.size() * 0.01) } else { create };
        p.rect_filled(c2, 0.0, hex(if cr.hovered() { 0x080620 } else { BG }));
        tray_hairline(&p, c2, 0.0);
        bar_label(&p, c2, CREATE_SERVER, 24.0, 2.1, "Crear servidor", Color32::WHITE);
        if cr.clicked() {
            acts.push(Act::Create);
        }
        let pr = ui.interact(publish, Id::new("srv-bar-publish"), Sense::click());
        if pr.hovered() {
            p.rect_filled(publish, publish.height() * 0.5, Color32::from_rgba_unmultiplied(139, 92, 246, 56));
        }
        bar_label(&p, publish, PUBLISH, 18.0, 1.8, "Publicar Server", if pr.hovered() { Color32::WHITE } else { hex(0xeadcf9) });
        if pr.clicked() {
            acts.push(Act::Publish);
        }
    }

    /// The servers each panel shows, after the search (indices into "servers").
    fn entries(&self, owned: bool) -> Vec<usize> {
        let q = data::normalize(self.query.trim());
        self.servers
            .iter()
            .enumerate()
            .filter(|(_, s)| q.is_empty() || data::normalize(&format!("{} {} {}", s.name, s.address, s.description)).contains(&q))
            .filter(|(_, s)| if owned { s.owned } else { !s.owned || s.published })
            .map(|(i, _)| i)
            .collect()
    }

    fn paint_catalog(&mut self, ui: &mut Ui, area: Rect, dt: f32) {
        let clip = area.intersect(ui.clip_rect());
        // the wheel over the catalog: 80 px a notch, eased like the Gestor's lists
        if self.modal.is_none() && ui.input(|i| i.pointer.hover_pos()).is_some_and(|q| clip.contains(q)) {
            let wheel = ui.input(|i| {
                i.events
                    .iter()
                    .map(|e| match e {
                        egui::Event::MouseWheel { unit, delta, modifiers, .. } if !modifiers.ctrl => match unit {
                            egui::MouseWheelUnit::Point => delta.y,
                            egui::MouseWheelUnit::Line => delta.y * 80.0,
                            egui::MouseWheelUnit::Page => delta.y * 400.0,
                        },
                        _ => 0.0,
                    })
                    .sum::<f32>()
            });
            self.scroll_target = (self.scroll_target - wheel).clamp(0.0, self.scroll_max);
        }
        self.scroll_target = self.scroll_target.clamp(0.0, self.scroll_max);
        let diff = self.scroll_target - self.scroll;
        if diff.abs() > 0.25 {
            self.scroll += diff * (1.0 - (-dt * 16.0).exp());
            ui.ctx().request_repaint();
        } else {
            self.scroll = self.scroll_target;
        }
        let both = self.focus == Focus::Both;
        let disc_w = if both { (area.width() - 12.0) * 0.6 } else { area.width() };
        let mut panels = Vec::new();
        if self.focus != Focus::Owned {
            panels.push((false, area.left(), disc_w));
        }
        if self.focus != Focus::Discover {
            let x = if both { area.left() + disc_w + 12.0 } else { area.left() };
            panels.push((true, x, area.right() - x));
        }
        let mut content_h: f32 = 0.0;
        for (owned, x, w) in panels {
            let top = area.top() + 2.0 - self.scroll.round();
            let h = self.paint_panel(ui, Rect::from_min_size(pos2(x, top), vec2(w, 0.0)), owned, clip);
            content_h = content_h.max(h + 4.0);
        }
        self.scroll_max = (content_h - area.height()).max(0.0);
        // the 6 px violet scrollbar of #view-servidores
        if self.scroll_max > 0.0 {
            let thumb_h = (area.height() * area.height() / content_h).max(28.0);
            let y = area.top() + (area.height() - thumb_h) * (self.scroll / self.scroll_max);
            ui.painter().with_clip_rect(clip).rect_filled(Rect::from_min_size(pos2(area.right() - 6.0, y), vec2(6.0, thumb_h)), 3.0, hex(0x5820ff));
        }
    }

    /// One of the two panels; returns its height.
    fn paint_panel(&mut self, ui: &mut Ui, r: Rect, owned: bool, clip: Rect) -> f32 {
        let p = ui.painter().with_clip_rect(clip);
        let focused = match self.focus {
            Focus::Both => false,
            Focus::Discover => !owned,
            Focus::Owned => owned,
        };
        let cols = if focused { 5 } else if owned { 2 } else { 3 };
        let entries = self.entries(owned);
        let slots = if entries.is_empty() { if owned { 1 } else { cols * 2 } } else { (cols * 2).max(entries.len()) };
        let inner_w = r.width() - 24.0;
        let card_w = (inner_w - 12.0 * (cols as f32 - 1.0)) / cols as f32;
        let card_h = card_w / 1.43;
        let rows = slots.div_ceil(cols);
        let head_h = 43.0;
        let grid_top = r.top() + 12.0 + head_h + 10.0;
        let grid_h = rows as f32 * card_h + (rows as f32 - 1.0) * 12.0 + if owned { 0.0 } else { 10.0 };
        let height = 12.0 + head_h + 10.0 + grid_h + 12.0;
        let panel = Rect::from_min_size(r.min, vec2(r.width(), height));
        // .server-catalog-panel: a dark glass with a violet halo
        p.add(RectShape::filled(panel, 18.0, hexa(0x8535bf, 0.09)).with_blur_width(18.0));
        rr_mesh(&p, panel, 18.0, None, &|q| {
            let k = (((q.x - panel.left()) / panel.width()) * 0.6 + ((q.y - panel.top()) / panel.height()) * 0.4).clamp(0.0, 1.0);
            lerp_color(hexa(BG, 0.86), hexa(BG, 0.74), (k / 0.65).min(1.0))
        });
        let hy = r.top() + 12.0 + head_h * 0.5;
        let hx = r.left() + 12.0;
        let sym = if owned { OWNED } else { GLOBE };
        icon(&p, sym, pos2(hx + 18.0, hy), 36.0, hexa(0xad38f7, 0.35), 3.2);
        icon(&p, sym, pos2(hx + 18.0, hy), 36.0, hex(0xcc7cff), 1.8);
        let title = galley(&p, if owned { "Tus servidores" } else { "Descubrir" }, bold(24.0), hex(0xf7edff), inner_w * 0.6, 0.0);
        p.galley(pos2(hx + 36.0 + 9.0, hy - title.size().y * 0.5), title, hex(0xf7edff));
        let lg = galley(&p, if focused { "Ver ambos" } else { "Ver todos" }, bold(16.0), hex(0x00f5d4), 200.0, 0.0);
        let bw = lg.size().x + 10.0 + 22.0 + 30.0;
        let b = Rect::from_min_size(pos2(r.right() - 12.0 - bw, hy - (lg.size().y + 18.0) * 0.5), vec2(bw, lg.size().y + 18.0));
        let resp = ui.interact(b.intersect(clip), Id::new(("srv-panel-all", owned)), Sense::click());
        p.rect_filled(b, b.height() * 0.5, hex(if resp.hovered() { 0x005247 } else { 0x003d35 }));
        p.galley(pos2(b.left() + 15.0, b.center().y - lg.size().y * 0.5), lg, hex(0x00f5d4));
        icon(&p, ARROW, pos2(b.right() - 15.0 - 11.0, b.center().y), 22.0, hex(0x00f5d4), 1.8);
        if resp.clicked() {
            self.focus = if focused { Focus::Both } else if owned { Focus::Owned } else { Focus::Discover };
            self.selected = Selection::None;
            self.scroll_target = 0.0;
        }
        for slot in 0..slots {
            let (col, row) = (slot % cols, slot / cols);
            let cr = Rect::from_min_size(pos2(r.left() + 12.0 + col as f32 * (card_w + 12.0), grid_top + row as f32 * (card_h + 12.0)), vec2(card_w, card_h));
            if !cr.intersects(clip) {
                continue;
            }
            let resp = ui.interact(cr.intersect(clip), Id::new(("srv-slot", owned, slot)), Sense::click());
            let entry = entries.get(slot).copied();
            let me = match entry {
                Some(i) => Selection::Server(i),
                None => Selection::Empty(u8::from(owned), slot),
            };
            let selected = self.selected == me;
            if selected {
                p.add(RectShape::filled(cr, 15.0, hexa(0x8728e5, 0.4)).with_blur_width(14.0));
            }
            match entry {
                None => {
                    p.rect_filled(cr, 15.0, hexa(BG, 0.85));
                    let c = cr.center();
                    let a = galley(&p, "Tu próxima aventura", bold(12.0), Color32::WHITE, cr.width() - 24.0, 0.0);
                    let b = galley(&p, "Un espacio para tu comunidad", regular(10.0), Color32::WHITE, cr.width() - 24.0, 0.0);
                    let total = 26.0 + 7.0 + a.size().y + 7.0 + b.size().y;
                    let y = c.y - total * 0.5;
                    icon(&p, ic::PLUS, pos2(c.x, y + 13.0), 26.0 * 32.0 / 24.0, hex(0xc48bea), 1.5);
                    let ay = y + 26.0 + 7.0;
                    let aw = a.size().x;
                    let a_col = hex(if resp.hovered() { 0xede5ff } else { 0xb19ac8 });
                    p.galley(pos2(c.x - aw * 0.5, ay), a.clone(), a_col);
                    let bw = b.size().x;
                    p.galley(pos2(c.x - bw * 0.5, ay + a.size().y + 7.0), b, hex(0x917d9f));
                }
                Some(i) => self.paint_server_card(&p, cr, i, owned, resp.hovered()),
            }
            if selected {
                god_border(&p, cr, 15.0, 2.0);
            }
            if resp.clicked() {
                self.selected = me;
                self.showcase_selected = false;
            }
        }
        height
    }

    fn paint_server_card(&mut self, p: &Painter, r: Rect, index: usize, owned_panel: bool, hovered: bool) {
        let server = self.servers[index].clone();
        let feature = server.is_cretania() && !owned_panel;
        p.rect_filled(r, 15.0, hexa(BG, 0.85));
        let cover = if server.cover.is_empty() { "/servers/community-hero.webp" } else { server.cover.as_str() };
        self.image(p, cover, r, 15.0, vec2(0.5, 0.5), false);
        rr_mesh(p, r, 15.0, None, &|q| {
            stops(&[(0.0, hexa(BG, 0.1)), (0.2, hexa(BG, 0.1)), (0.48, hexa(BG, 0.5)), (0.78, hexa(BG, 0.93)), (1.0, hex(BG))], (q.y - r.top()) / r.height())
        });
        if !feature {
            let (text, dot) = if server.owned {
                if server.published { ("Público", hex(0x34d399)) } else { ("Privado", hex(0xc084fc)) }
            } else {
                ("Sin comprobar", hex(0xa396b2))
            };
            let g = galley(p, text, regular(9.0), hex(0xe8def5), 200.0, 0.0);
            let pill = Rect::from_min_size(pos2(r.left() + 9.0, r.top() + 9.0), vec2(g.size().x + 25.0, g.size().y + 8.0));
            p.rect_filled(pill, pill.height() * 0.5, hexa(BG, 0.79));
            p.circle_filled(pos2(pill.left() + 10.0, pill.center().y), 3.0, dot);
            p.galley(pos2(pill.left() + 18.0, pill.top() + 4.0), g, hex(0xe8def5));
        }
        let side = if feature { 18.0 } else { 10.0 };
        let icon_s = if feature { (r.height() * 0.4).min(108.0) } else { 38.0 };
        let ic_rect = Rect::from_min_size(pos2(r.left() + side, r.bottom() - 42.0 - icon_s), vec2(icon_s, icon_s));
        if feature {
            if let Some((id, size)) = self.tex(&server.icon) {
                p.image(id, contain(size, ic_rect.shrink(5.0)), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
        } else {
            p.rect_filled(ic_rect, 10.0, hex(BG));
            if !self.image(p, &server.icon, ic_rect, 10.0, vec2(0.5, 0.5), false) {
                let initial: String = server.name.chars().take(1).flat_map(char::to_uppercase).collect();
                p.text(ic_rect.center(), Align2::CENTER_CENTER, initial, bold(23.0), hex(0xd99cff));
            }
            p.rect_stroke(ic_rect, 10.0, Stroke::new(1.0, hexa(0xb873ec, 0.58)), StrokeKind::Inside);
        }
        let tx = ic_rect.right() + if feature { 4.0 } else { 9.0 };
        let tw = r.right() - side - tx;
        let name_size = if feature { (r.width() / 16.0).clamp(20.0, 30.0) } else { (r.width() / 26.0).clamp(13.0, 18.0) };
        let name = galley(p, &server.name, bold(name_size), hex(0xfff4ff), tw, 0.0);
        if feature {
            let (players, version) = self.status.complete().map_or_else(|| ("— / —".to_owned(), "—".to_owned()), |(a, b, v)| (format!("{a} / {b}"), v.to_owned()));
            let ny = ic_rect.center().y - (name.size().y + 4.0 + 19.0) * 0.5;
            shadowed(p, pos2(tx, ny), name.clone(), hex(0xfff4ff));
            let mut x = tx;
            let cy = ny + name.size().y + 4.0 + 9.5;
            for (sym, text) in [(PEOPLE, players), (ic::CUBE, version)] {
                icon(p, sym, pos2(x + 9.5, cy), 19.0, Color32::WHITE, 1.8);
                x += 19.0 + 7.0;
                let g = galley(p, &text, regular(14.0), Color32::WHITE, 200.0, 0.0);
                let w = g.size().x;
                p.galley(pos2(x, cy - g.size().y * 0.5), g, Color32::WHITE);
                x += w + 7.0;
            }
        } else {
            let desc = if server.description.is_empty() { server.address.clone() } else { server.description.clone() };
            let d = galley(p, &desc, regular(10.0), hex(0xcdbbdf), tw, 0.0);
            let ny = ic_rect.center().y - (name.size().y + 4.0 + d.size().y) * 0.5;
            p.galley(pos2(tx, ny), name.clone(), hex(0xfff4ff));
            p.galley(pos2(tx, ny + name.size().y + 4.0), d, hex(0xcdbbdf));
        }
        let by = r.bottom() - if feature { 24.0 } else { 9.0 } - 13.5;
        if !feature {
            let g = galley(p, &server.category, regular(10.0), hex(0xcbb7e2), r.width() * 0.5, 0.0);
            p.galley(pos2(r.left() + side, by - g.size().y * 0.5), g, hex(0xcbb7e2));
        }
        if !feature || hovered {
            let g = galley(p, "Seleccionar", bold(10.0), hex(0xfff0ff), 200.0, 0.0);
            let bw = g.size().x + 5.0 + 14.0 + 20.0;
            let b = Rect::from_min_size(pos2(r.right() - side - bw, by - 13.5), vec2(bw, 27.0));
            if owned_panel {
                p.rect(b, 13.5, hex(BG), Stroke::new(1.0, hexa(0xa759da, 0.5)), StrokeKind::Inside);
            } else {
                rr_mesh(p, b, 13.5, None, &|q| lerp_color(hex(0xa526f4), hex(0x7508ec), (q.x - b.left()) / b.width()));
            }
            p.galley(pos2(b.left() + 10.0, b.center().y - g.size().y * 0.5), g, hex(0xfff0ff));
            icon(p, ARROW, pos2(b.right() - 10.0 - 7.0, b.center().y), 14.0, hex(0xfff0ff), 1.8);
        }
    }

    fn paint_notice(&mut self, ui: &mut Ui, area: Rect) {
        let Some((msg, _)) = &self.notice else { return };
        let p = ui.painter();
        let g = wrapped(p, msg, regular(13.0), hex(0xf4f0ff), 520.0, 2);
        let r = Rect::from_center_size(pos2(area.center().x, area.bottom() - 30.0), g.size() + vec2(36.0, 20.0));
        p.add(RectShape::filled(r, 12.0, Color32::from_black_alpha(90)).with_blur_width(20.0));
        p.rect(r, 12.0, hexa(BG, 0.95), Stroke::new(1.0, hexa(0xa969e6, 0.4)), StrokeKind::Inside);
        let w = g.size().x;
        p.galley(pos2(r.center().x - w * 0.5, r.top() + 10.0), g, hex(0xf4f0ff));
    }

    // ---------------- dialogs ----------------

    pub(crate) fn open_editor(&mut self, create: bool) {
        self.modal = Some(Modal::Editor { create, name: String::new(), address: String::new(), description: String::new(), category: 0, error: String::new(), focus: true });
    }

    pub(crate) fn open_publish(&mut self) {
        let first = self.servers.iter().position(|s| s.owned);
        let target = match self.selected {
            Selection::Server(i) if self.servers.get(i).is_some_and(|s| s.owned) => Some(i),
            _ => first,
        };
        let visible = target.is_some_and(|i| self.servers[i].published);
        self.modal = Some(Modal::Publish { target, visible, error: String::new() });
    }

    fn save_editor(&mut self, create: bool, name: &str, address: &str, description: &str, category: usize) -> Result<(), String> {
        let record = Server {
            name: name.trim().to_owned(),
            address: address.trim().to_owned(),
            description: description.trim().to_owned(),
            category: CATEGORIES[category.min(CATEGORIES.len() - 1)].to_owned(),
            owned: create,
            ..Default::default()
        };
        if !record.valid() {
            return Err("Revisa el nombre, dominio y puerto (1–65535).".into());
        }
        if self.servers.len() >= data::CAPACITY {
            return Err(format!("El catálogo ya contiene {} servidores.", data::CAPACITY));
        }
        let mut list = self.servers.clone();
        list.push(record.sanitized());
        if !self.persist(list) {
            return Err("No se pudo guardar. El almacenamiento puede estar lleno.".into());
        }
        self.focus = Focus::Both;
        self.selected = Selection::Server(self.servers.len() - 1);
        Ok(())
    }

    fn save_publish(&mut self, target: Option<usize>, visible: bool) -> Result<(), String> {
        let Some(i) = target.filter(|i| self.servers.get(*i).is_some_and(|s| s.owned)) else {
            return Err("Selecciona un servidor creado.".into());
        };
        let mut list = self.servers.clone();
        list[i].published = visible;
        let name = list[i].name.clone();
        if !self.persist(list) {
            return Err("No se pudo guardar el cambio de visibilidad.".into());
        }
        self.notify(if visible {
            format!("\"{name}\" ahora se muestra en Descubrir y Tus servidores")
        } else {
            format!("\"{name}\" ahora es privado (solo Tus servidores)")
        });
        Ok(())
    }

    fn paint_modal(&mut self, ctx: &egui::Context, screen: Rect) {
        let Some(mut modal) = self.modal.take() else { return };
        self.modal_open = true;
        let mut close = false;
        let mut next: Option<Modal> = None;
        egui::Area::new(Id::new("srv-pop"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let p = ui.painter().clone();
                p.rect_filled(screen, 0.0, hexa(BG, 0.72));
                let backdrop = ui.interact(screen, Id::new("srv-pop-backdrop"), Sense::click());
                let w = 520f32.min(screen.width() - 48.0);
                match &mut modal {
                    Modal::Editor { create, name, address, description, category, error, focus } => {
                        let h = 56.0 + 36.0 + 16.0 + 34.0 + 16.0 + 3.0 * (24.0 + 40.0 + 16.0) + 24.0 + 36.0 + 16.0 + 18.0 + 16.0 + 42.0;
                        let d = Rect::from_center_size(screen.center(), vec2(w, h));
                        let _ = ui.interact(d, Id::new("srv-pop-dialog"), Sense::click());
                        dialog_frame(&p, d);
                        let x = d.left() + 28.0;
                        let iw = d.width() - 56.0;
                        let mut y = d.top() + 28.0;
                        p.text(pos2(x, y + 18.0), Align2::LEFT_CENTER, if *create { "Crear servidor" } else { "Unirte a un servidor" }, bold(23.0), hex(0xede6fa));
                        if close_button(ui, &p, Rect::from_min_size(pos2(d.right() - 28.0 - 36.0, y), vec2(36.0, 36.0)), "srv-ed-x") {
                            close = true;
                        }
                        y += 36.0 + 16.0;
                        let help = wrapped(&p, "Guarda una tarjeta local. El alojamiento y la conexión al juego todavía no están disponibles.", regular(12.0), hex(0xbdb0ce), iw, 2);
                        p.galley(pos2(x, y), help, hex(0xbdb0ce));
                        y += 34.0 + 16.0;
                        let fields: [(&str, &mut String, &str, usize); 3] = [
                            ("Nombre del servidor", name, "", 60),
                            ("Dirección IP o dominio", address, "play.ejemplo.net:25565", 253),
                            ("Descripción corta", description, "", 120),
                        ];
                        for (k, (label, value, hint, limit)) in fields.into_iter().enumerate() {
                            p.text(pos2(x, y), Align2::LEFT_TOP, label, regular(12.0), hex(0xd0c3e3));
                            y += 24.0;
                            let field = Rect::from_min_size(pos2(x, y), vec2(iw, 40.0));
                            let id = Id::new(("srv-ed-field", k));
                            let focused = ui.memory(|m| m.has_focus(id));
                            p.rect(field, 9.0, hex(BG), Stroke::new(if focused { 2.0 } else { 1.0 }, hex(if focused { 0xb498ed } else { 0x51415f })), StrokeKind::Inside);
                            let input = field.shrink2(vec2(10.0, 0.0));
                            ui.put(
                                input,
                                egui::TextEdit::singleline(value)
                                    .id(id)
                                    .hint_text(egui::RichText::new(hint).font(regular(13.0)).color(hex(0x7d6f8f)))
                                    .font(regular(13.0))
                                    .text_color(hex(0xf7f0ff))
                                    .char_limit(limit)
                                    .vertical_align(egui::Align::Center)
                                    .margin(egui::Margin::symmetric(0, 2))
                                    .frame(egui::Frame::NONE)
                                    .desired_width(input.width()),
                            );
                            if k == 0 && *focus {
                                ui.memory_mut(|m| m.request_focus(id));
                                *focus = false;
                            }
                            y += 40.0 + 16.0;
                        }
                        p.text(pos2(x, y), Align2::LEFT_TOP, "Categoría", regular(12.0), hex(0xd0c3e3));
                        y += 24.0;
                        let cw = (iw - 5.0 * 6.0) / 6.0;
                        for (k, cat) in CATEGORIES.iter().enumerate() {
                            let c = Rect::from_min_size(pos2(x + k as f32 * (cw + 6.0), y), vec2(cw, 36.0));
                            let resp = ui.interact(c, Id::new(("srv-ed-cat", k)), Sense::click());
                            let on = *category == k;
                            let fill = if on { hexa(0x8215ed, 0.55) } else if resp.hovered() { hex(0x0c0a26) } else { hex(BG) };
                            p.rect(c, 9.0, fill, Stroke::new(1.0, hex(if on { 0xa082de } else { 0x51415f })), StrokeKind::Inside);
                            let g = galley(&p, cat, if on { bold(12.0) } else { regular(12.0) }, hex(0xf7f0ff), cw - 8.0, 0.0);
                            let gw = g.size().x;
                            p.galley(pos2(c.center().x - gw * 0.5, c.center().y - g.size().y * 0.5), g, hex(0xf7f0ff));
                            if resp.clicked() {
                                *category = k;
                            }
                        }
                        y += 36.0 + 16.0;
                        p.text(pos2(x, y), Align2::LEFT_TOP, error.as_str(), regular(12.0), hex(0xff9aa8));
                        y += 18.0 + 16.0;
                        let submit = dialog_button(ui, &p, Rect::from_min_size(pos2(d.right() - 28.0 - 160.0, y), vec2(160.0, 42.0)), "srv-ed-save", "Guardar tarjeta", true);
                        if dialog_button(ui, &p, Rect::from_min_size(pos2(x, y), vec2(120.0, 42.0)), "srv-ed-cancel", "Cancelar", false) {
                            close = true;
                        }
                        if submit || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            let (c, n, a, de, cat) = (*create, name.clone(), address.clone(), description.clone(), *category);
                            match self.save_editor(c, &n, &a, &de, cat) {
                                Ok(()) => close = true,
                                Err(e) => *error = e,
                            }
                        }
                    }
                    Modal::Publish { target, visible, error } => {
                        let owned: Vec<usize> = self.servers.iter().enumerate().filter(|(_, s)| s.owned).map(|(i, _)| i).collect();
                        let shown = owned.len().min(4);
                        let list_h = if owned.is_empty() { 220.0 } else { 26.0 + shown as f32 * 62.0 + 10.0 + 26.0 + 72.0 };
                        let h = 56.0 + 30.0 + 16.0 + 34.0 + 16.0 + list_h + 16.0 + 18.0 + 16.0 + 42.0;
                        let d = Rect::from_center_size(screen.center(), vec2(w, h));
                        let _ = ui.interact(d, Id::new("srv-pop-dialog"), Sense::click());
                        dialog_frame(&p, d);
                        let x = d.left() + 28.0;
                        let iw = d.width() - 56.0;
                        let mut y = d.top() + 28.0;
                        p.text(pos2(x, y + 15.0), Align2::LEFT_CENTER, "Publicar servidor", bold(23.0), hex(0xede6fa));
                        y += 30.0 + 16.0;
                        let help = wrapped(&p, "Elige uno de tus servidores creados y decide si se mantiene privado o se muestra en Descubrir.", regular(12.0), hex(0xbdb0ce), iw, 2);
                        p.galley(pos2(x, y), help, hex(0xbdb0ce));
                        y += 34.0 + 16.0;
                        if owned.is_empty() {
                            let c = pos2(d.center().x, y + 40.0);
                            icon(&p, CREATE_SERVER, c, 44.0, hex(0xc48bea), 1.6);
                            p.text(pos2(c.x, y + 84.0), Align2::CENTER_TOP, "Todavía no tienes servidores creados", bold(15.0), hex(0xf1e7ff));
                            let g = wrapped(&p, "Crea tu primer servidor en \"Crear Server\" para configurarlo como privado o publicarlo en Descubrir.", regular(12.0), hex(0xbdb0ce), iw - 40.0, 2);
                            let gw = g.size().x;
                            p.galley(pos2(c.x - gw * 0.5, y + 110.0), g, hex(0xbdb0ce));
                            if dialog_button(ui, &p, Rect::from_center_size(pos2(c.x, y + 175.0), vec2(220.0, 42.0)), "srv-pub-cta", "Crear servidor ahora", true) {
                                next = Some(Modal::Editor { create: true, name: String::new(), address: String::new(), description: String::new(), category: 0, error: String::new(), focus: true });
                            }
                            y += list_h + 16.0;
                        } else {
                            p.text(pos2(x, y), Align2::LEFT_TOP, "Servidores creados", bold(12.0), hex(0xd0c3e3));
                            y += 26.0;
                            for &i in owned.iter().take(4) {
                                let s = self.servers[i].clone();
                                let row = Rect::from_min_size(pos2(x, y), vec2(iw, 56.0));
                                let resp = ui.interact(row, Id::new(("srv-pub-item", i)), Sense::click());
                                let on = *target == Some(i);
                                let fill = if on { hexa(0x8215ed, 0.25) } else if resp.hovered() { hex(0x0c0a26) } else { hex(0x080820) };
                                p.rect(row, 12.0, fill, Stroke::new(1.0, hex(if on { 0xa082de } else { 0x2c2440 })), StrokeKind::Inside);
                                let th = Rect::from_min_size(pos2(row.left() + 8.0, row.top() + 8.0), vec2(40.0, 40.0));
                                p.rect_filled(th, 9.0, hex(BG));
                                if !self.image(&p, &s.icon, th, 9.0, vec2(0.5, 0.5), false) {
                                    let initial: String = s.name.chars().take(1).flat_map(char::to_uppercase).collect();
                                    p.text(th.center(), Align2::CENTER_CENTER, initial, bold(18.0), hex(0xd99cff));
                                }
                                let (badge, bc) = if s.published { ("Público", 0x34d399) } else { ("Privado", 0xc084fc) };
                                let bg = galley(&p, badge, bold(11.0), hex(bc), 100.0, 0.0);
                                let bw = bg.size().x + 18.0;
                                let br = Rect::from_min_size(pos2(row.right() - 10.0 - bw, row.center().y - 11.0), vec2(bw, 22.0));
                                p.rect_filled(br, 11.0, hexa(bc, 0.14));
                                p.galley(pos2(br.left() + 9.0, br.center().y - bg.size().y * 0.5), bg, hex(bc));
                                let tw = br.left() - th.right() - 22.0;
                                p.galley(pos2(th.right() + 12.0, row.top() + 10.0), galley(&p, &s.name, bold(14.0), hex(0xf1e7ff), tw, 0.0), hex(0xf1e7ff));
                                p.galley(pos2(th.right() + 12.0, row.top() + 31.0), galley(&p, &format!("{} · {}", s.address, s.category), regular(11.0), hex(0xa99bbd), tw, 0.0), hex(0xa99bbd));
                                if resp.clicked() {
                                    *target = Some(i);
                                    *visible = s.published;
                                }
                                y += 62.0;
                            }
                            y += 10.0;
                            p.text(pos2(x, y), Align2::LEFT_TOP, "Visibilidad en el catálogo", bold(12.0), hex(0xd0c3e3));
                            y += 26.0;
                            let bw = (iw - 10.0) / 2.0;
                            for (k, (sym, strong, small, public)) in [(LOCK, "Privado", "Solo visible en Tus servidores", false), (GLOBE, "Público", "Visible en Descubrir y Tus servidores", true)].into_iter().enumerate() {
                                let b = Rect::from_min_size(pos2(x + k as f32 * (bw + 10.0), y), vec2(bw, 64.0));
                                let resp = ui.interact(b, Id::new(("srv-pub-vis", k)), Sense::click());
                                let on = *visible == public;
                                let fill = if on { hexa(0x8215ed, 0.25) } else if resp.hovered() { hex(0x0c0a26) } else { hex(0x080820) };
                                p.rect(b, 12.0, fill, Stroke::new(1.0, hex(if on { 0xa082de } else { 0x2c2440 })), StrokeKind::Inside);
                                icon(&p, sym, pos2(b.left() + 26.0, b.center().y), 20.0, hex(if on { 0xe4c7ff } else { 0xb7a6cf }), 1.8);
                                p.text(pos2(b.left() + 48.0, b.top() + 14.0), Align2::LEFT_TOP, strong, bold(14.0), hex(0xf1e7ff));
                                p.galley(pos2(b.left() + 48.0, b.top() + 35.0), galley(&p, small, regular(11.0), hex(0xa99bbd), bw - 58.0, 0.0), hex(0xa99bbd));
                                if resp.clicked() {
                                    *visible = public;
                                }
                            }
                            y += 72.0 + 16.0;
                        }
                        p.text(pos2(x, y), Align2::LEFT_TOP, error.as_str(), regular(12.0), hex(0xff9aa8));
                        y += 18.0 + 16.0;
                        if dialog_button(ui, &p, Rect::from_min_size(pos2(x, y), vec2(120.0, 42.0)), "srv-pub-cancel", "Cancelar", false) {
                            close = true;
                        }
                        if !owned.is_empty() && dialog_button(ui, &p, Rect::from_min_size(pos2(d.right() - 28.0 - 190.0, y), vec2(190.0, 42.0)), "srv-pub-save", "Guardar visibilidad", true) {
                            match self.save_publish(*target, *visible) {
                                Ok(()) => close = true,
                                Err(e) => *error = e,
                            }
                        }
                    }
                }
                if backdrop.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
            });
        self.modal = if next.is_some() { next } else if close { None } else { Some(modal) };
        if self.modal.is_none() {
            self.auto_from = Instant::now();
        }
    }
}

fn bar_label(p: &Painter, r: Rect, sym: &'static str, size: f32, width: f32, text: &str, color: Color32) {
    let g = galley(p, text, bold(17.0), color, r.width() - size - 30.0, 0.0);
    let total = size + 8.0 + g.size().x;
    let x = r.center().x - total * 0.5;
    icon(p, sym, pos2(x + size * 0.5, r.center().y), size, color, width);
    p.galley(pos2(x + size + 8.0, r.center().y - g.size().y * 0.5), g, color);
}

fn dialog_frame(p: &Painter, d: Rect) {
    p.add(RectShape::filled(d.translate(vec2(0.0, 24.0)), 22.0, Color32::from_black_alpha(150)).with_blur_width(80.0));
    p.rect(d, 22.0, hex(BG), Stroke::new(1.0, hex(0x695487)), StrokeKind::Inside);
}

fn close_button(ui: &mut Ui, p: &Painter, r: Rect, id: &str) -> bool {
    let resp = ui.interact(r, Id::new(id), Sense::click());
    p.rect(r, 12.0, hex(if resp.hovered() { 0x12122e } else { 0x080820 }), Stroke::new(1.0, hexa(0xb499f0, 0.3)), StrokeKind::Inside);
    icon(p, CLOSE, r.center(), 18.0, hex(0xe8dffa), 1.8);
    resp.clicked()
}

fn dialog_button(ui: &mut Ui, p: &Painter, r: Rect, id: &str, label: &str, primary: bool) -> bool {
    let resp = ui.interact(r, Id::new(id), Sense::click());
    let fill = if primary { hex(0x8215ed) } else { hex(0x080820) };
    let fill = if resp.hovered() { lerp_color(fill, Color32::WHITE, 0.12) } else { fill };
    let border = if primary { hex(0xa082de) } else { hexa(0xb499f0, 0.3) };
    p.rect(r, 12.0, fill, Stroke::new(1.0, border), StrokeKind::Inside);
    p.text(r.center(), Align2::CENTER_CENTER, label, if primary { bold(13.0) } else { regular(13.0) }, hex(0xe8dffa));
    resp.clicked()
}

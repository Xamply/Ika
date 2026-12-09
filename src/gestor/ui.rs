//! The Gestor's interface: the instance carousel (left window), the layer labels to the left of
//! the plates, the content of the chosen layer (right window) and what opens over it. Sizes and
//! colours are those of the .mgr-* rules of the WebView2 stylesheet.

use super::icons as ic;
use super::{Action, Gestor, InstFilter, InstallState, Menu, Mode, Tab, data, net, pretty_pack, stage};
use crate::comparador::scanner::ModInfo;
use crate::comparador::{initials, outfit_bold, outfit_medium, outfit_regular, outfit_semibold, paint_textured_poly, rounded_rect_pts};
use crate::home::CollectionArt;
use egui::{Align2, Color32, FontFamily, FontId, Id, Order, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::time::{Duration, Instant};
use winit::window::Window;

fn chakra(size: f32) -> FontId {
    FontId::new(size.round().max(9.0), FontFamily::Name("chakra-bold".into()))
}

fn chakra_semi(size: f32) -> FontId {
    FontId::new(size.round().max(9.0), FontFamily::Name("chakra-semibold".into()))
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, (a.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn hex(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn alpha(c: Color32, a: f32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    rgba(r, g, b, a)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    crate::comparador::lerp_color(a, b, t)
}

/// The wheel's movement this frame, in points (raw events: egui turns Ctrl + wheel into zoom).
fn wheel_points(i: &egui::InputState) -> f32 {
    i.events
        .iter()
        .map(|e| match e {
            egui::Event::MouseWheel { unit, delta, .. } => match unit {
                egui::MouseWheelUnit::Point => delta.y,
                egui::MouseWheelUnit::Line => delta.y * 40.0,
                egui::MouseWheelUnit::Page => delta.y * 300.0,
            },
            _ => 0.0,
        })
        .sum()
}

/// CSS ease towards a target, frame-rate independent.
fn ease(cur: &mut f32, target: f32, dt: f32, tau: f32) -> bool {
    let d = target - *cur;
    if d.abs() < 0.001 {
        *cur = target;
        return false;
    }
    *cur += d * (1.0 - (-dt / tau.max(1e-4)).exp());
    true
}

/// The layer accents (--tab of #mgr-panel[data-tab]).
fn tab_color(t: Tab) -> Color32 {
    match t {
        Tab::Mods => hex(0x38bdf8),
        Tab::Packs => hex(0xc084fc),
        Tab::Shaders => hex(0xf472b6),
        Tab::Config => hex(0x60a5fa),
        Tab::Base => hex(0x34d399),
    }
}

/// The labels' colours (.mgr-layer-* --c-glow), matched to the plates.
fn label_glow(t: Tab) -> Color32 {
    match t {
        Tab::Packs => hex(0x7dff2a),
        Tab::Shaders => hex(0xff6a2f),
        Tab::Mods => hex(0x9a45ff),
        Tab::Config => hex(0x5cd2ff),
        Tab::Base => hex(0x34d399),
    }
}

/// Categories of the mod scanner -> colour (CAT_COLOR).
#[allow(dead_code)]
pub(crate) fn cat_color(c: &str) -> Color32 {
    let table = [
        ("rendimiento", 0x8be36b),
        ("graficos", 0xc77dff),
        ("mundo", 0x34d3a0),
        ("estructuras", 0xe3a774),
        ("calidad de vida", 0x7aa2ff),
        ("ui", 0x4cc3ff),
        ("contenido", 0xff9f5a),
        ("combate", 0xff6b7a),
        ("construccion", 0xf5b841),
        ("audio", 0xff7eb6),
        ("dependencias", 0xa9aed0),
        ("utilidades", 0x5eead4),
    ];
    let norm: String = c.to_lowercase().replace(['á', 'à'], "a").replace('é', "e").replace('í', "i").replace('ó', "o").replace('ú', "u");
    for (k, v) in table {
        if norm == k || (norm.len() >= 5 && norm.starts_with(&k[..k.len().min(5)])) {
            return hex(v);
        }
    }
    let mut h: u32 = 0;
    for ch in norm.chars() {
        h = h.wrapping_mul(31).wrapping_add(ch as u32);
    }
    egui::ecolor::Hsva::new((h % 360) as f32 / 360.0, 0.55, 0.85, 1.0).into()
}

/// A card's animated geometry in the carousel (CSS transitions of .mgr-inst-card).
#[derive(Clone, Copy)]
pub struct CardAnim {
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub o: f32,
    pub hover: f32,
    pub k: i32,
}

/// The filter pill's glider (a spring like cubic-bezier(0.34, 1.56, 0.64, 1)).
#[derive(Clone, Copy, Default)]
pub struct Glide {
    pub x: f32,
    pub w: f32,
    pub vx: f32,
    pub vw: f32,
    pub init: bool,
}

impl Glide {
    fn step(&mut self, x: f32, w: f32, dt: f32, reduced: bool) -> bool {
        if !self.init || reduced {
            *self = Self { x, w, vx: 0.0, vw: 0.0, init: true };
            return false;
        }
        let (k, c) = (260.0, 22.0);
        for (p, v, t) in [(&mut self.x, &mut self.vx, x), (&mut self.w, &mut self.vw, w)] {
            let a = k * (t - *p) - c * *v;
            *v += a * dt;
            *p += *v * dt;
        }
        let moving = (self.x - x).abs() > 0.2 || (self.w - w).abs() > 0.2 || self.vx.abs() > 1.0 || self.vw.abs() > 1.0;
        if !moving {
            self.x = x;
            self.w = w;
        }
        moving
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DragWhat {
    MoveInst,
    MovePanel,
    ResizeInst(u8),
    ResizePanel(u8),
    Splitter,
}

#[derive(Clone, Copy, Debug)]
pub struct Drag {
    pub what: DragWhat,
    pub start: Pos2,
    pub place: Vec2,
    pub size: Vec2,
    pub moved: bool,
    pub filters_w: f32,
}

const RESIZE_DIRS: [(u8, Vec2); 8] = [
    (b'n', Vec2::new(0.0, -1.0)),
    (b's', Vec2::new(0.0, 1.0)),
    (b'e', Vec2::new(1.0, 0.0)),
    (b'w', Vec2::new(-1.0, 0.0)),
    (b'1', Vec2::new(1.0, -1.0)),
    (b'2', Vec2::new(-1.0, -1.0)),
    (b'3', Vec2::new(1.0, 1.0)),
    (b'4', Vec2::new(-1.0, 1.0)),
];

/// The frame of a window: its fill only, without border or shadow. Both windows share the
/// same translucent fill.
fn window_frame(p: &Painter, r: Rect, _inst: bool) {
    p.rect_filled(r, 16.0, rgba(4, 4, 22, 0.86));
}

/// A minimised window: a 52 px square with the icon and a badge (.is-minimized).
fn minimized(ui: &mut Ui, r: Rect, id: &str, icon: &'static str, badge: &str) -> egui::Response {
    let resp = ui.interact(r, Id::new(id), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Grab);
    let p = ui.painter();
    let hot = resp.hovered();
    p.rect_filled(r.expand(6.0), 18.0, rgba(168, 85, 247, if hot { 0.22 } else { 0.14 }));
    p.rect(r, 14.0, rgba(14, 9, 32, 0.94), Stroke::new(1.5, rgba(if hot { 192 } else { 168 }, if hot { 132 } else { 85 }, if hot { 252 } else { 247 }, if hot { 0.9 } else { 0.6 })), StrokeKind::Inside);
    ic::draw(p, icon, r.center(), 22.0, hex(0xc4b5fd), 2.2);
    if !badge.is_empty() {
        let g = p.layout_no_wrap(badge.to_string(), outfit_bold(10.5), Color32::WHITE);
        let br = Rect::from_center_size(pos2(r.right() - 2.0, r.top() + 2.0), vec2(g.size().x + 12.0, 17.0));
        p.rect(br, 99.0, hex(0x7c3aed), Stroke::new(1.0, rgba(255, 255, 255, 0.35)), StrokeKind::Inside);
        p.galley(br.center() - g.size() * 0.5, g, Color32::WHITE);
    }
    resp
}

impl Gestor {
    pub(crate) fn load_logos(&mut self, ctx: &egui::Context) {
        if self.logos.is_none() {
            let load = |bytes: &[u8], name: &str| {
                let img = image::load_from_memory(bytes)
                    .map(|i| {
                        if i.width() > 64 || i.height() > 64 {
                            i.resize_to_fill(64, 64, image::imageops::FilterType::Triangle).to_rgba8()
                        } else {
                            i.to_rgba8()
                        }
                    })
                    .unwrap_or_default();
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                ctx.load_texture(name, ci, egui::TextureOptions::LINEAR)
            };
            self.logos = Some([load(super::MODRINTH_LOGO, "mgr-modrinth"), load(super::CURSEFORGE_LOGO, "mgr-curseforge")]);
            self.vendors = Some([
                load(include_bytes!("../home/java-vendors/mojang.png"), "mgr-java-mojang"),
                load(include_bytes!("../home/java-vendors/adoptium.png"), "mgr-java-adoptium"),
                load(include_bytes!("../home/java-vendors/zulu.png"), "mgr-java-zulu"),
                load(include_bytes!("../home/java-vendors/semeru.png"), "mgr-java-semeru"),
            ]);
        }
    }

    /// Draws the whole section.
    pub fn paint(&mut self, ctx: &egui::Context, window: &Window, art: Option<CollectionArt>, now: Instant) {
        self.hit.clear();
        self.modal_open = false;
        self.scrolling = ctx.input(|i| wheel_points(i).abs() > 0.1);
        self.zoom_zones = ZoomZones::default();
        if !self.active {
            return;
        }
        let dt = now.saturating_duration_since(self.last_frame).as_secs_f32().clamp(0.0, 0.1);
        self.last_frame = now;
        self.frame_seq = self.frame_seq.wrapping_add(1).max(1);
        self.load_logos(ctx);
        let size = window.inner_size();
        let dpi = crate::ui_scale(window);
        let (win_w, win_h) = (size.width as f32 / dpi, size.height as f32 / dpi);
        // .view-mgr-container: padding 56px 24px 172px below the 52 px titlebar
        let dock = (crate::dock::reserved_height(window) / dpi).max(150.0);
        let area = Rect::from_min_max(pos2(24.0, 52.0 + 56.0), pos2(win_w - 24.0, (win_h - dock - 22.0).max(52.0 + 56.0 + 300.0)));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(win_w, win_h));
        let opacity = self.opacity.clamp(0.0, 1.0);
        let slide = vec2(self.slide_offset, 0.0);

        // the grid: clamp(392px, 25vw, 430px) | 1fr | clamp(340px, 29vw, 440px), gap 18
        let vw = win_w / 100.0;
        let left_w = (25.0 * vw).clamp(392.0, 430.0);
        let right_w = (32.0 * vw).clamp(380.0, 500.0);
        let center = Rect::from_min_max(pos2(area.left() + left_w + 18.0, area.top()), pos2(area.right() - right_w - 18.0, area.bottom()));
        let square = self.fit_plates(center, screen, dock);
        let t = self.time(now);
        let reduce = self.reduced_motion;

        // floating (7 s, 6 units, each plate 1.4 s apart) and the lift of the chosen / hovered plate
        let active_idx = self.tab.index();
        for i in 0..4 {
            let float = if reduce { 0.0 } else { -3.0 * (1.0 - (((t + i as f32 * 1.4) / 7.0) * std::f32::consts::TAU).cos()) };
            let target = if i == active_idx { -12.0 } else if self.hover == Some(i) { -6.0 } else { 0.0 };
            ease(&mut self.lift_base[i], target, dt, 0.09);
            self.lift[i] = self.lift_base[i] + float;
        }
        let speed = |i: usize| 2.2 + i as f32 * 0.5;
        let dir = |i: usize| if i % 2 == 1 { -1.0 } else { 1.0 };
        let wrap = |x: f32| x.rem_euclid(100.0);
        let offs = std::array::from_fn(|i| wrap(t * speed(i) * dir(i) + i as f32 * 23.0));
        let offs2 = std::array::from_fn(|i| wrap(-(t * speed(i) * dir(i) * 1.3 + i as f32 * 23.0)));
        // the island is there at once, as the rest of the section (no fade-in)
        let fade = if self.assets.ready() { 1.0 } else { 0.0 };
        let frame = stage::Frame {
            square: square.translate(slide),
            time: t,
            opacity,
            island: fade,
            lift: [self.lift[0], self.lift[1], self.lift[2], self.lift[3]],
            offs,
            offs2,
            veil: [0.26, area.top() - 56.0, win_h],
            dock_scale: crate::dock::scale_logical(window),
            seq: self.frame_seq,
        };

        // the atmosphere and the island, under everything
        egui::Area::new(Id::new("gestor-world"))
            .order(Order::Background)
            .fixed_pos(Pos2::ZERO)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                if self.assets.ready() {
                    ui.painter().add(stage::callback(screen, stage::Layer::Shade, frame, &self.assets));
                    ui.painter().add(stage::callback(screen, stage::Layer::Veil, frame, &self.assets));
                    ui.painter().add(stage::callback(screen, stage::Layer::Island, frame, &self.assets));
                }
            });

        egui::Area::new(Id::new("gestor-section"))
            .order(Order::Middle)
            .fixed_pos(Pos2::ZERO)
            .default_size(screen.size())
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.multiply_opacity(opacity);
                if self.assets.ready() {
                    ui.painter().add(stage::callback(screen, stage::Layer::Plates, frame, &self.assets));
                }
                self.paint_labels(ui, square, center, dt, now);
                self.plate_hits(ui, square);
                self.paint_instances(ui, area, left_w, art, dt, now);
                self.paint_panel(ui, area, right_w, art, dt, now);
                self.paint_toast(ui, screen, dock, now);
            });
        self.paint_overlays(ctx, screen, art, now);
        let lost = ctx.input(|i| i.pointer.any_released());
        if lost && self.drag.is_some() {
            self.drag = None;
            self.save_prefs();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.menu.is_some() {
                self.menu = None;
                self.confirm = None;
            } else if self.detail.is_some() {
                self.close_detail();
            } else if self.cfg.is_some() {
                self.close_cfg();
            }
        }
        self.flush_icon_requests();
    }

    /// The plates' square: centred on the window's axis like the Play button, shrunk if the
    /// labels or the right panel would not fit (fitPlates).
    fn fit_plates(&self, c: Rect, screen: Rect, dock: f32) -> Rect {
        let lift = 0.12;
        let offset_y = 50.0;
        let compact = c.width() < 760.0;
        let label_w = if compact { 178.0 } else { 250.0 };
        let axis = screen.center().x;
        let by_left = (axis - c.left() - label_w) / 0.392;
        let by_right = (c.right() - axis) / 0.392;
        let by_height = (screen.bottom() - 196.0_f32.max(dock) - c.top() - offset_y) / (0.85 - lift);
        let size = by_left.min(by_right).min(by_height).min(1100.0).max(260.0).round();
        Rect::from_min_size(pos2((axis - size / 2.0).round(), (c.top() - size * lift + offset_y).round()), vec2(size, size))
    }

    /// Hovering or clicking a plate's rhombus (the top one is above the others).
    fn plate_hits(&mut self, ui: &mut Ui, sq: Rect) {
        let u = sq.width() / 1000.0;
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let blocked = self.drag.is_some() || self.menu.is_some();
        let mut over = None;
        if let Some(p) = pointer.filter(|_| !blocked) {
            for i in 0..4 {
                let y = 225.0 + i as f32 * 125.0 + self.lift[i];
                let q = vec2(((p.x - sq.left()) / u - 500.0).abs() / 392.0, ((p.y - sq.top()) / u - y).abs() / 96.0);
                if q.x + q.y <= 1.0 {
                    over = Some(i);
                    break;
                }
            }
        }
        let label_over = self.label_over;
        let hovered = over.or(label_over);
        if hovered != self.hover {
            self.hover = hovered;
        }
        if let Some(i) = over {
            let r = Rect::from_center_size(pos2(sq.center().x, sq.top() + (225.0 + i as f32 * 125.0) * u), vec2(784.0 * u, 192.0 * u));
            self.hit.push(r);
            let resp = ui.interact(r, Id::new(("mgr-plate", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                self.set_tab(Tab::ORDER[i]);
            }
        }
    }
}

/// The label card's outline in its 260x64 box (the path of .mgr-layer-c-svg):
/// M32,1 L240,1 Q258,1 252,17 L242,47 Q236,63 218,63 L32,63 A31,31 0 0 1 32,1 Z
fn label_outline() -> &'static [Pos2] {
    static P: std::sync::OnceLock<Vec<Pos2>> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        let mut out = Vec::new();
        let q = |out: &mut Vec<Pos2>, a: Pos2, c: Pos2, b: Pos2| {
            for s in 1..=10 {
                let t = s as f32 / 10.0;
                let m = 1.0 - t;
                out.push(pos2(m * m * a.x + 2.0 * m * t * c.x + t * t * b.x, m * m * a.y + 2.0 * m * t * c.y + t * t * b.y));
            }
        };
        out.push(pos2(32.0, 1.0));
        out.push(pos2(240.0, 1.0));
        q(&mut out, pos2(240.0, 1.0), pos2(258.0, 1.0), pos2(252.0, 17.0));
        out.push(pos2(242.0, 47.0));
        q(&mut out, pos2(242.0, 47.0), pos2(236.0, 63.0), pos2(218.0, 63.0));
        out.push(pos2(32.0, 63.0));
        for s in 1..20 {
            let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * s as f32 / 20.0;
            out.push(pos2(32.0 + 31.0 * a.cos(), 32.0 + 31.0 * a.sin()));
        }
        out
    })
}

/// The border's colour along x: medium on the left arc, nothing in the middle, bright on the slant.
fn label_border_alpha(x: f32) -> f32 {
    let stops = [(0.0, 0.72), (0.14, 0.68), (0.22, 0.25), (0.28, 0.0), (0.55, 0.0), (0.65, 0.25), (0.78, 0.65), (0.88, 0.95), (1.0, 1.0)];
    let t = (x / 260.0).clamp(0.0, 1.0);
    for w in stops.windows(2) {
        let ((a, va), (b, vb)) = (w[0], w[1]);
        if t <= b {
            return va + (vb - va) * ((t - a) / (b - a).max(1e-6));
        }
    }
    1.0
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

impl Gestor {
    /// The counts under each label (counts() of manager.js).
    fn layer_counts(&self) -> [String; 5] {
        let Some(i) = self.sel_inst() else { return Default::default() };
        let mods = self.mods_of(&i.path);
        let packs = self.packs_of(&i.path);
        let rp = packs.map_or(i.resourcepack_count, |p| p.resourcepacks.len());
        let sh = packs.map_or(i.shader_count, |p| p.shaders.len());
        let active = mods.map_or(i.mod_count, |m| m.iter().filter(|m| !m.is_disabled).count());
        let cfg = self.contents.get(&i.path).and_then(|c| c.cfg_files.as_ref()).map_or_else(|| "(archivos de los mods)".to_string(), |f| plural(f.len(), "archivo", "archivos"));
        let loader = if i.loader.is_empty() { "Vanilla" } else { &i.loader };
        let lv = i.loader_version.as_deref().filter(|v| !v.is_empty()).map(|v| format!(" {v}")).unwrap_or_default();
        [plural(rp, "pack", "packs"), plural(sh, "shader", "shaders"), plural(active, "mod", "mods"), cfg, format!("{} • {loader}{lv}", if i.mc_version.is_empty() { "?" } else { &i.mc_version })]
    }

    fn paint_labels(&mut self, ui: &mut Ui, sq: Rect, center: Rect, dt: f32, now: Instant) {
        self.zoom_zones.plates = center;
        let u = sq.width() / 1000.0;
        let compact = center.width() < 760.0;
        let z = self.plate_zoom;
        let (w, h) = if compact { (195.0, 52.0) } else { (260.0, 64.0) };
        let counts = self.layer_counts();
        let mut over = None;
        let t = self.time(now);
        for (idx, tab) in Tab::ORDER.into_iter().enumerate() {
            let y = if idx < 4 { 225.0 + idx as f32 * 125.0 } else { 905.0 - 160.0 };
            // right: calc(89.2% + 26px) of the square
            let right = sq.left() + sq.width() * 0.108 - if compact { 16.0 } else { 26.0 };
            let base = Rect::from_min_size(pos2(right - w, sq.top() + y * u - h / 2.0), vec2(w, h));
            // a stable hit buffer around the card (::before inset -14 -6 -6 -6)
            let hit = Rect::from_min_max(base.min - vec2(6.0, 14.0), base.max + vec2(6.0, 6.0));
            self.hit.push(hit);
            let resp = ui.interact(hit, Id::new(("mgr-layer", idx)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            let pointer_on = resp.hovered() && self.drag.is_none();
            if pointer_on {
                over = Some(idx);
            }
            if resp.clicked() {
                self.set_tab(tab);
            }
            let on = self.tab == tab;
            let hovered = self.hover == Some(idx) || pointer_on;
            if hovered && self.label_hover_at[idx].is_none() {
                self.label_hover_at[idx] = Some(now);
            } else if !hovered {
                self.label_hover_at[idx] = None;
            }
            let target = if on { -12.0 } else if hovered { -6.0 } else { 0.0 };
            ease(&mut self.label_lift[idx], target, dt, 0.12);
            let r = base.translate(vec2(0.0, self.label_lift[idx]));
            let p = ui.painter();
            let glow = label_glow(tab);
            let sx = r.width() / 260.0;
            let sy = r.height() / 64.0;
            let pts: Vec<Pos2> = label_outline().iter().map(|q| pos2(r.left() + q.x * sx, r.top() + q.y * sy)).collect();
            // body rgba(4,4,22,.8)
            p.add(Shape::convex_polygon(pts.clone(), rgba(4, 4, 22, 0.8), Stroke::NONE));
            let bright: f32 = if on { 1.22 } else if hovered { 1.15 } else { 1.0 };
            let bw = if on { 1.7 } else if hovered { 1.6 } else { 1.4 };
            // the border with its neon bloom (blur 1 and 2.5)
            let n = pts.len();
            // one closed path per layer (not a segment each): the joins stay smooth on the curves
            let c = glow.linear_multiply(bright.min(1.2));
            let (left, kx) = (r.left(), sx);
            for (width, a) in [(bw + 5.0, 0.18), (bw + 2.0, 0.35), (bw, 1.0)] {
                let color = egui::epaint::ColorMode::UV(std::sync::Arc::new(move |_, q: Pos2| alpha(c, (label_border_alpha((q.x - left) / kx) * a).min(1.0))));
                let stroke = egui::epaint::PathStroke { width, color, kind: StrokeKind::Middle };
                p.add(egui::epaint::PathShape::closed_line(pts.clone(), stroke));
            }
            // hover: a light sweeping across the card and two sparks running along its edge
            if let Some(at) = self.label_hover_at[idx].filter(|_| !self.reduced_motion) {
                let e = now.saturating_duration_since(at).as_secs_f32();
                if e < 0.75 {
                    let k = 1.0 - (1.0 - e / 0.75).powi(3);
                    let op = if e < 0.11 { e / 0.11 } else { 1.0 - k };
                    let x = r.left() + (-70.0 + 340.0 * k) * sx;
                    let clip = p.with_clip_rect(r);
                    let skew = 14.0 * sy;
                    let quad = vec![pos2(x + skew, r.top()), pos2(x + 56.0 * sx + skew, r.top()), pos2(x + 56.0 * sx - skew, r.bottom()), pos2(x - skew, r.bottom())];
                    clip.add(Shape::convex_polygon(quad, rgba(255, 255, 255, 0.13 * op), Stroke::NONE));
                }
                let fade = (e / 0.3).min(1.0) * 0.95;
                let total: f32 = (0..n).map(|k| pts[k].distance(pts[(k + 1) % n])).sum();
                for start in [0.0, 0.5] {
                    let s0 = ((e / 2.2 + start) % 1.0) * total;
                    let len = 0.09 * total;
                    let mut acc = 0.0;
                    let mut seg = Vec::new();
                    for k in 0..n * 2 {
                        let a0 = pts[k % n];
                        let b0 = pts[(k + 1) % n];
                        let l = a0.distance(b0);
                        let (lo, hi) = (acc, acc + l);
                        if hi > s0 && lo < s0 + len {
                            let ta = ((s0 - lo) / l).clamp(0.0, 1.0);
                            let tb = ((s0 + len - lo) / l).clamp(0.0, 1.0);
                            if seg.is_empty() {
                                seg.push(a0 + (b0 - a0) * ta);
                            }
                            seg.push(a0 + (b0 - a0) * tb);
                        }
                        acc = hi;
                        if acc > s0 + len {
                            break;
                        }
                    }
                    if seg.len() > 1 {
                        p.add(Shape::line(seg.clone(), Stroke::new(5.0, alpha(glow, 0.3 * fade))));
                        p.add(Shape::line(seg, Stroke::new(2.4, alpha(glow, fade))));
                    }
                }
            }
            // the icon inside the C, then its name and how many
            let icon_c = pos2(r.left() + (5.0 + if compact { 24.0 } else { 27.0 }) * sx.min(1.0), r.center().y);
            let icon_s = if compact { 28.0 } else { 44.0 } * if hovered || on { 1.04 } else { 1.0 };
            let icol = if tab == Tab::Base { hex(0xa2fff6) } else { glow };
            let anim = self.label_hover_at[idx].map(|at| now.saturating_duration_since(at).as_secs_f32()).filter(|_| !self.reduced_motion);
            paint_layer_icon(p, tab, icon_c, icon_s, icol, anim);
            let tx = r.left() + if compact { 64.0 } else { 70.0 };
            let open = hovered as u8 as f32;
            let name_f = chakra(if compact { 13.5 } else { 15.5 } * z);
            let sub_f = outfit_medium(if compact { 11.0 } else { 12.5 } * z);
            let clip = p.with_clip_rect(Rect::from_min_max(pos2(tx - 2.0, r.top()), pos2(r.right() - 16.0, r.bottom())));
            let name = tab.title();
            let name_pos = pos2(tx + 4.0 * open, r.center().y - 1.0);
            if on {
                clip.text(name_pos + vec2(0.0, 0.0), Align2::LEFT_BOTTOM, name, name_f.clone(), alpha(glow, 0.45));
            }
            let spacing = if hovered { 0.06 * name_f.size } else { 0.02 * name_f.size };
            let mut job = egui::text::LayoutJob::default();
            job.append(name, 0.0, egui::TextFormat { font_id: name_f, color: Color32::WHITE, extra_letter_spacing: spacing, ..Default::default() });
            let g = ui.fonts_mut(|f| f.layout_job(job));
            clip.galley(pos2(name_pos.x, name_pos.y - g.size().y), g, Color32::WHITE);
            clip.text(pos2(tx + 7.0 * open, r.center().y + 2.0), Align2::LEFT_TOP, &counts[idx], sub_f, alpha(glow, 0.95));
            let _ = t;
        }
        self.label_over = over;
    }
}

/// The label icons, drawn in parts so each part moves on hover (style.css "Gestor layer hover").
fn paint_layer_icon(p: &Painter, tab: Tab, c: Pos2, size: f32, col: Color32, anim: Option<f32>) {
    let w = 2.3;
    let spring = |t: f32| 1.0 - (-6.0 * t).exp() * (12.0 * t).cos();
    let lerp_keys = |t: f32, keys: &[(f32, f32)]| -> f32 {
        for k in keys.windows(2) {
            if t <= k[1].0 {
                let f = ((t - k[0].0) / (k[1].0 - k[0].0).max(1e-6)).clamp(0.0, 1.0);
                return k[0].1 + (k[1].1 - k[0].1) * spring(f).clamp(0.0, 1.3);
            }
        }
        keys.last().map_or(0.0, |k| k.1)
    };
    match tab {
        Tab::Packs => {
            let t = anim.map_or(0.0, |e| (e % 1.5) / 1.5);
            let top = if anim.is_some() { lerp_keys(t, &[(0.0, 0.0), (0.35, -3.6), (0.6, 0.4), (1.0, 0.0)]) } else { 0.0 };
            let mid = if anim.is_some() { lerp_keys(t, &[(0.0, 0.0), (0.4, -0.6), (0.65, 0.0), (1.0, 0.0)]) } else { 0.0 };
            let bot = if anim.is_some() { lerp_keys(t, &[(0.0, 0.0), (0.45, 3.2), (0.7, -0.3), (1.0, 0.0)]) } else { 0.0 };
            ic::draw_xf(p, ic::L_PACK_TOP, c, size, col, w, |q| pos2(q.x, q.y + top));
            ic::draw_xf(p, ic::L_PACK_MID, c, size, col, w, |q| pos2(q.x, q.y + mid));
            ic::draw_xf(p, ic::L_PACK_BOT, c, size, col, w, |q| pos2(q.x, q.y + bot));
        }
        Tab::Shaders => {
            let s = if anim.is_some() { 1.08 } else { 1.0 };
            ic::draw_xf(p, ic::IMAGE, c, size, col, w, |q| pos2(12.0 + (q.x - 12.0) * s, 12.0 + (q.y - 12.0) * s));
        }
        Tab::Mods => {
            let t = anim.map_or(1.0, |e| (e % 1.6) / 1.6);
            let (dx, dy, rot, sc) = if anim.is_none() || t >= 0.52 {
                (0.0, 0.0, 0.0, 1.0)
            } else if t < 0.25 {
                let k = t / 0.25;
                (-2.5 * k, 1.5 * k, -14.0 * k, 1.0)
            } else if t < 0.42 {
                let k = (t - 0.25) / 0.17;
                (-2.5 + 3.1 * k, 1.5 - 1.9 * k, -14.0 + 18.0 * k, 1.0 + 0.06 * k)
            } else {
                let k = (t - 0.42) / 0.1;
                (0.6 * (1.0 - k), -0.4 * (1.0 - k), 4.0 * (1.0 - k), 1.06 - 0.06 * k)
            };
            let (s, co) = rot.to_radians().sin_cos();
            ic::draw_xf(p, ic::PUZZLE, c, size, col, w, |q| {
                let (x, y) = ((q.x - 12.0) * sc, (q.y - 12.0) * sc);
                pos2(12.0 + x * co - y * s + dx, 12.0 + x * s + y * co + dy)
            });
            if anim.is_some() {
                let a = if t < 0.38 { 0.0 } else if t < 0.46 { (t - 0.38) / 0.08 } else if t < 0.7 { 1.0 - (t - 0.46) / 0.24 } else { 0.0 };
                let sc = if t < 0.46 { 0.5 + 0.6 * (t / 0.46) } else { 1.1 + 0.25 * ((t - 0.46) / 0.54) };
                if a > 0.01 {
                    ic::draw_xf(p, ic::L_SPARKS, c, size, alpha(col, a), w, |q| pos2(12.0 + (q.x - 12.0) * sc, 12.0 + (q.y - 12.0) * sc));
                }
            }
        }
        Tab::Config => {
            let t = anim.map_or(1.0, |e| (e % 1.8) / 1.8);
            let (dy, rot) = if anim.is_none() || t >= 0.55 { (0.0, 0.0) } else if t < 0.3 { (-1.6 * t / 0.3, -4.0 * t / 0.3) } else { let k = (t - 0.3) / 0.25; (-1.6 * (1.0 - k), -4.0 * (1.0 - k)) };
            let (s, co) = rot.to_radians().sin_cos();
            let xf = |q: Pos2| {
                let (x, y) = (q.x - 12.0, q.y - 12.0);
                pos2(12.0 + x * co - y * s, 12.0 + x * s + y * co + dy)
            };
            ic::draw_xf(p, ic::L_PAGE, c, size, col, w, xf);
            for (line, delay, full) in [(ic::L_LINE1, 0.0, 6.0), (ic::L_LINE2, 0.1, 4.0)] {
                let k = if anim.is_some() { (((t - delay).rem_euclid(1.0) - 0.15) / 0.35).clamp(0.0, 1.0) } else { 1.0 };
                let _ = line;
                let y = if full == 6.0 { 13.0 } else { 17.0 };
                let a = xf(pos2(9.0, y));
                let b = xf(pos2(9.0 + full * k, y));
                let kk = size / 24.0;
                let map = |q: Pos2| pos2(c.x + (q.x - 12.0) * kk, c.y + (q.y - 12.0) * kk);
                if k > 0.02 {
                    p.line_segment([map(a), map(b)], Stroke::new(w * kk, col));
                    p.circle_filled(map(a), w * kk * 0.5, col);
                    p.circle_filled(map(b), w * kk * 0.5, col);
                }
            }
        }
        Tab::Base => {
            let t = anim.map_or(1.0, |e| (e % 2.0) / 2.0);
            let (sx, dy) = if anim.is_none() || t >= 0.56 { (1.0, 0.0) } else if t < 0.22 { (1.0 - 0.88 * t / 0.22, -t / 0.22) } else if t < 0.44 { let k = (t - 0.22) / 0.22; (0.12 + 0.96 * k, -1.0 - 0.4 * k) } else { let k = (t - 0.44) / 0.12; (1.08 - 0.08 * k, -1.4 * (1.0 - k)) };
            let xf = |q: Pos2| pos2(12.0 + (q.x - 12.0) * sx, q.y + dy);
            ic::draw_xf(p, ic::L_CUBE, c, size, col, w, xf);
            let k = if anim.is_some() { ((t - 0.15) / 0.35).clamp(0.0, 1.0) } else { 1.0 };
            for (a, b) in [(pos2(12.0, 12.0), pos2(20.0, 7.5)), (pos2(12.0, 12.0), pos2(12.0, 21.0)), (pos2(12.0, 12.0), pos2(4.0, 7.5))] {
                let kk = size / 24.0;
                let map = |q: Pos2| {
                    let q = xf(q);
                    pos2(c.x + (q.x - 12.0) * kk, c.y + (q.y - 12.0) * kk)
                };
                if k > 0.02 {
                    let e = a + (b - a) * k;
                    p.line_segment([map(a), map(e)], Stroke::new(w * kk, col));
                    p.circle_filled(map(e), w * kk * 0.5, col);
                }
            }
        }
    }
}

/// The search box of both windows (.mgr-search): a rounded field with the lens on its left.
fn search_box(ui: &mut Ui, r: Rect, id: &str, text: &mut String, hint: &str, pill: bool) -> egui::Response {
    let p = ui.painter().clone();
    let te_id = Id::new(id);
    let focused = ui.memory(|m| m.has_focus(te_id));
    let radius = if pill { r.height() / 2.0 } else { 12.0 };
    let bg = if pill { rgba(14, 10, 32, 0.65) } else { rgba(4, 4, 20, 0.6) };
    if focused {
        p.rect_filled(r.expand(3.0), radius + 3.0, rgba(124, 92, 255, 0.2));
    }
    // no border: its 1 px edge showed up as horizontal lines (the focus glow marks it instead)
    p.rect_filled(r, radius, bg);
    crate::search_icon::draw(&p, pos2(r.left() + 19.0, r.center().y), 14.0, hex(0x9d95c8));
    let input = Rect::from_min_max(pos2(r.left() + 34.0, r.top()), pos2(r.right() - 10.0, r.bottom()));
    ui.put(
        input,
        egui::TextEdit::singleline(text)
            .id(te_id)
            .hint_text(egui::RichText::new(hint).font(outfit_regular(12.5)).color(hex(0x8d86b5)))
            .font(outfit_regular(12.5))
            .text_color(hex(0xece8ff))
            .vertical_align(egui::Align::Center)
            .margin(egui::Margin::symmetric(0, 2))
            .frame(egui::Frame::NONE)
            .desired_width(input.width()),
    )
}

impl Gestor {
    /// The vendors that have a picture in the launcher (JAVA_VENDOR_CONFIGS icons).
    fn vendor_icon(&self, vendor: &str) -> Option<egui::TextureId> {
        let i = match vendor {
            "Mojang" => 0,
            "Adoptium" => 1,
            "Azul Zulu" => 2,
            "IBM Semeru" => 3,
            _ => return None,
        };
        self.vendors.as_ref().map(|v| v[i].id())
    }

    fn inst_rect(&self, area: Rect, left_w: f32) -> Rect {
        // .mgr-carousel-col: left 140px inside its column; resizable and draggable
        let w = if self.inst_size.x > 0.0 { self.inst_size.x } else { left_w };
        let h = if self.inst_size.y > 0.0 { self.inst_size.y.min(area.height()) } else { area.height() };
        Rect::from_min_size(pos2(area.left() + 140.0, area.top()), vec2(w, h)).translate(self.inst_place)
    }

    fn paint_instances(&mut self, ui: &mut Ui, area: Rect, left_w: f32, art: Option<CollectionArt>, dt: f32, now: Instant) {
        let r = self.inst_rect(area, left_w);
        if self.inst_min {
            let mr = Rect::from_min_size(r.min, vec2(52.0, 52.0));
            self.hit.push(mr);
            let resp = minimized(ui, mr, "mgr-min-inst", ic::GRID, &self.instances.len().to_string());
            self.drag_window(ui, &resp, DragWhat::MoveInst, true);
            return;
        }
        self.hit.push(r);
        let p = ui.painter().clone();
        window_frame(&p, r, true);
        self.resize_handles(ui, r, true);
        // head: icon, "Instancias N", minimise
        let head = Rect::from_min_size(pos2(r.left() + 12.0, r.top() + 10.0), vec2(r.width() - 22.0, 30.0));
        let grip = ui.interact(head, Id::new("mgr-inst-head"), Sense::click_and_drag());
        self.drag_window(ui, &grip, DragWhat::MoveInst, false);
        let pi = Rect::from_center_size(pos2(head.left() + 12.0, head.center().y), vec2(24.0, 24.0));
        p.rect_filled(pi, 7.0, rgba(167, 139, 250, 0.14));
        ic::draw(&p, ic::GRID, pi.center(), 15.0, hex(0xa78bfa), 1.9);
        let title = p.layout_no_wrap("Instancias".into(), outfit_bold(20.0), Color32::WHITE);
        let tw = title.size().x;
        p.galley(pos2(pi.right() + 8.0, head.center().y - title.size().y / 2.0), title, Color32::WHITE);
        if !self.instances.is_empty() {
            p.text(pos2(pi.right() + 12.0 + tw, head.center().y + 1.0), Align2::LEFT_CENTER, self.instances.len().to_string(), outfit_semibold(15.0), hex(0xa39dc4));
        }
        // search + Crear
        let row = Rect::from_min_size(pos2(r.left() + 12.0, head.bottom() + 8.0), vec2(r.width() - 22.0, 32.0));
        let create_w = 78.0;
        let sr = Rect::from_min_max(row.min, pos2(row.right() - create_w - 8.0, row.bottom()));
        let mut q = self.inst_q.clone();
        if search_box(ui, sr, "mgr-inst-search", &mut q, "Buscar instancia...", true).changed() {
            self.inst_q = q;
        }
        let cr = Rect::from_min_max(pos2(sr.right() + 8.0, row.top()), row.max);
        let cresp = ui.interact(cr, Id::new("mgr-new"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let hot = cresp.hovered();
        let cr2 = cr.translate(vec2(0.0, if hot { -1.0 } else { 0.0 }));
        if hot {
            p.rect_filled(cr2.expand(4.0), 99.0, rgba(52, 211, 153, 0.18));
        }
        crate::comparador::paint_h_gradient_corners(&p, cr2, 16.0, 16.0, 16.0, 16.0, rgba(16, 185, 129, if hot { 0.42 } else { 0.22 }), rgba(5, 150, 105, if hot { 0.52 } else { 0.32 }));
        let fg = if hot { Color32::WHITE } else { hex(0x6ee7b7) };
        let rot = if hot { 90f32.to_radians() } else { 0.0 };
        let sc = if hot { 1.22 } else { 1.0 };
        ic::draw_xf(&p, ic::PLUS, pos2(cr2.left() + 22.0, cr2.center().y), 13.0, fg, 2.5, |q| {
            let (x, y) = ((q.x - 12.0) * sc, (q.y - 12.0) * sc);
            pos2(12.0 + x * rot.cos() - y * rot.sin(), 12.0 + x * rot.sin() + y * rot.cos())
        });
        p.text(pos2(cr2.left() + 34.0, cr2.center().y), Align2::LEFT_CENTER, "Crear", outfit_bold(13.0), fg);
        if cresp.clicked() {
            self.actions.push(Action::Create);
        }
        // filters: a capsule with the glider of Inicio
        let fr = Rect::from_min_size(pos2(r.left() + 12.0, row.bottom() + 8.0), vec2(r.width() - 22.0, 34.0));
        p.rect_filled(fr, 99.0, rgba(16, 11, 32, 0.5));
        let counts = [self.instances.len(), self.instances.iter().filter(|(i, ..)| self.is_recent(&i.path)).count(), self.instances.iter().filter(|(i, ..)| self.is_fav(&i.path)).count()];
        let cw = (fr.width() - 6.0 - 4.0) / 3.0;
        let chips = [(InstFilter::All, "Todos"), (InstFilter::Recent, "Recientes"), (InstFilter::Fav, "Favoritos")];
        let sel_i = chips.iter().position(|c| c.0 == self.filter).unwrap_or(0) as f32;
        let gx = fr.left() + 3.0 + sel_i * (cw + 2.0);
        let moving = self.glider.step(gx - fr.left(), cw, dt, self.reduced_motion);
        if moving {
            ui.ctx().request_repaint();
        }
        let glr = Rect::from_min_size(pos2(fr.left() + self.glider.x, fr.top() + 3.0), vec2(self.glider.w, 28.0));
        p.rect_filled(glr.expand(5.0), 99.0, rgba(124, 58, 237, 0.25));
        crate::comparador::paint_h_gradient_corners(&p, glr, 14.0, 14.0, 14.0, 14.0, hex(0x7c3aed), hex(0x6322db));
        for (k, (f, label)) in chips.into_iter().enumerate() {
            let br = Rect::from_min_size(pos2(fr.left() + 3.0 + k as f32 * (cw + 2.0), fr.top() + 3.0), vec2(cw, 28.0));
            let resp = ui.interact(br, Id::new(("mgr-chip", k)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() && self.filter != f {
                self.filter = f;
            }
            let on = self.filter == f;
            let lab = p.layout_no_wrap(label.into(), if on { outfit_bold(12.5) } else { outfit_semibold(12.5) }, Color32::WHITE);
            let num = p.layout_no_wrap(counts[k].to_string(), outfit_semibold(11.5), rgba(255, 255, 255, 0.85));
            let total = 13.0 + 5.0 + lab.size().x + 7.0 + num.size().x;
            let x0 = br.center().x - total / 2.0;
            let ih = resp.hovered();
            let ic_c = pos2(x0 + 6.5, br.center().y);
            let icol = rgba(255, 255, 255, if on || ih { 1.0 } else { 0.9 });
            match f {
                InstFilter::All => {
                    let s = if ih { 1.18 } else if on { 1.08 } else { 1.0 };
                    let a = if ih { 90f32.to_radians() } else { 0.0 };
                    for (cx, cy) in [(6.5, 6.5), (17.5, 6.5), (6.5, 17.5), (17.5, 17.5)] {
                        let (x, y) = ((cx - 12.0) * s, (cy - 12.0) * s);
                        let c = pos2(ic_c.x + (x * a.cos() - y * a.sin()) * 13.0 / 24.0, ic_c.y + (x * a.sin() + y * a.cos()) * 13.0 / 24.0);
                        p.rect_filled(Rect::from_center_size(c, vec2(3.8, 3.8) * s), 0.8, icol);
                    }
                }
                InstFilter::Recent => {
                    let a = if ih { 180f32.to_radians() } else { 0.0 };
                    ic::draw_xf(&p, ic::CLOCK, ic_c, 13.0, icol, 2.0, |q| {
                        let (x, y) = (q.x - 12.0, q.y - 12.0);
                        pos2(12.0 + x * a.cos() - y * a.sin(), 12.0 + x * a.sin() + y * a.cos())
                    });
                }
                InstFilter::Fav => {
                    let s = if ih { 1.2 } else if on { 1.08 } else { 1.0 };
                    if ih {
                        p.circle_filled(ic_c, 8.0, rgba(251, 191, 36, 0.25));
                    }
                    ic::fill(&p, ic::STAR_FILLED, ic_c, 13.0 * s, icol);
                }
            }
            p.galley(pos2(x0 + 18.0, br.center().y - lab.size().y / 2.0), lab, Color32::WHITE);
            p.galley(pos2(x0 + total - num.size().x, br.center().y - num.size().y / 2.0), num, Color32::WHITE);
        }
        let zone = Rect::from_min_max(pos2(r.left() + 1.0, fr.bottom() + 9.0), pos2(r.right() - 1.0, r.bottom() - 1.0));
        self.paint_carousel(ui, zone, art, dt, now);
    }

    /// The vertical coverflow: the chosen instance in the middle, two above and two below.
    fn paint_carousel(&mut self, ui: &mut Ui, zone: Rect, art: Option<CollectionArt>, dt: f32, now: Instant) {
        let p = ui.painter().with_clip_rect(zone);
        let vis = self.visible();
        if vis.is_empty() {
            let (t, s) = if self.instances.is_empty() { ("Sin instancias", "Crea una instancia para empezar.") } else { ("Ninguna instancia coincide", "Prueba con otra búsqueda u otro filtro.") };
            empty_msg(&p, zone, t, s);
            return;
        }
        let room = zone.height();
        let max_w = (zone.width() - 20.0).max(260.0);
        let vs = (room / 560.0).clamp(0.74, 1.0);
        let w0 = (364f32.min(max_w) * vs).round();
        let h0 = (w0 * 218.0 / 364.0).round();
        let w1 = (w0 * 280.0 / 364.0).round();
        let h1 = (w1 * 172.0 / 280.0).round();
        let w2 = (w0 * 224.0 / 364.0).round();
        let h2 = (w2 * 144.0 / 224.0).round();
        let mut step1 = (h0 / 2.0 + (12.0 * vs).round() + h1 / 2.0).round();
        let step2 = (h1 / 2.0 + (10.0 * vs).round() + h2 / 2.0).round();
        let max_half = room / 2.0 - 8.0;
        if max_half > 0.0 && step1 + h1 / 2.0 > max_half {
            step1 = (h0 / 2.0 + h1 / 2.0).max(step1 - (step1 + h1 / 2.0 - max_half));
        }
        let total = vis.len();
        let cur_idx = vis.iter().position(|&n| Some(&self.instances[n].0.path) == self.cur.as_ref()).unwrap_or(0);
        let offsets: &[i32] = match total {
            1 => &[0],
            2 => &[-1, 0],
            3 | 4 => &[-1, 0, 1],
            _ => &[-2, -1, 0, 1, 2],
        };
        let place = |k: i32| -> (f32, f32, f32, f32) {
            match k.abs() {
                0 => (0.0, w0, h0, 1.0),
                1 => (k.signum() as f32 * step1, w1, h1, 0.88),
                2 => (k.signum() as f32 * (step1 + step2), w2, h2, 0.55),
                a => (k.signum() as f32 * (step1 + step2 + step2 * (a - 2) as f32), (w2 * 0.82).round(), (h2 * 0.82).round(), 0.0),
            }
        };
        let cy = zone.center().y - 12.0;
        let wanted: Vec<(i32, usize)> = offsets.iter().map(|&k| (k, vis[(cur_idx as i32 + k).rem_euclid(total as i32) as usize])).collect();
        // how far everything moves: the new middle card tells, if it was already in sight
        let shift = self.cards.get(&self.instances[vis[cur_idx]].0.path).map_or(0, |a| a.k);
        let keep: std::collections::HashSet<String> = wanted.iter().map(|(_, n)| self.instances[*n].0.path.clone()).collect();
        // leaving cards slide on from where everything moves, fading
        for (path, a) in self.cards.iter_mut() {
            if !keep.contains(path) {
                let k = a.k - shift;
                let (y, w, h, _) = place(k);
                let tau = 0.16;
                ease(&mut a.y, y, dt, tau);
                ease(&mut a.w, w, dt, tau);
                ease(&mut a.h, h, dt, tau);
                ease(&mut a.o, 0.0, dt, 0.12);
                a.k = k;
            }
        }
        self.cards.retain(|path, a| keep.contains(path) || a.o > 0.01);
        for &(k, n) in &wanted {
            let path = self.instances[n].0.path.clone();
            let (y, w, h, o) = place(k);
            let a = self.cards.entry(path).or_insert_with(|| {
                let (y0, w0, h0, _) = place(k + shift);
                CardAnim { y: y0, w: w0, h: h0, o: 0.0, hover: 0.0, k }
            });
            a.k = k;
            let tau = if self.reduced_motion { 0.0001 } else { 0.16 };
            let mut moving = ease(&mut a.y, y, dt, tau);
            moving |= ease(&mut a.w, w, dt, tau);
            moving |= ease(&mut a.h, h, dt, tau);
            moving |= ease(&mut a.o, o, dt, 0.13);
            if moving {
                ui.ctx().request_repaint();
            }
        }
        // far cards first, the middle one on top
        let mut order: Vec<(String, CardAnim)> = self.cards.iter().map(|(k, a)| (k.clone(), *a)).collect();
        order.sort_by_key(|(_, a)| -a.k.abs());
        let mut clicked = None;
        let mut fav = None;
        for (path, a) in order {
            if a.o < 0.01 {
                continue;
            }
            let Some(n) = self.instances.iter().position(|(i, ..)| i.path == path) else { continue };
            let rect = Rect::from_center_size(pos2(zone.center().x, cy + a.y), vec2(a.w, a.h));
            let active = a.k == 0 && keep.contains(&path);
            let resp = ui.interact(rect.intersect(zone), Id::new(("mgr-card", &path)), Sense::click());
            let resp = if active { resp } else { resp.on_hover_cursor(egui::CursorIcon::PointingHand) };
            let hov = resp.hovered() && self.drag.is_none();
            let mut hv = a.hover;
            ease(&mut hv, if hov { 1.0 } else { 0.0 }, dt, 0.1);
            if let Some(c) = self.cards.get_mut(&path) {
                c.hover = hv;
            }
            if resp.clicked() && !active && keep.contains(&path) {
                clicked = Some(path.clone());
            }
            let (inst, index, icon, custom) = self.instances[n].clone();
            let is_fav = self.is_fav(&inst.path);
            // the star: on the card under the pointer, and always on a favourite
            let star_r = Rect::from_center_size(pos2(rect.right() - 22.0, rect.top() + 22.0), vec2(28.0, 28.0));
            let sresp = ui.interact(star_r, Id::new(("mgr-fav", &path)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if sresp.clicked() {
                fav = Some(inst.path.clone());
            }
            self.paint_card(&p, rect, &inst, index, icon, custom, a.k.abs(), a.o, hv, active, is_fav, sresp.hovered(), art);
        }
        // the ring of the chosen instance stays in the middle
        let ring = Rect::from_center_size(pos2(zone.center().x, cy), vec2(w0, h0));
        // the selected card of Inicio's carousel: blue halo and inner glow, and the TopRosao
        // gradient turning around it every 10 s
        let secs = if self.reduced_motion { 0.0 } else { now.saturating_duration_since(self.epoch).as_secs_f32() };
        selected_frame(&p, ring, 16.0, secs);
        if !self.reduced_motion {
            ui.ctx().request_repaint();
        }
        if let Some(path) = fav {
            self.actions.push(Action::ToggleFavorite(path.clone()));
            let on = !self.is_fav(&path);
            let name = self.inst(&path).map(|i| i.name.clone()).unwrap_or_default();
            if on {
                self.favorites.insert(super::path_key(&path));
            } else {
                self.favorites.remove(&super::path_key(&path));
            }
            self.toast(if on { format!("{name} añadida a favoritas") } else { format!("{name} quitada de favoritas") });
        } else if let Some(path) = clicked {
            self.ring_tick = Some(now);
            self.select(&path);
        }
        let wheel = ui.input(|i| if zone.contains(i.pointer.hover_pos().unwrap_or(Pos2::ZERO)) && !i.modifiers.ctrl { wheel_points(i) } else { 0.0 });
        if wheel != 0.0 && self.drag.is_none() {
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            self.wheel_instances(-wheel, now);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_card(&self, p: &Painter, r: Rect, inst: &crate::minecraft::Instance, index: usize, icon: u32, custom: u32, dist: i32, o: f32, hov: f32, active: bool, fav: bool, star_hot: bool, art: Option<CollectionArt>) {
        let radius = match dist {
            0 => 16.0,
            1 => 14.0,
            _ => 12.0,
        };
        let lift = if active { 0.0 } else { -2.0 * hov };
        let r = r.translate(vec2(0.0, lift));
        let op = o;
        // shadows / glow
        if !active {
            p.rect_filled(r.translate(vec2(0.0, 6.0)).expand(4.0), radius + 4.0, rgba(0, 0, 0, 0.45 * op));
        }
        // the cover and the dark wash under the text in one feathered mesh: two layers with
        // their own antialiasing left a lighter line along the edge
        let cover = art.map(|a| {
            let zoom = 1.0 + 0.05 * hov;
            let uv = a.cover_uv(index, custom);
            (a.id, Rect::from_center_size(uv.center(), uv.size() / zoom))
        });
        paint_card_cover(p, r, radius, cover, op);
        if !active {
            if hov > 0.01 {
                p.rect_filled(r.expand(4.0), radius + 4.0, rgba(168, 85, 247, 0.12 * hov * op));
            }
        }
        // the info row
        let (pad, isz, irad, name_s, meta_s, gap) = match dist {
            0 => (12.0, 44.0, 10.0, 14.5, 11.5, 8.0),
            1 => (10.0, 38.0, 8.5, 13.0, 10.5, 6.5),
            _ => (8.0, 32.0, 7.0, 11.5, 10.0, 5.0),
        };
        let ir = Rect::from_min_size(pos2(r.left() + pad, r.bottom() - pad + 2.0 - isz), vec2(isz, isz));
        p.rect_filled(ir.translate(vec2(0.0, 3.0)), irad, rgba(0, 0, 0, 0.6 * op));
        if let Some(a) = art {
            p.add(egui::epaint::RectShape::filled(ir, irad, Color32::from_white_alpha((op * 255.0) as u8)).with_texture(a.id, a.uv(icon)));
        }
        p.rect_stroke(ir, irad, Stroke::new(1.0, rgba(255, 255, 255, 0.16 * op)), StrokeKind::Outside);
        let tx = ir.right() + 10.0;
        let clip = p.with_clip_rect(Rect::from_min_max(pos2(tx, r.top()), pos2(r.right() - pad, r.bottom())));
        let name = inst.name.to_uppercase();
        clip.text(pos2(tx + 0.5, ir.center().y - 1.0 + 1.0), Align2::LEFT_BOTTOM, &name, outfit_bold(name_s), rgba(0, 0, 0, 0.8 * op));
        clip.text(pos2(tx, ir.center().y - 1.0), Align2::LEFT_BOTTOM, &name, outfit_bold(name_s), rgba(255, 255, 255, op));
        let loader = if inst.loader.is_empty() { "Vanilla" } else { &inst.loader };
        let n = inst.mod_count;
        let java = crate::profile::specs_java(inst);
        let meta_c = rgba(201, 195, 230, op);
        let mut x = tx;
        let y = ir.center().y + 2.0;
        for (k, s) in [if inst.mc_version.is_empty() { "?".to_string() } else { inst.mc_version.clone() }, loader.to_string(), format!("{n} {}", if n == 1 { "mod" } else { "mods" })].into_iter().enumerate() {
            let g = clip.layout_no_wrap(s, outfit_regular(meta_s), meta_c);
            let w = g.size().x;
            clip.galley(pos2(x, y), g, meta_c);
            x += w + gap;
            let _ = k;
        }
        // the java vendor's mark (javaVendorIconHtml) and version
        let mut jx = x;
        if let Some(t) = self.vendor_icon(inst.java_vendor) {
            let vr = Rect::from_min_size(pos2(x, y + 1.5), vec2(12.0, 12.0));
            clip.image(t, vr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::from_white_alpha((op * 255.0) as u8));
            jx = vr.right() + 3.5;
        }
        clip.text(pos2(jx, y), Align2::LEFT_TOP, &java, outfit_regular(meta_s), meta_c);
        // the star
        let show = fav || hov > 0.02 || star_hot;
        if show {
            let sc = if star_hot { 1.12 } else if fav { 1.0 } else { 0.6 + 0.4 * hov };
            let sr = Rect::from_center_size(pos2(r.right() - 22.0, r.top() + 22.0), vec2(28.0, 28.0) * sc);
            let a = if fav { 1.0 } else { hov.max(if star_hot { 1.0 } else { 0.0 }) } * op;
            p.circle_filled(sr.center(), sr.width() / 2.0, rgba(4, 4, 22, if star_hot { 0.88 } else { 0.55 } * a));
            if fav {
                ic::fill(p, ic::STAR_FILLED, sr.center(), 15.0 * sc, alpha(hex(0xfbbf24), a));
            } else {
                ic::draw(p, ic::STAR_FILLED, sr.center(), 15.0 * sc, alpha(hex(0xe6e3f7), a), 2.0);
            }
        }
    }
}

/// Inicio's selected card frame (home.wgsl, `selected`): the blue halo outside, the blue glow
/// inside the edge and the exact WebView2 TopRosao gradient (home/gradient.png) as the border,
/// its direction turning from -139 degrees once every 10 s.
fn selected_frame(p: &Painter, r: Rect, radius: f32, secs: f32) {
    selected_frame_scaled(p, r, radius, secs, 1.0);
}

/// The carousel's selected-instance frame (blue halo, inner glows and the turning TopRosao
/// gradient); `k` scales the widths of the ring and its glows (1 = the carousel's).
fn selected_frame_scaled(p: &Painter, r: Rect, radius: f32, secs: f32, k: f32) {
    static RAMP: std::sync::OnceLock<Vec<Color32>> = std::sync::OnceLock::new();
    let ramp = RAMP.get_or_init(|| {
        image::load_from_memory(include_bytes!("../home/gradient.png"))
            .map(|i| i.to_rgb8().pixels().map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect())
            .unwrap_or_else(|_| vec![hex(0x7c3aed)])
    });
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let inner = r.shrink(radius);
    // points on the outline (centre of the arc, unit normal)
    let mut samples: Vec<(Pos2, Vec2)> = Vec::new();
    let corners = [(inner.right_top(), -90.0f32), (inner.right_bottom(), 0.0), (inner.left_bottom(), 90.0), (inner.left_top(), 180.0)];
    for (i, &(c, a0)) in corners.iter().enumerate() {
        for k in 0..=20 {
            samples.push((c, Vec2::angled((a0 + 90.0 * k as f32 / 20.0).to_radians())));
        }
        let (next, a1) = corners[(i + 1) % 4];
        let n = ((next - c).length() / 6.0).ceil().max(1.0) as usize;
        let u = Vec2::angled(a1.to_radians());
        for k in 1..n {
            samples.push((c.lerp(next, k as f32 / n as f32), u));
        }
    }
    let band = |offs: &[f32], col: &dyn Fn(Pos2, usize) -> Color32| {
        let mut mesh = egui::Mesh::default();
        let m = offs.len() as u32;
        for &(c, u) in &samples {
            let edge = c + u * radius;
            for (j, &o) in offs.iter().enumerate() {
                mesh.colored_vertex(c + u * (radius + o).max(0.0), col(edge, j));
            }
        }
        let n = samples.len() as u32;
        for i in 0..n {
            let (a, b) = (i * m, ((i + 1) % n) * m);
            for j in 0..m - 1 {
                mesh.add_triangle(a + j, b + j, a + j + 1);
                mesh.add_triangle(a + j + 1, b + j, b + j + 1);
            }
        }
        p.add(Shape::mesh(mesh));
    };
    // halo: exp(-(d + 1) * 0.30) * 0.52 of rgb(0, 36, 204)
    let halo: Vec<f32> = (0..9).map(|i| (-1.0 + i as f32 * 2.0) * k).collect();
    band(&halo, &|_, j| alpha(hex(0x0024cc), 0.52 * (-(halo[j] / k + 1.0).max(0.0) * 0.30).exp() * if j == halo.len() - 1 { 0.0 } else { 1.0 }));
    // inner glows: rgb(3, 74, 214) over 10 px at 0.76, rgb(71, 133, 255) over 2.6 px at 0.9
    let deep = [-10.0 * k, -6.0 * k, -3.0 * k, -0.6 * k];
    band(&deep, &|_, j| alpha(hex(0x034ad6), 0.76 * [0.0, 0.16, 0.5, 0.97][j]));
    let near = [-2.6 * k, -1.3 * k, -0.4 * k];
    band(&near, &|_, j| alpha(hex(0x4785ff), 0.9 * [0.0, 0.5, 0.95][j]));
    // the gradient border: 1 - smoothstep(0.9, 3.4, |d|)
    let ang = (-139.0f32 + 36.0 * (secs % 10.0)).to_radians();
    let (sin, cos) = ang.sin_cos();
    let c = r.center();
    let w = r.width().max(1.0);
    let ring = [-3.4 * k, -2.1 * k, -0.9 * k, 0.9 * k, 2.1 * k, 3.4 * k];
    let fall = [0.0, 0.5, 1.0, 1.0, 0.5, 0.0];
    band(&ring, &|e, j| {
        let t = (((e.x - c.x) * cos - (e.y - c.y) * sin) / w + 0.5).clamp(0.0, 1.0);
        let col = ramp[(t * (ramp.len() - 1) as f32).round() as usize];
        alpha(col, 0.98 * fall[j])
    });
}
fn empty_msg(p: &Painter, r: Rect, title: &str, text: &str) {
    p.text(pos2(r.center().x, r.center().y - 10.0), Align2::CENTER_CENTER, title, outfit_semibold(15.0), hex(0xece8ff));
    if !text.is_empty() {
        let g = p.layout(text.to_string(), outfit_regular(13.0), hex(0xa49ccb), 340f32.min(r.width() - 40.0));
        p.galley(pos2(r.center().x - g.size().x / 2.0, r.center().y + 4.0), g, hex(0xa49ccb));
    }
}

impl Gestor {
    /// Dragging a window by its header (or the whole minimised square).
    fn drag_window(&mut self, ui: &Ui, resp: &egui::Response, what: DragWhat, minimized: bool) {
        if resp.drag_started() {
            let place = if what == DragWhat::MoveInst { self.inst_place } else { self.panel_place };
            self.drag = Some(Drag { what, start: resp.interact_pointer_pos().unwrap_or_default(), place, size: Vec2::ZERO, moved: false, filters_w: self.filters_w });
        }
        if let Some(d) = self.drag.as_mut().filter(|d| d.what == what)
            && let Some(p) = ui.input(|i| i.pointer.interact_pos())
        {
            let delta = p - d.start;
            if delta.length() > 3.0 {
                d.moved = true;
            }
            let place = d.place + delta;
            if what == DragWhat::MoveInst {
                self.inst_place = place;
            } else {
                self.panel_place = place;
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
            self.save_prefs();
        }
        if resp.double_clicked() && !minimized {
            // double click on the header puts the window back in its place
            if what == DragWhat::MoveInst {
                self.inst_place = Vec2::ZERO;
            } else {
                self.panel_place = Vec2::ZERO;
            }
            self.save_prefs();
        }
        if minimized && resp.clicked() {
            if what == DragWhat::MoveInst {
                self.inst_min = false;
            } else {
                self.panel_min = false;
            }
            self.save_prefs();
        }
    }

    /// The windows are resized by dragging their edges and corners (setupPanelResize).
    fn resize_handles(&mut self, ui: &mut Ui, r: Rect, inst: bool) {
        for (n, (code, dir)) in RESIZE_DIRS.iter().enumerate() {
            let hr = match code {
                b'n' => Rect::from_min_max(pos2(r.left() + 14.0, r.top()), pos2(r.right() - 14.0, r.top() + 6.0)),
                b's' => Rect::from_min_max(pos2(r.left() + 14.0, r.bottom() - 6.0), pos2(r.right() - 14.0, r.bottom())),
                b'e' => Rect::from_min_max(pos2(r.right() - 6.0, r.top() + 14.0), pos2(r.right(), r.bottom() - 14.0)),
                b'w' => Rect::from_min_max(pos2(r.left(), r.top() + 14.0), pos2(r.left() + 6.0, r.bottom() - 14.0)),
                _ => Rect::from_center_size(pos2(if dir.x > 0.0 { r.right() - 7.0 } else { r.left() + 7.0 }, if dir.y > 0.0 { r.bottom() - 7.0 } else { r.top() + 7.0 }), vec2(14.0, 14.0)),
            };
            let cursor = match code {
                b'n' | b's' => egui::CursorIcon::ResizeVertical,
                b'e' | b'w' => egui::CursorIcon::ResizeHorizontal,
                b'1' | b'4' => egui::CursorIcon::ResizeNeSw,
                _ => egui::CursorIcon::ResizeNwSe,
            };
            let what = if inst { DragWhat::ResizeInst(n as u8) } else { DragWhat::ResizePanel(n as u8) };
            let resp = ui.interact(hr, Id::new(("mgr-resize", inst, n)), Sense::drag()).on_hover_cursor(cursor);
            if resp.drag_started() {
                let place = if inst { self.inst_place } else { self.panel_place };
                let base = if inst { r.size() } else { vec2(r.width() - self.panel_extra(), r.height()) };
                self.drag = Some(Drag { what, start: resp.interact_pointer_pos().unwrap_or_default(), place, size: base, moved: false, filters_w: self.filters_w_now() });
                self.menu = None;
            }
            if let Some(d) = self.drag.filter(|d| d.what == what)
                && let Some(p) = ui.input(|i| i.pointer.interact_pos())
            {
                let m = p - d.start;
                let (min_w, min_h) = if inst { (250.0, 260.0) } else { (300.0, 220.0) };
                let mut size = d.size;
                let mut place = d.place;
                if dir.x > 0.0 {
                    if !inst && self.has_filters() {
                        // the outer edge resizes the filters column only
                        self.filters_w = (d.filters_w + m.x).clamp(140.0, 600.0);
                    } else {
                        size.x = (d.size.x + m.x).max(min_w);
                    }
                }
                if dir.x < 0.0 {
                    size.x = (d.size.x - m.x).max(min_w);
                    place.x += d.size.x - size.x;
                }
                if dir.y > 0.0 {
                    size.y = (d.size.y + m.y).max(min_h);
                }
                if dir.y < 0.0 {
                    size.y = (d.size.y - m.y).max(min_h);
                    place.y += d.size.y - size.y;
                }
                if inst {
                    self.inst_size = size;
                    self.inst_place = place;
                } else {
                    self.panel_size = size;
                    self.panel_place = place;
                }
            }
        }
    }

    pub(crate) fn has_filters(&self) -> bool {
        self.mode == Mode::Download && self.tab.kind().is_some() && self.detail.is_none() && self.cfg.is_none()
    }

    fn filters_w_now(&self) -> f32 {
        if self.filters_w > 0.0 { self.filters_w } else { 196.0 }
    }

    /// What the filters column adds to the panel's width while Descargar shows.
    fn panel_extra(&self) -> f32 {
        if self.has_filters() { self.filters_w_now() * if self.filters_w > 0.0 { 1.0 } else { self.flt_zoom } } else { 0.0 }
    }

    fn panel_rect(&self, area: Rect, right_w: f32) -> Rect {
        // .mgr-panel: right 200px inside its column
        let w = if self.panel_size.x > 0.0 { self.panel_size.x } else { right_w };
        let h = if self.panel_size.y > 0.0 { self.panel_size.y.min(area.height()) } else { area.height() };
        let extra = self.panel_extra();
        let left = area.right() - right_w - 200.0;
        Rect::from_min_size(pos2(left, area.top()), vec2(w + extra, h)).translate(self.panel_place)
    }

    fn paint_toast(&mut self, ui: &mut Ui, screen: Rect, dock: f32, now: Instant) {
        let Some((msg, at)) = &self.toast else { return };
        let e = now.saturating_duration_since(*at).as_secs_f32();
        let k = if self.reduced_motion { 1.0 } else { (e / 0.28).min(1.0) };
        let ease = 1.0 - (1.0 - k).powi(3);
        let p = ui.painter();
        let g = p.layout(msg.clone(), outfit_regular(13.5), hex(0xf4f0ff), (screen.width() * 0.8).min(560.0) - 36.0);
        let size = g.size() + vec2(36.0, 22.0);
        let bottom = screen.bottom() - dock.max(150.0) - 228.0 + 172.0;
        let r = Rect::from_center_size(pos2(screen.center().x, bottom - size.y / 2.0 + 16.0 * (1.0 - ease)), size);
        let a = ease;
        p.rect_filled(r.expand(8.0), 18.0, rgba(124, 92, 255, 0.12 * a));
        p.rect_filled(r.translate(vec2(0.0, 12.0)).expand(6.0), 16.0, rgba(0, 0, 0, 0.3 * a));
        crate::comparador::paint_v_gradient_corners(p, r, 12.0, 12.0, 12.0, 12.0, rgba(22, 18, 58, 0.98 * a), rgba(12, 10, 36, 0.98 * a));
        p.rect_stroke(r, 12.0, Stroke::new(1.0, rgba(167, 139, 250, 0.5 * a)), StrokeKind::Inside);
        p.galley(r.min + vec2(18.0, 11.0), g, alpha(hex(0xf4f0ff), a));
        if k < 1.0 {
            ui.ctx().request_repaint();
        }
    }
}

/// A small text button (.mgr-ghost-btn / .mgr-primary-btn); returns whether it was clicked.
fn button(ui: &mut Ui, r: Rect, id: impl std::hash::Hash, icon: Option<&'static str>, label: &str, primary: bool) -> bool {
    let resp = ui.interact(r, Id::new(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let hot = resp.hovered();
    let r2 = if resp.is_pointer_button_down_on() { r.shrink(r.width() * 0.01) } else { r };
    if primary {
        let (a, b) = if hot { (hex(0x7c3ae8), hex(0x5626d6)) } else { (hex(0x6d28d9), hex(0x3b1aa8)) };
        crate::comparador::paint_v_gradient_corners(p, r2, 10.0, 10.0, 10.0, 10.0, a, b);
        p.rect_stroke(r2, 10.0, Stroke::new(1.0, rgba(196, 181, 253, 0.45)), StrokeKind::Inside);
    } else {
        p.rect(r2, 10.0, if hot { rgba(124, 92, 255, 0.18) } else { rgba(8, 6, 30, 0.6) }, Stroke::new(1.0, rgba(167, 139, 250, if hot { 0.55 } else { 0.3 })), StrokeKind::Inside);
    }
    let fg = if primary { Color32::WHITE } else { hex(0xe6e0ff) };
    let f = outfit_semibold(if r.height() < 32.0 { 12.0 } else { 13.0 });
    let g = p.layout_no_wrap(label.to_string(), f, fg);
    let iw = if icon.is_some() { 22.0 } else { 0.0 };
    let x0 = r2.center().x - (g.size().x + iw) / 2.0;
    if let Some(i) = icon {
        ic::draw(p, i, pos2(x0 + 8.0, r2.center().y), 16.0, fg, 1.9);
    }
    p.galley(pos2(x0 + iw, r2.center().y - g.size().y / 2.0), g, fg);
    resp.clicked()
}

fn button_width(ui: &Ui, label: &str, icon: bool) -> f32 {
    let g = ui.painter().layout_no_wrap(label.to_string(), outfit_semibold(13.0), Color32::WHITE);
    g.size().x + if icon { 22.0 } else { 0.0 } + 28.0
}

impl Gestor {
    fn paint_panel(&mut self, ui: &mut Ui, area: Rect, right_w: f32, art: Option<CollectionArt>, dt: f32, now: Instant) {
        let r = self.panel_rect(area, right_w);
        self.panel_left = r.left();
        self.zoom_zones.panel = r;
        let Some(inst) = self.sel_inst().cloned() else {
            let p = ui.painter();
            window_frame(p, r, false);
            self.hit.push(r);
            empty_msg(p, r, "Sin instancias", "Crea una instancia para empezar.");
            return;
        };
        let count = self.panel_count(&inst);
        if self.panel_min {
            let mr = Rect::from_min_size(r.min, vec2(52.0, 52.0));
            self.hit.push(mr);
            let resp = minimized(ui, mr, "mgr-min-panel", self.tab.icon(), &count);
            self.drag_window(ui, &resp, DragWhat::MovePanel, true);
            return;
        }
        self.hit.push(r);
        let p = ui.painter().clone();
        let editor = self.cfg.is_some() && self.tab == Tab::Config;
        if !editor {
            window_frame(&p, r, false);
        }
        self.resize_handles(ui, r, false);
        let accent = tab_color(self.tab);
        if !editor {
            // head: icon, title and count, Instalados / Descargar, minimise
            let head = Rect::from_min_size(pos2(r.left() + 12.0, r.top() + 10.0), vec2(r.width() - 22.0, 32.0));
            let grip = ui.interact(head, Id::new("mgr-panel-head"), Sense::click_and_drag());
            self.drag_window(ui, &grip, DragWhat::MovePanel, false);
            let pi = Rect::from_center_size(pos2(head.left() + 12.0, head.center().y), vec2(24.0, 24.0));
            let pc = match self.tab {
                Tab::Packs => hex(0xc084fc),
                Tab::Shaders => hex(0xf472b6),
                Tab::Mods => hex(0x38bdf8),
                Tab::Config => hex(0x60a5fa),
                Tab::Base => hex(0x34d399),
            };
            p.rect_filled(pi, 7.0, alpha(pc, 0.14));
            ic::draw(&p, self.tab.icon(), pi.center(), 15.0, pc, 1.9);
            let title = p.layout_no_wrap(self.tab.title().into(), outfit_bold(20.0), Color32::WHITE);
            let tw = title.size().x;
            p.galley(pos2(pi.right() + 8.0, head.center().y - title.size().y / 2.0), title, Color32::WHITE);
            if !count.is_empty() {
                p.text(pos2(pi.right() + 12.0 + tw, head.center().y + 1.0), Align2::LEFT_CENTER, &count, outfit_semibold(15.0), hex(0xa39dc4));
            }
            if !matches!(self.tab, Tab::Config | Tab::Base) {
                let mut x = head.right() + 4.0;
                for (mode, label) in [(Mode::Download, "Descargar"), (Mode::Installed, "Instalados")] {
                    let g = p.layout_no_wrap(label.into(), outfit_bold(20.0), Color32::WHITE);
                    let br = Rect::from_min_max(pos2(x - g.size().x - 20.0, head.top()), pos2(x, head.bottom()));
                    x = br.left() - 2.0;
                    let resp = ui.interact(br, Id::new(("mgr-mode", label)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let on = self.mode == mode;
                    if on {
                        p.rect_filled(br, 8.0, alpha(accent, 0.13));
                    }
                    let col = if on { accent } else if resp.hovered() { Color32::WHITE } else { hex(0x8f8bb8) };
                    p.galley(pos2(br.center().x - g.size().x / 2.0, br.center().y - g.size().y / 2.0), g, col);
                    if resp.clicked() {
                        self.set_mode(mode);
                    }
                }
            }
            let mut top = head.bottom() + 9.0;
            if self.tab != Tab::Base {
                // the search of the layer
                let sr = Rect::from_min_size(pos2(r.left() + 12.0, top + 8.0), vec2(r.width() - 24.0 - self.panel_extra(), 32.0));
                let dl = self.mode == Mode::Download;
                let src = if self.curseforge { "CurseForge" } else { "Modrinth" };
                let hint = if dl {
                    format!("Buscar {} en {src}...", self.tab.noun())
                } else if self.tab == Tab::Config {
                    "Buscar un archivo o un mod...".into()
                } else {
                    format!("Buscar {}...", self.tab.noun())
                };
                let mut q = if dl { self.dq.clone() } else { self.mq.clone() };
                if search_box(ui, sr, "mgr-q", &mut q, &hint, false).changed() {
                    if dl {
                        self.set_dq(q);
                    } else {
                        self.mq = q;
                        self.scroll_reset += 1;
                    }
                }
                top = sr.bottom();
            }
            let body = Rect::from_min_max(pos2(r.left(), top + 10.0), pos2(r.right(), r.bottom() - 1.0));
            match (self.tab, self.mode) {
                (Tab::Base, _) => self.paint_base(ui, body, &inst),
                (Tab::Config, _) => self.paint_cfg_list(ui, body, &inst, now),
                (_, Mode::Download) => self.paint_download(ui, body, &inst, dt, now),
                (Tab::Mods, _) => self.paint_mods(ui, body, &inst, now),
                _ => self.paint_packs(ui, body, &inst, now),
            }
        }
        if editor {
            self.paint_cfg_editor(ui, r, &inst, now);
        }
        if self.detail.is_some() {
            self.paint_detail(ui, r, now);
        }
        let _ = art;
    }

    fn panel_count(&self, i: &crate::minecraft::Instance) -> String {
        let c = self.contents.get(&i.path);
        match self.tab {
            Tab::Packs => c.and_then(|c| c.packs.as_ref()).map(|p| p.resourcepacks.len().to_string()),
            Tab::Shaders => c.and_then(|c| c.packs.as_ref()).map(|p| p.shaders.len().to_string()),
            Tab::Mods => c.and_then(|c| c.mods.as_ref()).map(|m| m.len().to_string()),
            Tab::Config => c.and_then(|c| c.cfg_files.as_ref()).map(|f| f.len().to_string()),
            Tab::Base => None,
        }
        .unwrap_or_default()
    }
}

/// "Leyendo la instancia..." with three hopping squares (.mgr-loader).
fn loading(ui: &Ui, r: Rect, text: &str, now: Instant, epoch: Instant) {
    let p = ui.painter();
    let t = now.saturating_duration_since(epoch).as_secs_f32();
    let c = pos2(r.center().x, r.top() + (r.height() * 0.4).min(140.0));
    for (k, col) in [hex(0x60a5fa), hex(0xa78bfa), hex(0xe879f9)].into_iter().enumerate() {
        let ph = ((t - k as f32 * 0.15) / 0.9).rem_euclid(1.0);
        let hop = if ph < 0.4 { (ph / 0.4 * std::f32::consts::FRAC_PI_2).sin() } else { ((1.0 - ph) / 0.6 * std::f32::consts::FRAC_PI_2).sin() };
        let a = 0.6 + 0.4 * hop;
        p.rect_filled(Rect::from_center_size(pos2(c.x + (k as f32 - 1.0) * 14.0, c.y - 8.0 * hop), vec2(8.0, 8.0)), 0.0, alpha(col, a));
    }
    p.text(pos2(c.x, c.y + 20.0), Align2::CENTER_CENTER, text, outfit_semibold(15.0), hex(0xece8ff));
    ui.ctx().request_repaint_after(Duration::from_millis(33));
}

/// A scrolling list without a visible scrollbar (.mgr-noscrollbar); the wheel sets a target and
/// the position eases towards it (the launcher's smooth wheel). `reset`: back to the top.
fn scroll<R>(ui: &mut Ui, r: Rect, id: impl std::hash::Hash, reset: u64, zoom: f32, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    if !r.is_positive() {
        return None;
    }
    let sid = Id::new(("mgr-scroll", id));
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(sid).max_rect(r));
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    let ctx = child.ctx().clone();
    // the same id the ScrollArea below derives from `.id_salt(sid)`, or its offset is never driven
    let key = sid.with("smooth");
    // target, reset, the last maximum, the exact (unrounded) position, the time of the last frame
    let (mut target, last_reset, last_max, mut pos, last_t): (f32, u64, f32, f32, f64) = ctx.data(|d| d.get_temp(key)).unwrap_or((0.0, reset, f32::INFINITY, 0.0, 0.0));
    let mut state = egui::scroll_area::State::load(&ctx, child.make_persistent_id(Id::new(sid))).unwrap_or_default();
    if last_reset != reset {
        target = 0.0;
        pos = 0.0;
    } else if (state.offset.y - pos).abs() > 1.0 {
        // moved by egui itself (scroll_to_rect, a drag): follow it
        pos = state.offset.y;
        target = pos;
    }
    // the raw wheel, as the Wallpapers window: one notch = 80 px, then the position eases to it
    let hovered = child.input(|i| i.pointer.hover_pos()).is_some_and(|p| r.contains(p) && child.clip_rect().contains(p));
    if hovered {
        let wheel = child.input_mut(|i| {
            i.smooth_scroll_delta = Vec2::ZERO;
            if i.modifiers.ctrl {
                return 0.0;
            }
            i.events
                .iter()
                .map(|e| match e {
                    egui::Event::MouseWheel { unit, delta, .. } => match unit {
                        egui::MouseWheelUnit::Point => delta.y,
                        egui::MouseWheelUnit::Line => delta.y * 80.0,
                        egui::MouseWheelUnit::Page => delta.y * 400.0,
                    },
                    _ => 0.0,
                })
                .sum::<f32>()
        });
        if wheel != 0.0 {
            // never past the ends, so pushing at the bottom does not bounce
            target = (target - wheel).clamp(0.0, last_max);
        }
    }
    target = target.clamp(0.0, last_max);
    // the time really elapsed since the last frame of this list (the Wallpapers easing)
    let now_t = child.input(|i| i.time);
    let dt = if last_t > 0.0 { (now_t - last_t) as f32 } else { 0.0 }.clamp(0.0, 0.05);
    let diff = target - pos;
    if diff.abs() > 0.25 {
        pos += diff * (1.0 - (-dt * 16.0).exp());
        ctx.request_repaint();
    } else {
        pos = target;
    }
    // whole pixels: text and boxes step together instead of shimmering against each other
    let ppp = ctx.pixels_per_point();
    state.offset.y = (pos * ppp).round() / ppp;
    state.store(&ctx, child.make_persistent_id(Id::new(sid)));    let mut out = None;
    let res = egui::ScrollArea::vertical()
        .id_salt(sid)
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let _ = zoom;
            out = Some(add(ui));
        });
    let max = (res.content_size.y - res.inner_rect.height()).max(0.0);
    target = target.min(max);
    pos = pos.min(max);
    ctx.data_mut(|d| d.insert_temp(key, (target, reset, max, pos, now_t)));
    out
}

/// One row of a list: the area to draw it and whether the pointer is on it.
struct Row {
    rect: Rect,
    resp: egui::Response,
}

fn row(ui: &mut Ui, h: f32, id: impl std::hash::Hash) -> Row {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let resp = ui.interact(rect, Id::new(id), Sense::click());
    Row { rect, resp }
}

/// The switch of a row: on, a dark blue pill with a light blue knob on the right; off, a dark
/// pill with a grey outline and a lilac knob on the left.
fn switch(ui: &mut Ui, r: Rect, id: impl std::hash::Hash, on: bool, busy: bool, accent: Color32, dt: f32) -> bool {
    let id = Id::new(id);
    let resp = ui.interact(r, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let t = ui.ctx().animate_bool_with_time(id.with("k"), on, 0.2);
    let _ = (dt, accent);
    let a = if busy { 0.55 } else { 1.0 };
    let rad = r.height() / 2.0;
    // off: the outline (#52566e) around the section's own dark; on: a filled #113258 pill
    p.rect_filled(r, rad, alpha(hex(0x113258), t * a));
    if t < 1.0 {
        p.rect_stroke(r.shrink(0.5), rad - 0.5, Stroke::new(1.0, alpha(hex(0x52566e), (1.0 - t) * a)), StrokeKind::Middle);
    }
    let knob = mix(hex(0xb9b3d6), hex(0x6acdfa), t);
    let kr = rad * 0.55;
    let x = mix_f(r.left() + rad, r.right() - rad, t);
    p.circle_filled(pos2(x, r.center().y), kr, alpha(knob, a));
    resp.clicked() && !busy
}

fn mix_f(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
/// The mod's icon (24 px, radius 6), or its initials while it loads.
fn mod_icon(p: &Painter, r: Rect, tex: Option<(egui::TextureId, Rect)>, name: &str, off: bool, pixel: bool) {
    let rad = r.width() / 4.0;
    if let Some((t, uv)) = tex {
        let poly = rounded_rect_pts(r, rad, rad, rad, rad);
        let tint = if off { Color32::from_gray(150) } else { Color32::WHITE };
        paint_textured_poly(p, t, r, uv, &poly, tint);
        let _ = pixel;
        if off {
            p.rect_filled(r, rad, rgba(20, 18, 40, 0.45));
        }
    } else {
        p.rect_filled(r, rad, rgba(255, 255, 255, 0.07));
        p.text(r.center(), Align2::CENTER_CENTER, initials(name), outfit_bold(r.width() * 0.42), hex(0xa39dc4));
    }
}

/// A menu item of a row's pop-up (.mgr-pop > button).
fn pop_item(ui: &mut Ui, r: Rect, id: impl std::hash::Hash, icon: Option<&'static str>, label: &str, color: Color32, on: bool, enabled: bool) -> bool {
    let resp = ui.interact(r, Id::new(id), if enabled { Sense::click() } else { Sense::hover() });
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let p = ui.painter();
    if on {
        p.rect_filled(r, 9.0, rgba(109, 40, 217, 0.32));
    } else if resp.hovered() && enabled {
        p.rect_filled(r, 9.0, rgba(124, 92, 255, 0.2));
    }
    let fg = if resp.hovered() && color == hex(0xe6e0ff) { Color32::WHITE } else { color };
    let mut x = r.left() + 10.0;
    if let Some(i) = icon {
        ic::draw(p, i, pos2(x + 8.0, r.center().y), 16.0, fg, 1.9);
        x += 26.0;
    }
    p.with_clip_rect(r).text(pos2(x, r.center().y), Align2::LEFT_CENTER, label, outfit_regular(13.0), fg);
    resp.clicked() && enabled
}

/// A pop-up to show after the list (menus float over the rows below them).
pub(crate) struct Pop {
    pub anchor: Rect,
    pub clip: Rect,
    pub kind: PopKind,
}

#[derive(Clone)]
pub(crate) enum PopKind {
    Mod(ModInfo),
    Ver { key: String, sha: String, kind: net::Kind },
    Pack(data::PackFile),
    Cfg(String),
    Transfer { copy: bool, folder: &'static str, key: String },
}

fn shown_version(v: &str) -> String {
    if v.is_empty() || v.contains("${") { "?".to_string() } else { v.to_string() }
}

impl Gestor {
    fn mod_row(&mut self, ui: &mut Ui, m: &ModInfo, flat: bool, accent: Color32, pops: &mut Vec<Pop>, clip: Rect) {
        let z = self.list_zoom;
        let rw = row(ui, 36.0 * z, ("mgr-mod", &m.filepath));
        let r = rw.rect;
        let p = ui.painter().clone();
        let menu_mine = matches!(&self.menu, Some(Menu::Mod(k)) | Some(Menu::Ver(k)) if *k == m.filepath)
            || matches!(&self.menu, Some(Menu::Transfer { key, .. }) if *key == m.filepath);
        let hot = (ui.rect_contains_pointer(r) && self.drag.is_none()) || menu_mine;
        if hot {
            p.rect_filled(r, 8.0, rgba(255, 255, 255, 0.05));
        }
        let on = !m.is_disabled;
        let busy = self.busy.contains(&m.filepath);
        let isz = 24.0 * z;
        let ir = Rect::from_min_size(pos2(r.left() + 4.0, r.center().y - isz / 2.0), vec2(isz, isz));
        let key = crate::comparador::icons::mod_icon_key(m);
        let tex = self.mod_icons.get_readonly(&key);
        if tex.is_none() && ui.is_rect_visible(ir) {
            self.request_visible_icon(m);
        }
        mod_icon(&p, ir, tex, &m.display_name, !on, false);
        let sw = Rect::from_min_size(pos2(r.right() - 32.0 * z, r.center().y - 8.0 * z), vec2(30.0 * z, 16.0 * z));
        if switch(ui, sw, ("mgr-sw", &m.filepath), on, busy, accent, 0.0) {
            self.toggle_mod(m);
        }
        // version, category and menu: only under the pointer (or with its menu open)
        let mut right = sw.left() - 9.0;
        let upd = self.sel_inst().and_then(|i| self.updates.get(&i.path)).and_then(|u| u.get(&m.sha1)).is_some();
        if hot {
            let dots = Rect::from_center_size(pos2(right - 12.0 * z, r.center().y), vec2(24.0 * z, 26.0 * z));
            let dr = ui.interact(dots, Id::new(("mgr-dots", &m.filepath)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if dr.hovered() {
                p.rect_filled(dots, 8.0, rgba(124, 92, 255, 0.16));
            }
            ic::draw(&p, ic::DOTS, dots.center(), 16.0 * z, if dr.hovered() { Color32::WHITE } else { hex(0xb9b3d6) }, 3.2);
            if dr.clicked() {
                self.confirm = None;
                self.menu = if matches!(&self.menu, Some(Menu::Mod(k)) if *k == m.filepath) { None } else { Some(Menu::Mod(m.filepath.clone())) };
            }
            right = dots.left() - 4.0;
            let g = p.layout_no_wrap(shown_version(&m.version), chakra_semi(11.0 * z), hex(0xcfc9e8));
            let vw = (g.size().x + 26.0).min(130.0 * z);
            let vr = Rect::from_min_size(pos2(right - vw, r.center().y - 11.0 * z), vec2(vw, 22.0 * z));
            let vresp = ui.interact(vr, Id::new(("mgr-ver", &m.filepath)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect(vr, 6.0, rgba(4, 4, 20, 0.5), Stroke::new(1.0, if vresp.hovered() { accent } else { rgba(255, 255, 255, 0.12) }), StrokeKind::Inside);
            p.with_clip_rect(vr.shrink2(vec2(6.0, 0.0)))
                .galley(pos2(vr.left() + 7.0, vr.center().y - g.size().y / 2.0), g, if vresp.hovered() { Color32::WHITE } else { hex(0xcfc9e8) });
            ic::draw(&p, ic::CHEV_DOWN, pos2(vr.right() - 10.0, vr.center().y), 13.0 * z, hex(0xcfc9e8), 1.9);
            if vresp.clicked() {
                self.confirm = None;
                if matches!(&self.menu, Some(Menu::Ver(k)) if *k == m.filepath) {
                    self.menu = None;
                } else {
                    self.menu = Some(Menu::Ver(m.filepath.clone()));
                    self.want_versions(&m.sha1, net::Kind::Mods);
                }
            }
            right = vr.left() - 4.0;
            if flat {
                let cat = if m.category.is_empty() { "Otros" } else { &m.category };
                let g = p.layout_no_wrap(cat.to_string(), outfit_regular(11.0 * z), hex(0x8f8bb8));
                let cw = g.size().x.min(110.0);
                p.with_clip_rect(Rect::from_min_max(pos2(right - cw, r.top()), pos2(right, r.bottom())))
                    .galley(pos2(right - cw, r.center().y - g.size().y / 2.0), g, hex(0x8f8bb8));
                right -= cw + 4.0;
            }
        }
        let tx = ir.right() + 9.0;
        let name_col = if on { hex(0xe9e5f8) } else { hex(0x7f7aa3) };
        let g = p.layout_no_wrap(m.display_name.clone(), outfit_medium(13.0 * z), name_col);
        let nw = g.size().x.min(right - tx - if upd { 12.0 } else { 0.0 }).max(0.0);
        p.with_clip_rect(Rect::from_min_max(pos2(tx, r.top()), pos2(tx + nw, r.bottom()))).galley(pos2(tx, r.center().y - g.size().y / 2.0), g, name_col);
        if upd {
            p.circle_filled(pos2(tx + nw + 8.0, r.center().y), 3.0, hex(0xfbbf24));
        }
        if rw.resp.clicked() && !menu_mine && self.menu.is_none() {
            self.open_detail(m.clone(), None, None);
        }
        match &self.menu {
            Some(Menu::Mod(k)) if *k == m.filepath => pops.push(Pop { anchor: r, clip, kind: PopKind::Mod(m.clone()) }),
            Some(Menu::Ver(k)) if *k == m.filepath => pops.push(Pop { anchor: r, clip, kind: PopKind::Ver { key: k.clone(), sha: m.sha1.clone(), kind: net::Kind::Mods } }),
            Some(Menu::Transfer { copy, folder, key }) if *key == m.filepath => {
                pops.push(Pop { anchor: r, clip, kind: PopKind::Transfer { copy: *copy, folder, key: key.clone() } });
            }
            _ => {}
        }
    }

    fn paint_mods(&mut self, ui: &mut Ui, body: Rect, inst: &crate::minecraft::Instance, now: Instant) {
        let Some(mods) = self.mods_of(&inst.path).cloned() else {
            loading(ui, body, "Leyendo la instancia...", now, self.shown_at);
            return;
        };
        if mods.is_empty() {
            let vanilla = inst.loader.is_empty() || inst.loader.eq_ignore_ascii_case("vanilla");
            let text = if vanilla { "Es una instancia vanilla." } else { "Descárgalos desde la pestaña Descargar o copia archivos .jar a su carpeta de mods." };
            self.empty_with(ui, body, "Esta instancia no tiene mods", text, Some("Descargar mods"), Some("mods"));
            return;
        }
        let accent = tab_color(Tab::Mods);
        let mq = self.mq.trim().to_lowercase();
        let flat = !mq.is_empty();
        let reset = self.scroll_reset;
        let mut pops = Vec::new();
        let list = Rect::from_min_max(pos2(body.left() + 12.0, body.top() + 2.0), pos2(body.right() - 12.0, body.bottom() - 4.0));
        let unfold_all = mods.len() <= 15;
        let path = inst.path.clone();
        scroll(ui, list, ("mods", &path, flat), reset, self.list_zoom, |ui| {
            if flat {
                // a search: the matching mods as one flat list
                let mut found: Vec<&ModInfo> = mods.iter().filter(|m| [&m.display_name, &m.description, &m.filename].iter().any(|v| v.to_lowercase().contains(&mq))).collect();
                found.sort_by_key(|m| m.display_name.to_lowercase());
                if found.is_empty() {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::hover());
                    if self.empty_in(ui, rect, "Ningún mod coincide", "Prueba con otra búsqueda.") {
                        self.mq.clear();
                    }
                }
                for m in found {
                    self.mod_row(ui, m, true, accent, &mut pops, list);
                }
                ui.add_space(14.0);
                return;
            }
            // the mods by category, every category folded (all unfolded when there are few)
            let mut counts: Vec<(String, usize)> = Vec::new();
            for m in &mods {
                let c = if m.category.is_empty() { "Otros".to_string() } else { m.category.clone() };
                if let Some(x) = counts.iter_mut().find(|x| x.0 == c) {
                    x.1 += 1;
                } else {
                    counts.push((c, 1));
                }
            }
            counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let z = self.list_zoom;
            for (k, (cat, n)) in counts.iter().enumerate() {
                let key = format!("{path}|{cat}");
                let open = unfold_all || self.open_cats.contains(&key);
                let hr = row(ui, 36.0 * z, ("mgr-group", &key));
                let hr_resp = hr.resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let p = ui.painter().clone();
                let hot = hr_resp.hovered();
                if hot {
                    p.rect_filled(hr.rect, 8.0, rgba(255, 255, 255, 0.04));
                }
                let chev = pos2(hr.rect.left() + 11.0, hr.rect.center().y);
                let rot = ui.ctx().animate_bool_with_time(Id::new(("mgr-chev", &key)), open, 0.18);
                let a = -std::f32::consts::FRAC_PI_2 * (1.0 - rot);
                ic::draw_xf(&p, ic::CHEV_DOWN, chev, 14.0 * z, if open { accent } else { hex(0x7f7aa3) }, 1.9, |q| {
                    let (x, y) = (q.x - 12.0, q.y - 12.0);
                    pos2(12.0 + x * a.cos() - y * a.sin(), 12.0 + x * a.sin() + y * a.cos())
                });
                p.text(pos2(hr.rect.left() + 26.0, hr.rect.center().y), Align2::LEFT_CENTER, cat, outfit_semibold(13.0 * z), if hot { Color32::WHITE } else { hex(0xd9d4ee) });
                p.text(pos2(hr.rect.right() - 4.0, hr.rect.center().y), Align2::RIGHT_CENTER, n.to_string(), outfit_medium(12.0 * z), hex(0x8f8bb8));
                if hr_resp.clicked() {
                    self.menu = None;
                    if !self.open_cats.remove(&key) {
                        self.open_cats.insert(key.clone());
                    }
                }
                if open {
                    let mut items: Vec<&ModInfo> = mods.iter().filter(|m| (if m.category.is_empty() { "Otros" } else { m.category.as_str() }) == cat).collect();
                    items.sort_by_key(|m| m.display_name.to_lowercase());
                    let inner = Rect::from_min_size(ui.cursor().min + vec2(22.0, 0.0), vec2(ui.available_width() - 22.0, 0.0));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(inner.min, vec2(inner.width(), f32::INFINITY))).layout(egui::Layout::top_down(egui::Align::Min)));
                    child.spacing_mut().item_spacing = Vec2::ZERO;
                    for m in items {
                        self.mod_row(&mut child, m, false, accent, &mut pops, list);
                    }
                    child.add_space(6.0);
                    let h = child.min_rect().height();
                    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                }
            }
            ui.add_space(14.0);
        });
        self.pending_pops.extend(pops);
    }

    /// An empty state with its buttons (Descargar ..., Carpeta).
    fn empty_with(&mut self, ui: &mut Ui, body: Rect, title: &str, text: &str, download: Option<&str>, folder: Option<&str>) {
        let p = ui.painter();
        let c = body.center().y.min(body.top() + 220.0);
        p.text(pos2(body.center().x, c - 30.0), Align2::CENTER_CENTER, title, outfit_semibold(15.0), hex(0xece8ff));
        let g = p.layout(text.to_string(), outfit_regular(13.0), hex(0xa49ccb), 340f32.min(body.width() - 48.0));
        let gh = g.size().y;
        p.galley(pos2(body.center().x - g.size().x / 2.0, c - 16.0), g, hex(0xa49ccb));
        let y = c - 16.0 + gh + 14.0;
        let w1 = download.map_or(0.0, |l| button_width(ui, l, true));
        let w2 = folder.map_or(0.0, |_| button_width(ui, "Carpeta", true));
        let total = w1 + w2 + if download.is_some() && folder.is_some() { 8.0 } else { 0.0 };
        let mut x = body.center().x - total / 2.0;
        if let Some(l) = download {
            if button(ui, Rect::from_min_size(pos2(x, y), vec2(w1, 32.0)), ("mgr-empty-dl", l), Some(ic::DOWNLOAD), l, true) {
                self.set_mode(Mode::Download);
            }
            x += w1 + 8.0;
        }
        if let Some(f) = folder
            && button(ui, Rect::from_min_size(pos2(x, y), vec2(w2, 32.0)), ("mgr-empty-folder", f), Some(ic::FOLDER), "Carpeta", false)
        {
            self.open_folder(Some(f));
        }
    }

    /// "Ningún ... coincide" with Quitar filtros; true when that was pressed.
    fn empty_in(&mut self, ui: &mut Ui, r: Rect, title: &str, text: &str) -> bool {
        let p = ui.painter();
        p.text(pos2(r.center().x, r.center().y - 28.0), Align2::CENTER_CENTER, title, outfit_semibold(15.0), hex(0xece8ff));
        p.text(pos2(r.center().x, r.center().y - 6.0), Align2::CENTER_CENTER, text, outfit_regular(13.0), hex(0xa49ccb));
        let w = button_width(ui, "Quitar filtros", false);
        button(ui, Rect::from_center_size(pos2(r.center().x, r.center().y + 26.0), vec2(w, 32.0)), ("mgr-clear", title), None, "Quitar filtros", false)
    }
}

impl Gestor {
    fn paint_packs(&mut self, ui: &mut Ui, body: Rect, inst: &crate::minecraft::Instance, now: Instant) {
        let shaders = self.tab == Tab::Shaders;
        let kind = if shaders { net::Kind::Shaders } else { net::Kind::Packs };
        let Some(p) = self.packs_of(&inst.path).cloned() else {
            loading(ui, body, "Leyendo la instancia...", now, self.shown_at);
            return;
        };
        let all = if shaders { &p.shaders } else { &p.resourcepacks };
        let folder = kind.folder();
        if all.is_empty() {
            let msg = if shaders && p.shader_loader.is_none() {
                format!("No hay shaderpacks en la carpeta {folder}. Puedes descargar shaders o copiar archivos .zip directamente a la carpeta.")
            } else {
                format!("Descárgalos desde la pestaña Descargar o copia archivos .zip a la carpeta {folder}.")
            };
            let title = if shaders { "No hay shaderpacks" } else { "No hay resource packs" };
            let dl = format!("Descargar {}", self.tab.noun());
            self.empty_with(ui, body, title, &msg, Some(&dl), Some(folder));
            return;
        }
        // the packs in use first, in their priority order (the first one wins); then the rest
        let mut list: Vec<(data::PackFile, bool, usize, usize)> = Vec::new();
        if shaders {
            list.extend(all.iter().map(|f| (f.clone(), p.shader_active.as_deref() == Some(&f.name), 0, 0)));
        } else {
            let on: Vec<&String> = p.resourcepacks_on.iter().filter(|n| all.iter().any(|f| &f.name == *n)).collect();
            for (k, n) in on.iter().enumerate() {
                if let Some(f) = all.iter().find(|f| &f.name == *n) {
                    list.push((f.clone(), true, k, on.len()));
                }
            }
            list.extend(all.iter().filter(|f| !on.contains(&&f.name)).map(|f| (f.clone(), false, 0, 0)));
        }
        let mq = self.mq.trim().to_lowercase();
        if !mq.is_empty() {
            list.retain(|(f, ..)| f.name.to_lowercase().contains(&mq) || f.description.to_lowercase().contains(&mq));
        }
        let info = self.pack_info.get(&inst.path).cloned().unwrap_or_default();
        let accent = tab_color(self.tab);
        let mut pops = Vec::new();
        let area = Rect::from_min_max(pos2(body.left() + 12.0, body.top() + 2.0), pos2(body.right() - 12.0, body.bottom() - 4.0));
        let reset = self.scroll_reset;
        let no_loader = shaders && p.shader_loader.is_none();
        scroll(ui, area, ("packs", &inst.path, shaders), reset, self.list_zoom, |ui| {
            if no_loader {
                let (wr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::hover());
                let wr = wr.shrink2(vec2(0.0, 0.0)).with_max_y(wr.bottom() - 10.0);
                warn_box(ui.painter(), wr, "Cargador no detectado en mods (Iris/Oculus/OptiFine). Puedes ver y gestionar tus shaders normalmente.");
            }
            if list.is_empty() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::hover());
                let what = if shaders { "Ningún shader coincide" } else { "Ningún resource pack coincide" };
                if self.empty_in(ui, rect, what, "Prueba con otra búsqueda.") {
                    self.mq.clear();
                }
            }
            for (f, on, idx, count) in &list {
                self.pack_row(ui, kind, f, *on, *idx, *count, &info, accent, &mut pops, area);
            }
            ui.add_space(14.0);
        });
        self.pending_pops.extend(pops);
    }

    #[allow(clippy::too_many_arguments)]
    fn pack_row(&mut self, ui: &mut Ui, kind: net::Kind, f: &data::PackFile, on: bool, idx: usize, count: usize, info: &net::PackInfo, accent: Color32, pops: &mut Vec<Pop>, clip: Rect) {
        let z = self.list_zoom;
        let rw = row(ui, 36.0 * z, ("mgr-pack", &f.name));
        let r = rw.rect;
        let p = ui.painter().clone();
        let menu_mine = matches!(&self.menu, Some(Menu::Pack(k)) | Some(Menu::PackVer(k)) if *k == f.name)
            || matches!(&self.menu, Some(Menu::Transfer { key, .. }) if *key == f.name);
        let hot = (ui.rect_contains_pointer(r) && self.drag.is_none()) || menu_mine;
        if hot {
            p.rect_filled(r, 8.0, rgba(255, 255, 255, 0.05));
        }
        let name = pretty_pack(&f.name);
        let isz = 24.0 * z;
        let ir = Rect::from_min_size(pos2(r.left() + 4.0, r.center().y - isz / 2.0), vec2(isz, isz));
        let icon = f.icon.clone().or_else(|| f.sha1.as_ref().and_then(|s| info.icons.get(s).cloned()));
        if r.intersects(clip)
            && let Some(u) = &icon
        {
            self.want_remote(u);
        }
        let tex = icon.and_then(|u| self.remote_icons.get_readonly(&u));
        mod_icon(&p, ir, tex, &name, false, f.icon.is_some());
        let sw = Rect::from_min_size(pos2(r.right() - 32.0 * z, r.center().y - 8.0 * z), vec2(30.0 * z, 16.0 * z));
        let busy = self.busy.contains(&f.name);
        if switch(ui, sw, ("mgr-pack-sw", &f.name), on, busy, accent, 0.0) {
            self.toggle_pack(kind, &f.name, on);
        }
        let mut right = sw.left() - 9.0;
        if hot {
            let dots = Rect::from_center_size(pos2(right - 12.0 * z, r.center().y), vec2(24.0 * z, 26.0 * z));
            let dr = ui.interact(dots, Id::new(("mgr-pack-dots", &f.name)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if dr.hovered() {
                p.rect_filled(dots, 8.0, rgba(124, 92, 255, 0.16));
            }
            ic::draw(&p, ic::DOTS, dots.center(), 16.0 * z, if dr.hovered() { Color32::WHITE } else { hex(0xb9b3d6) }, 3.2);
            if dr.clicked() {
                self.confirm = None;
                self.menu = if matches!(&self.menu, Some(Menu::Pack(k)) if *k == f.name) { None } else { Some(Menu::Pack(f.name.clone())) };
            }
            right = dots.left() - 4.0;
            if let Some(sha) = &f.sha1 {
                let vr = Rect::from_min_size(pos2(right - 38.0 * z, r.center().y - 11.0 * z), vec2(38.0 * z, 22.0 * z));
                let vresp = ui.interact(vr, Id::new(("mgr-pack-ver", &f.name)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                p.rect(vr, 6.0, rgba(4, 4, 20, 0.5), Stroke::new(1.0, if vresp.hovered() { accent } else { rgba(255, 255, 255, 0.12) }), StrokeKind::Inside);
                if busy {
                    spinner(&p, pos2(vr.left() + 12.0, vr.center().y), 6.0, ui.input(|i| i.time) as f32);
                    ui.ctx().request_repaint();
                } else {
                    ic::draw(&p, ic::LAYERS, pos2(vr.left() + 12.0, vr.center().y), 13.0 * z, hex(0xcfc9e8), 1.9);
                }
                ic::draw(&p, ic::CHEV_DOWN, pos2(vr.right() - 10.0, vr.center().y), 12.0 * z, hex(0xcfc9e8), 1.9);
                if vresp.clicked() {
                    self.confirm = None;
                    if matches!(&self.menu, Some(Menu::PackVer(k)) if *k == f.name) {
                        self.menu = None;
                    } else {
                        self.menu = Some(Menu::PackVer(f.name.clone()));
                        self.want_versions(sha, kind);
                    }
                }
                right = vr.left() - 4.0;
            }
            if kind == net::Kind::Packs && on && count > 1 {
                for (up, d) in [(false, ic::DOWN), (true, ic::UP)] {
                    let br = Rect::from_min_size(pos2(right - 22.0 * z, r.center().y - 13.0 * z), vec2(22.0 * z, 26.0 * z));
                    let enabled = if up { idx > 0 } else { idx + 1 < count };
                    let resp = ui.interact(br, Id::new(("mgr-prio", &f.name, up)), if enabled { Sense::click() } else { Sense::hover() });
                    if resp.hovered() && enabled {
                        p.rect_filled(br, 8.0, rgba(124, 92, 255, 0.16));
                    }
                    ic::draw(&p, d, br.center(), 14.0 * z, if enabled { hex(0xb9b3d6) } else { rgba(185, 179, 214, 0.3) }, 1.9);
                    if resp.clicked() && enabled {
                        self.move_pack(&f.name, up);
                    }
                    right = br.left() - 4.0;
                }
            }
            let size = if f.is_dir { "Carpeta".to_string() } else { format!("{:.1} MB", f.size as f64 / 1_048_576.0) };
            let g = p.layout_no_wrap(size, outfit_regular(11.0 * z), hex(0x8f8bb8));
            let gw = g.size().x;
            p.galley(pos2(right - gw, r.center().y - g.size().y / 2.0), g, hex(0x8f8bb8));
            right -= gw + 6.0;
        }
        let upd = f.sha1.as_ref().is_some_and(|s| info.updates.contains_key(s));
        let tx = ir.right() + 9.0;
        let (col, font) = if on { (Color32::WHITE, outfit_semibold(13.0 * z)) } else { (hex(0xb9b3d6), outfit_medium(13.0 * z)) };
        let g = p.layout_no_wrap(name, font, col);
        let nw = g.size().x.min(right - tx - if upd { 12.0 } else { 0.0 }).max(0.0);
        p.with_clip_rect(Rect::from_min_max(pos2(tx, r.top()), pos2(tx + nw, r.bottom()))).galley(pos2(tx, r.center().y - g.size().y / 2.0), g, col);
        if upd {
            p.circle_filled(pos2(tx + nw + 8.0, r.center().y), 3.0, hex(0xfbbf24));
        }
        if rw.resp.clicked() && !menu_mine && self.menu.is_none() {
            self.open_pack_detail(kind, f);
        }
        match &self.menu {
            Some(Menu::Pack(k)) if *k == f.name => pops.push(Pop { anchor: r, clip, kind: PopKind::Pack(f.clone()) }),
            Some(Menu::PackVer(k)) if *k == f.name => {
                pops.push(Pop { anchor: r, clip, kind: PopKind::Ver { key: k.clone(), sha: f.sha1.clone().unwrap_or_default(), kind } });
            }
            Some(Menu::Transfer { copy, folder, key }) if *key == f.name => {
                pops.push(Pop { anchor: r, clip, kind: PopKind::Transfer { copy: *copy, folder, key: key.clone() } });
            }
            _ => {}
        }
    }

    pub(crate) fn toggle_pack(&mut self, kind: net::Kind, name: &str, on: bool) {
        let Some(i) = self.sel_inst().cloned() else { return };
        let Some(p) = self.packs_of(&i.path).cloned() else { return };
        if kind == net::Kind::Shaders {
            self.set_shader(if p.shader_active.as_deref() == Some(name) { None } else { Some(name.to_string()) });
        } else if on {
            let list = p.resourcepacks_on.iter().filter(|n| *n != name).cloned().collect();
            self.set_packs(list, Some(format!("Desactivado: {}", pretty_pack(name))));
        } else {
            let mut list = vec![name.to_string()];
            list.extend(p.resourcepacks_on.iter().filter(|n| *n != name).cloned());
            self.set_packs(list, Some(format!("Activado: {}", pretty_pack(name))));
        }
    }

    fn move_pack(&mut self, name: &str, up: bool) {
        let Some(i) = self.sel_inst().cloned() else { return };
        let Some(mut arr) = self.packs_of(&i.path).map(|p| p.resourcepacks_on.clone()) else { return };
        let Some(a) = arr.iter().position(|n| n == name) else { return };
        let b = if up { a.checked_sub(1) } else { Some(a + 1).filter(|&b| b < arr.len()) };
        if let Some(b) = b {
            arr.swap(a, b);
            self.set_packs(arr, None);
        }
    }

    fn open_pack_detail(&mut self, kind: net::Kind, f: &data::PackFile) {
        let Some(i) = self.sel_inst().cloned() else { return };
        let path = crate::minecraft::game_dir(std::path::Path::new(&i.path)).join(kind.folder()).join(&f.name);
        let m = ModInfo {
            filepath: path.to_string_lossy().to_string(),
            filename: f.name.clone(),
            size_str: String::new(),
            sha1: f.sha1.clone().unwrap_or_default(),
            mod_id: String::new(),
            canonical_id: String::new(),
            display_name: pretty_pack(&f.name),
            description: f.description.clone(),
            version: String::new(),
            loaders: Vec::new(),
            mc_versions: Vec::new(),
            clean_slug: String::new(),
            category: String::new(),
            tags: Vec::new(),
            is_api: false,
            is_disabled: false,
            declared_dependencies: Vec::new(),
            provides: Vec::new(),
            equivalent_ids: Vec::new(),
        };
        let size = if f.is_dir { "Carpeta".to_string() } else { format!("{:.1} MB", f.size as f64 / 1_048_576.0) };
        self.open_detail(m, Some(kind), Some(size));
    }
}

fn warn_box(p: &Painter, r: Rect, text: &str) {
    p.rect(r, 8.0, rgba(251, 191, 36, 0.08), Stroke::new(1.0, rgba(251, 191, 36, 0.25)), StrokeKind::Inside);
    ic::draw(p, ic::INFO, pos2(r.left() + 18.0, r.top() + 16.0), 15.0, hex(0xfcd88a), 1.9);
    let g = p.layout(text.to_string(), outfit_regular(12.0), hex(0xfcd88a), r.width() - 44.0);
    p.galley(pos2(r.left() + 32.0, r.top() + 8.0), g, hex(0xfcd88a));
}

fn spinner(p: &Painter, c: Pos2, rad: f32, t: f32) {
    p.circle_stroke(c, rad, Stroke::new(2.0, rgba(196, 181, 253, 0.3)));
    let a0 = t * std::f32::consts::TAU / 0.8;
    let pts: Vec<Pos2> = (0..=12).map(|k| {
        let a = a0 + k as f32 / 12.0 * 1.6;
        pos2(c.x + rad * a.cos(), c.y + rad * a.sin())
    }).collect();
    p.add(Shape::line(pts, Stroke::new(2.0, hex(0xc4b5fd))));
}

impl Gestor {
    /// The "Minecraft" plate: what the instance is and what can be done with it.
    fn paint_base(&mut self, ui: &mut Ui, body: Rect, inst: &crate::minecraft::Instance) {
        let meta = self.meta.get(&inst.path).cloned().unwrap_or_default();
        let mods = self.mods_of(&inst.path).cloned();
        let packs = self.packs_of(&inst.path).cloned();
        let cfg_mods = self.mods_with_config(&inst.path);
        let loader = if inst.loader.is_empty() { "Loader".to_string() } else { inst.loader.clone() };
        let lv = inst.loader_version.clone().filter(|v| !v.is_empty()).unwrap_or_else(|| if inst.loader.is_empty() || inst.loader.eq_ignore_ascii_case("vanilla") { "—".into() } else { "?".into() });
        let source = match (&meta.pack_type, meta.managed) {
            (Some(t), _) => format!("Modpack de {t}"),
            (None, true) => "Modpack".into(),
            _ => "Creada por ti".into(),
        };
        let shader = match &packs {
            None => "–".to_string(),
            Some(p) => p.shader_active.as_ref().map(|s| pretty_pack(s)).unwrap_or_else(|| if p.shader_loader.is_some() { "Apagado".into() } else { "Sin cargador".into() }),
        };
        let facts: Vec<(&'static str, String, String)> = vec![
            (ic::CUBE, "Minecraft".into(), if inst.mc_version.is_empty() { "?".into() } else { inst.mc_version.clone() }),
            (ic::ANVIL, loader, lv),
            (ic::COFFEE, "Java".into(), data::java_major(inst.java_version.as_deref(), &inst.mc_version)),
            (ic::PUZZLE, "Mods activos".into(), mods.as_ref().map_or_else(|| inst.mod_count.to_string(), |m| format!("{} / {}", m.iter().filter(|m| !m.is_disabled).count(), m.len()))),
            (ic::COG, "Mods con config".into(), cfg_mods.map_or_else(|| "–".into(), |n| n.to_string())),
            (ic::SUN, "Shader".into(), shader),
            (ic::IMAGE, "Resource packs".into(), packs.as_ref().map_or_else(|| inst.resourcepack_count.to_string(), |p| format!("{} activos", p.resourcepacks_on.len()))),
            (if meta.pack_type.is_some() { ic::CLOUD } else { ic::TOOL }, "Origen".into(), source),
        ];
        let confirm_del = self.confirm.as_deref() == Some(&format!("del:{}", inst.path));
        let quick: [(&str, &'static str, &str, &str, bool, bool); 5] = [
            ("edit", ic::EDIT, "Editar instancia", "Nombre, portada, icono, versión y loader", true, false),
            ("files", ic::FOLDER, "Abrir carpeta", "Los archivos de la instancia en el explorador", false, false),
            ("export", ic::UPLOAD, "Exportar configuración", "Un .zip con config y opciones en Descargas", false, false),
            ("dup", ic::COPY, "Duplicar instancia", "Una copia completa para probar cambios", false, false),
            ("del", ic::TRASH, if confirm_del { "¿Seguro? Pulsa otra vez" } else { "Eliminar instancia" }, "Se mueve a la papelera del launcher", false, true),
        ];
        let area = Rect::from_min_max(pos2(body.left() + 12.0, body.top() + 2.0), pos2(body.right() - 12.0, body.bottom() - 4.0));
        let notes = meta.notes.clone();
        let z = self.list_zoom;
        let mut act = None;
        scroll(ui, area, ("base", &inst.path), self.scroll_reset, z, |ui| {
            let w = ui.available_width();
            let fh = 4.0 + facts.len() as f32 * 34.0 * z + 4.0;
            let (fr, _) = ui.allocate_exact_size(vec2(w, fh), Sense::hover());
            let p = ui.painter();
            p.rect(fr, 14.0, rgba(4, 4, 20, 0.45), Stroke::new(1.0, rgba(124, 92, 255, 0.16)), StrokeKind::Inside);
            for (k, (icon, label, value)) in facts.iter().enumerate() {
                let rr = Rect::from_min_size(pos2(fr.left() + 12.0, fr.top() + 4.0 + k as f32 * 34.0 * z), vec2(fr.width() - 24.0, 34.0 * z));
                ic::draw(p, icon, pos2(rr.left() + 7.5, rr.center().y), 15.0 * z, hex(0x5cd2ff), 1.9);
                p.text(pos2(rr.left() + 24.0, rr.center().y), Align2::LEFT_CENTER, label, outfit_regular(13.0 * z), hex(0xb6aedc));
                let g = p.layout_no_wrap(value.clone(), outfit_semibold(13.0 * z), hex(0xf4f0ff));
                let max = rr.width() * 0.55;
                let gw = g.size().x.min(max);
                p.with_clip_rect(Rect::from_min_max(pos2(rr.right() - gw, rr.top()), rr.max)).galley(pos2(rr.right() - g.size().x.min(max), rr.center().y - g.size().y / 2.0), g, hex(0xf4f0ff));
            }
            ui.add_space(12.0);
            if !notes.is_empty() {
                let g = ui.painter().layout(notes.clone(), outfit_regular(12.5 * z), hex(0xd8d1f5), w - 24.0);
                let (nr, _) = ui.allocate_exact_size(vec2(w, g.size().y + 20.0), Sense::hover());
                ui.painter().rect(nr, 12.0, rgba(4, 4, 20, 0.45), Stroke::new(1.0, rgba(124, 92, 255, 0.14)), StrokeKind::Inside);
                ui.painter().galley(nr.min + vec2(12.0, 10.0), g, hex(0xd8d1f5));
                ui.add_space(12.0);
            }
            let bh = 20.0 + 4.0 + quick.len() as f32 * (48.0 * z + 4.0) + 6.0;
            let (br, _) = ui.allocate_exact_size(vec2(w, bh), Sense::hover());
            let p = ui.painter().clone();
            p.rect(br, 14.0, rgba(4, 4, 20, 0.45), Stroke::new(1.0, rgba(124, 92, 255, 0.16)), StrokeKind::Inside);
            let mut job = egui::text::LayoutJob::default();
            job.append("ACCIONES", 0.0, egui::TextFormat { font_id: outfit_bold(10.5), color: hex(0xa5e8ff), extra_letter_spacing: 1.7, ..Default::default() });
            let g = ui.fonts_mut(|f| f.layout_job(job));
            p.galley(pos2(br.left() + 14.0, br.top() + 12.0), g, hex(0xa5e8ff));
            for (k, (id, icon, label, hint, chev, danger)) in quick.iter().enumerate() {
                let qr = Rect::from_min_size(pos2(br.left() + 10.0, br.top() + 30.0 + k as f32 * (48.0 * z + 4.0)), vec2(br.width() - 20.0, 48.0 * z));
                let resp = ui.interact(qr, Id::new(("mgr-quick", *id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    p.rect_filled(qr, 10.0, rgba(92, 210, 255, 0.1));
                }
                let (ic_col, fg) = if *danger { (hex(0xff8a8a), hex(0xff8a8a)) } else { (hex(0x5cd2ff), if resp.hovered() { Color32::WHITE } else { hex(0xe6e0ff) }) };
                ic::draw(&p, icon, pos2(qr.left() + 16.0, qr.center().y), 17.0 * z, ic_col, 1.9);
                p.text(pos2(qr.left() + 38.0, qr.center().y - 1.0), Align2::LEFT_BOTTOM, *label, outfit_regular(13.5 * z), fg);
                p.text(pos2(qr.left() + 38.0, qr.center().y + 2.0), Align2::LEFT_TOP, *hint, outfit_regular(11.5 * z), hex(0x8f8bb8));
                if *chev {
                    ic::draw(&p, ic::CHEV_RIGHT, pos2(qr.right() - 14.0, qr.center().y), 15.0, hex(0xb9b3d6), 1.9);
                }
                if resp.clicked() {
                    act = Some(*id);
                }
            }
            ui.add_space(14.0);
        });
        match act {
            Some("edit") => {
                self.confirm = None;
                self.actions.push(Action::Edit(inst.clone()));
            }
            Some("files") => {
                self.confirm = None;
                self.open_folder(None);
            }
            Some("export") => {
                self.confirm = None;
                self.export();
            }
            Some("dup") => {
                self.confirm = None;
                self.duplicate();
            }
            Some("del") => self.remove(),
            _ => {}
        }
    }

    /// Mods with a file or folder named after their id in config/ (sodium-options.json, iris.properties...).
    fn mods_with_config(&self, path: &str) -> Option<usize> {
        let c = self.contents.get(path)?;
        let names = c.configs.as_ref()?;
        let mods = c.mods.as_ref()?;
        let norm = |x: &str| x.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect::<String>();
        let keys: Vec<String> = names.iter().map(|n| norm(strip_cfg_ext(n))).collect();
        Some(mods.iter().filter(|m| {
            let id = norm(&m.mod_id);
            id.len() >= 3 && keys.iter().any(|k| k.starts_with(&id))
        }).count())
    }
}

fn strip_cfg_ext(n: &str) -> &str {
    for ext in [".json5", ".json", ".toml", ".properties", ".cfg", ".yaml", ".yml", ".txt", ".conf", ".snbt", ".ini"] {
        if n.to_lowercase().ends_with(ext) {
            return &n[..n.len() - ext.len()];
        }
    }
    n
}

fn cfg_size(b: u64) -> String {
    if b >= 1_048_576 {
        format!("{:.1} MB", b as f64 / 1_048_576.0)
    } else if b >= 1024 {
        format!("{} KB", (b as f64 / 1024.0).round())
    } else {
        format!("{b} B")
    }
}

/// The files grouped by mod: a file (or folder) of config/ whose name starts with a mod's id is
/// that mod's; the rest go together at the end ("Otros archivos").
struct CfgGroup {
    key: String,
    name: String,
    m: Option<ModInfo>,
    files: Vec<data::ConfigFile>,
}

fn cfg_groups(files: &[data::ConfigFile], mods: &[ModInfo]) -> Vec<CfgGroup> {
    let norm = |x: &str| x.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect::<String>();
    let mut ids: Vec<(String, &ModInfo)> = mods.iter().map(|m| (norm(&m.mod_id), m)).filter(|(id, _)| id.len() >= 3).collect();
    ids.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    let mut groups: Vec<CfgGroup> = Vec::new();
    for f in files {
        let top = norm(strip_cfg_ext(f.path.split('/').next().unwrap_or("")));
        let hit = ids.iter().find(|(id, _)| top.starts_with(id.as_str())).map(|(_, m)| *m);
        let key = hit.map_or_else(|| "other".to_string(), |m| format!("mod:{}", m.filepath));
        if let Some(g) = groups.iter_mut().find(|g| g.key == key) {
            g.files.push(f.clone());
        } else {
            groups.push(CfgGroup { key, name: hit.map_or_else(|| "Otros archivos".to_string(), |m| m.display_name.clone()), m: hit.cloned(), files: vec![f.clone()] });
        }
    }
    groups.sort_by(|a, b| a.m.is_none().cmp(&b.m.is_none()).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    groups
}

impl Gestor {
    fn paint_cfg_list(&mut self, ui: &mut Ui, body: Rect, inst: &crate::minecraft::Instance, now: Instant) {
        let files = self.contents.get(&inst.path).and_then(|c| c.cfg_files.clone());
        let (Some(files), Some(mods)) = (files, self.mods_of(&inst.path).cloned()) else {
            loading(ui, body, "Leyendo la instancia...", now, self.shown_at);
            return;
        };
        if files.is_empty() {
            let p = ui.painter();
            let c = body.center().y.min(body.top() + 200.0);
            p.text(pos2(body.center().x, c - 24.0), Align2::CENTER_CENTER, "Sin archivos de configuración", outfit_semibold(15.0), hex(0xece8ff));
            p.text(pos2(body.center().x, c - 2.0), Align2::CENTER_CENTER, "Los mods crean los suyos la primera vez que se abre el juego.", outfit_regular(13.0), hex(0xa49ccb));
            let w = button_width(ui, "Carpeta", true);
            if button(ui, Rect::from_center_size(pos2(body.center().x, c + 30.0), vec2(w, 32.0)), "mgr-cfg-folder", Some(ic::FOLDER), "Carpeta", false) {
                self.open_folder(Some("config"));
            }
            return;
        }
        let groups = cfg_groups(&files, &mods);
        let mq = self.mq.trim().to_lowercase();
        let area = Rect::from_min_max(pos2(body.left() + 12.0, body.top() + 2.0), pos2(body.right() - 12.0, body.bottom() - 4.0));
        let unfold_all = files.len() <= 15;
        let accent = tab_color(Tab::Config);
        let mut pops = Vec::new();
        let path = inst.path.clone();
        let z = self.list_zoom;
        scroll(ui, area, ("cfg", &path, !mq.is_empty()), self.scroll_reset, z, |ui| {
            if !mq.is_empty() {
                let mut any = false;
                for g in &groups {
                    for f in g.files.iter().filter(|f| f.path.to_lowercase().contains(&mq) || g.name.to_lowercase().contains(&mq)) {
                        any = true;
                        let extra = if g.m.is_some() { g.name.clone() } else { String::new() };
                        self.cfg_row(ui, &path, f, &f.path, &extra, None, accent, &mut pops, area);
                    }
                }
                if !any {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::hover());
                    if self.empty_in(ui, rect, "Ningún archivo coincide", "Prueba con otra búsqueda.") {
                        self.mq.clear();
                    }
                }
                ui.add_space(14.0);
                return;
            }
            for (k, g) in groups.iter().enumerate() {
                // a mod with one file is one row: the mod itself
                if let (Some(m), 1) = (&g.m, g.files.len()) {
                    self.cfg_row(ui, &path, &g.files[0], &g.name, &g.files[0].path, Some(m), accent, &mut pops, area);
                    continue;
                }
                let key = format!("{path}|{}", g.key);
                let editing_here = self.cfg.as_ref().is_some_and(|e| e.inst == path && g.files.iter().any(|f| f.path == e.path));
                let open = unfold_all || self.open_cfg.contains(&key) || editing_here;
                let hr = row(ui, 36.0 * z, ("mgr-cfg-group", &key));
                let hr_resp = hr.resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let p = ui.painter().clone();
                let hot = hr_resp.hovered();
                if hot {
                    p.rect_filled(hr.rect, 8.0, rgba(255, 255, 255, 0.04));
                }
                let rot = ui.ctx().animate_bool_with_time(Id::new(("mgr-cfg-chev", &key)), open, 0.18);
                let a = -std::f32::consts::FRAC_PI_2 * (1.0 - rot);
                ic::draw_xf(&p, ic::CHEV_DOWN, pos2(hr.rect.left() + 11.0, hr.rect.center().y), 14.0 * z, if open { accent } else { hex(0x7f7aa3) }, 1.9, |q| {
                    let (x, y) = (q.x - 12.0, q.y - 12.0);
                    pos2(12.0 + x * a.cos() - y * a.sin(), 12.0 + x * a.sin() + y * a.cos())
                });
                let ir = Rect::from_min_size(pos2(hr.rect.left() + 26.0, hr.rect.center().y - 10.0 * z), vec2(20.0 * z, 20.0 * z));
                if let Some(m) = &g.m {
                    let key = crate::comparador::icons::mod_icon_key(m);
                    let tex = self.mod_icons.get_readonly(&key);
                    if tex.is_none() && ui.is_rect_visible(ir) {
                        self.request_visible_icon(m);
                    }
                    mod_icon(&p, ir, tex, &g.name, false, false);
                } else {
                    ic::draw(&p, ic::FOLDER, ir.center(), 14.0 * z, hex(0x8f8bb8), 1.9);
                }
                p.with_clip_rect(Rect::from_min_max(pos2(ir.right() + 8.0, hr.rect.top()), pos2(hr.rect.right() - 90.0, hr.rect.bottom())))
                    .text(pos2(ir.right() + 8.0, hr.rect.center().y), Align2::LEFT_CENTER, &g.name, outfit_semibold(13.0 * z), if hot { Color32::WHITE } else { hex(0xd9d4ee) });
                let mut right = hr.rect.right() - 4.0;
                let n = p.text(pos2(right, hr.rect.center().y), Align2::RIGHT_CENTER, g.files.len().to_string(), outfit_medium(12.0 * z), hex(0x8f8bb8));
                right = n.left() - 8.0;
                if editing_here && self.cfg.as_ref().is_some_and(|e| e.text != e.orig) {
                    cfg_mark(&p, pos2(right, hr.rect.center().y), "sin guardar", false, accent);
                }
                if hr_resp.clicked() {
                    self.menu = None;
                    if !self.open_cfg.remove(&key) {
                        self.open_cfg.insert(key.clone());
                    }
                }
                if open {
                    let inner = Rect::from_min_size(ui.cursor().min + vec2(22.0, 0.0), vec2(ui.available_width() - 22.0, f32::INFINITY));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
                    child.spacing_mut().item_spacing = Vec2::ZERO;
                    for f in &g.files {
                        self.cfg_row(&mut child, &path, f, &f.path, "", None, accent, &mut pops, area);
                    }
                    child.add_space(6.0);
                    let h = child.min_rect().height();
                    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                }
            }
            ui.add_space(14.0);
        });
        self.pending_pops.extend(pops);
    }

    #[allow(clippy::too_many_arguments)]
    fn cfg_row(&mut self, ui: &mut Ui, inst: &str, f: &data::ConfigFile, label: &str, extra: &str, m: Option<&ModInfo>, accent: Color32, pops: &mut Vec<Pop>, clip: Rect) {
        let z = self.list_zoom;
        let rw = row(ui, 36.0 * z, ("mgr-cfg", &f.path));
        let r = rw.rect;
        let p = ui.painter().clone();
        let open = self.cfg.as_ref().is_some_and(|e| e.inst == inst && e.path == f.path);
        let dirty = open && self.cfg.as_ref().is_some_and(|e| e.text != e.orig);
        let menu_mine = matches!(&self.menu, Some(Menu::Cfg(k)) if *k == f.path) || matches!(&self.menu, Some(Menu::Transfer { key, folder: "config", .. }) if *key == f.path);
        let hot = (ui.rect_contains_pointer(r) && self.drag.is_none()) || menu_mine;
        if dirty {
            p.rect_filled(r, 8.0, rgba(251, 191, 36, 0.09));
            p.line_segment([pos2(r.left() + 1.0, r.top() + 4.0), pos2(r.left() + 1.0, r.bottom() - 4.0)], Stroke::new(2.0, hex(0xfbbf24)));
        } else if open {
            p.rect_filled(r, 8.0, alpha(accent, 0.10));
        } else if hot {
            p.rect_filled(r, 8.0, rgba(255, 255, 255, 0.05));
        }
        let ir = Rect::from_min_size(pos2(r.left() + 4.0, r.center().y - 12.0 * z), vec2(24.0 * z, 24.0 * z));
        if let Some(m) = m {
            let key = crate::comparador::icons::mod_icon_key(m);
            let tex = self.mod_icons.get_readonly(&key);
            if tex.is_none() && ui.is_rect_visible(ir) {
                self.request_visible_icon(m);
            }
            mod_icon(&p, ir, tex, &m.display_name, false, false);
        } else {
            ic::draw(&p, ic::FILE, ir.center(), 14.0 * z, hex(0x8f8bb8), 1.9);
        }
        let mut right = r.right() - 2.0;
        if hot {
            let dots = Rect::from_center_size(pos2(right - 12.0 * z, r.center().y), vec2(24.0 * z, 26.0 * z));
            let dr = ui.interact(dots, Id::new(("mgr-cfg-dots", &f.path)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if dr.hovered() {
                p.rect_filled(dots, 8.0, rgba(124, 92, 255, 0.16));
            }
            ic::draw(&p, ic::DOTS, dots.center(), 16.0 * z, if dr.hovered() { Color32::WHITE } else { hex(0xb9b3d6) }, 3.2);
            if dr.clicked() {
                self.confirm = None;
                self.menu = if matches!(&self.menu, Some(Menu::Cfg(k)) if *k == f.path) { None } else { Some(Menu::Cfg(f.path.clone())) };
            }
            right = dots.left() - 4.0;
            for t in [cfg_size(f.size), extra.to_string()] {
                if t.is_empty() {
                    continue;
                }
                let g = p.layout_no_wrap(t, outfit_regular(11.0 * z), hex(0x8f8bb8));
                let gw = g.size().x.min(110.0);
                p.with_clip_rect(Rect::from_min_max(pos2(right - gw, r.top()), pos2(right, r.bottom()))).galley(pos2(right - gw, r.center().y - g.size().y / 2.0), g, hex(0x8f8bb8));
                right -= gw + 4.0;
            }
        }
        if dirty || open {
            let mr = cfg_mark(&p, pos2(right, r.center().y), if dirty { "sin guardar" } else { "abierto" }, !dirty, accent);
            right = mr.left() - 6.0;
        }
        let tx = ir.right() + 9.0;
        let col = if dirty { hex(0xfde68a) } else { hex(0xe9e5f8) };
        p.with_clip_rect(Rect::from_min_max(pos2(tx, r.top()), pos2(right.max(tx), r.bottom()))).text(pos2(tx, r.center().y), Align2::LEFT_CENTER, label, outfit_medium(13.0 * z), col);
        let resp = rw.resp;
        if resp.clicked() && !menu_mine && self.menu.is_none() {
            self.open_cfg(&f.path);
        }
        match &self.menu {
            Some(Menu::Cfg(k)) if *k == f.path => pops.push(Pop { anchor: r, clip, kind: PopKind::Cfg(f.path.clone()) }),
            Some(Menu::Transfer { copy, folder: "config", key }) if *key == f.path => {
                pops.push(Pop { anchor: r, clip, kind: PopKind::Transfer { copy: *copy, folder: "config", key: key.clone() } });
            }
            _ => {}
        }
    }
}

/// "sin guardar" / "abierto" next to a file (.mgr-cfg-mark), drawn from its right edge.
fn cfg_mark(p: &Painter, right_center: Pos2, text: &str, clean: bool, accent: Color32) -> Rect {
    let (fg, bg) = if clean { (mix(accent, Color32::WHITE, 0.2), alpha(accent, 0.14)) } else { (hex(0xfbbf24), rgba(251, 191, 36, 0.14)) };
    let g = p.layout_no_wrap(text.to_string(), outfit_semibold(10.5), fg);
    let r = Rect::from_min_size(pos2(right_center.x - g.size().x - 14.0, right_center.y - 9.0), vec2(g.size().x + 14.0, 18.0));
    p.rect_filled(r, 99.0, bg);
    p.galley(pos2(r.left() + 7.0, r.center().y - g.size().y / 2.0), g, fg);
    r
}

impl Gestor {
    /// The config editor, over the panel (.mgr-cfg-editor): a header that says whether the text
    /// differs from the file, the line numbers with the changed lines marked, and the text.
    fn paint_cfg_editor(&mut self, ui: &mut Ui, r: Rect, inst: &crate::minecraft::Instance, now: Instant) {
        let Some(e) = self.cfg.as_ref() else { return };
        let accent = tab_color(Tab::Config);
        let dirty = e.text != e.orig;
        let p = ui.painter().clone();
        let opened = (now.saturating_duration_since(e.opened_at).as_secs_f32() / 0.14).min(1.0);
        let nudge = e.nudge_at.map(|t| now.saturating_duration_since(t).as_secs_f32()).filter(|&s| s < 0.4);
        let dx = nudge.map_or(0.0, |s| (s / 0.4 * std::f32::consts::TAU * 3.0).sin() * 5.0 * (1.0 - s / 0.4));
        if nudge.is_some() || opened < 1.0 {
            ui.ctx().request_repaint();
        }
        let r = r.translate(vec2(dx, 6.0 * (1.0 - opened)));
        let border = if dirty { rgba(251, 191, 36, 0.75) } else { rgba(255, 255, 255, 0.1) };
        if dirty {
            p.rect_filled(r.expand(4.0), 18.0, rgba(251, 191, 36, 0.08));
        }
        p.rect(r, 16.0, rgba(4, 4, 22, 0.86 * opened), Stroke::new(1.0, border), StrokeKind::Inside);
        // header
        let head = Rect::from_min_size(r.min, vec2(r.width(), 54.0));
        let grip = ui.interact(head, Id::new("mgr-cfg-head"), Sense::click_and_drag());
        self.drag_window(ui, &grip, DragWhat::MovePanel, false);
        let e = self.cfg.as_ref().unwrap();
        let name = e.path.rsplit('/').next().unwrap_or(&e.path).to_string();
        let files = self.contents.get(&inst.path).and_then(|c| c.cfg_files.clone()).unwrap_or_default();
        let mods = self.mods_of(&inst.path).cloned().unwrap_or_default();
        let group = cfg_groups(&files, &mods).into_iter().find(|g| g.files.iter().any(|f| f.path == e.path));
        let size = files.iter().find(|f| f.path == e.path).map(|f| format!(" · {}", cfg_size(f.size))).unwrap_or_default();
        let ir = Rect::from_min_size(pos2(head.left() + 14.0, head.center().y - 16.0), vec2(32.0, 32.0));
        if let Some(m) = group.as_ref().and_then(|g| g.m.as_ref()) {
            let key = crate::comparador::icons::mod_icon_key(m);
            let tex = self.mod_icons.get_readonly(&key);
            if tex.is_none() {
                self.request_visible_icon(m);
            }
            mod_icon(&p, ir, tex, &m.display_name, false, false);
        } else {
            ic::draw(&p, ic::FILE, ir.center(), 16.0, hex(0x8f8bb8), 1.9);
        }
        let sub = format!("{}config/{}{size}", group.as_ref().filter(|g| g.m.is_some()).map(|g| format!("{} · ", g.name)).unwrap_or_default(), e.path);
        // the buttons, from the right
        let mut x = head.right() - 10.0;
        let mut clicked = None;
        let mut icon_btn = |ui: &mut Ui, x: &mut f32, id: &'static str, icon: &'static str, size: f32| {
            let br = Rect::from_min_size(pos2(*x - 30.0, head.center().y - 15.0), vec2(30.0, 30.0));
            *x = br.left() - 8.0;
            let resp = ui.interact(br, Id::new(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                p.rect_filled(br, 8.0, rgba(124, 92, 255, 0.16));
            }
            ic::draw(&p, icon, br.center(), size, if resp.hovered() { Color32::WHITE } else { hex(0xa39dc4) }, 1.9);
            if resp.clicked() {
                clicked = Some(id);
            }
        };
        icon_btn(ui, &mut x, "cfgclose", ic::X, 18.0);
        icon_btn(ui, &mut x, "cfgreload", ic::REFRESH, 16.0);
        if dirty {
            let k = (now.saturating_duration_since(e.opened_at).as_secs_f32() * 4.0).min(1.0);
            let _ = k;
            let g = p.layout_no_wrap("Guardar".into(), outfit_semibold(12.5), hex(0x1c1403));
            let sr = Rect::from_min_size(pos2(x - g.size().x - 26.0, head.center().y - 14.0), vec2(g.size().x + 26.0, 28.0));
            let sresp = ui.interact(sr, Id::new("cfgsave"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            p.rect_filled(sr.expand(3.0), 11.0, rgba(251, 191, 36, if sresp.hovered() { 0.32 } else { 0.18 }));
            p.rect_filled(sr, 8.0, if sresp.hovered() { hex(0xfcd34d) } else { hex(0xfbbf24) });
            p.galley(pos2(sr.center().x - g.size().x / 2.0, sr.center().y - g.size().y / 2.0), g, hex(0x1c1403));
            if sresp.clicked() {
                clicked = Some("cfgsave");
            }
            x = sr.left() - 6.0;
            let g = p.layout_no_wrap("Descartar".into(), outfit_semibold(12.5), hex(0xa39dc4));
            let dr = Rect::from_min_size(pos2(x - g.size().x - 18.0, head.center().y - 14.0), vec2(g.size().x + 18.0, 28.0));
            let dresp = ui.interact(dr, Id::new("cfgundo"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if dresp.hovered() {
                p.rect_filled(dr, 8.0, rgba(255, 255, 255, 0.07));
            }
            p.galley(pos2(dr.center().x - g.size().x / 2.0, dr.center().y - g.size().y / 2.0), g, if dresp.hovered() { Color32::WHITE } else { hex(0xa39dc4) });
            if dresp.clicked() {
                clicked = Some("cfgundo");
            }
            x = dr.left() - 8.0;
        }
        // the state pill: "Sin cambios" / "N líneas cambiadas"
        let changed = e.changed.iter().filter(|c| **c).count();
        let state = if !dirty { "Sin cambios".to_string() } else if changed == 0 { "Líneas borradas".to_string() } else if changed == 1 { "1 línea cambiada".to_string() } else { format!("{changed} líneas cambiadas") };
        let saved = e.saved_at.map(|t| now.saturating_duration_since(t).as_secs_f32()).filter(|&s| s < 1.4);
        let (fg, bg) = if dirty { (hex(0xfbbf24), rgba(251, 191, 36, 0.14)) } else if let Some(s) = saved { (mix(hex(0x6ee7b7), hex(0xa39dc4), s / 1.4), rgba(110, 231, 183, 0.18 * (1.0 - s / 1.4))) } else { (hex(0xa39dc4), rgba(255, 255, 255, 0.06)) };
        if saved.is_some() {
            ui.ctx().request_repaint();
        }
        let g = p.layout_no_wrap(state, outfit_semibold(11.5), fg);
        let st = Rect::from_min_size(pos2(x - g.size().x - 18.0, head.center().y - 11.0), vec2(g.size().x + 18.0, 22.0));
        p.rect_filled(st, 99.0, bg);
        p.galley(pos2(st.left() + 9.0, st.center().y - g.size().y / 2.0), g, fg);
        let tclip = Rect::from_min_max(pos2(ir.right() + 10.0, head.top()), pos2(st.left() - 8.0, head.bottom()));
        p.with_clip_rect(tclip).text(pos2(tclip.left(), head.center().y - 1.0), Align2::LEFT_BOTTOM, &name, outfit_bold(15.0), Color32::WHITE);
        p.with_clip_rect(tclip).text(pos2(tclip.left(), head.center().y + 2.0), Align2::LEFT_TOP, &sub, outfit_regular(11.5), hex(0x8f8bb8));
        let mut top = head.bottom();
        // the note
        if let Some((text, info, act)) = e.note.clone() {
            let (fg, bg) = if info { (hex(0xb9c9f5), rgba(96, 165, 250, 0.08)) } else { (hex(0xfde68a), rgba(251, 191, 36, 0.08)) };
            let btn_w = if act.is_some() { 70.0 } else { 0.0 };
            let g = p.layout(text, outfit_regular(12.0), fg, r.width() - 28.0 - btn_w);
            let nr = Rect::from_min_size(pos2(r.left(), top), vec2(r.width(), g.size().y + 14.0));
            p.rect_filled(nr, 0.0, bg);
            let gw = g.size().x;
            p.galley(pos2(nr.left() + 14.0, nr.top() + 7.0), g, fg);
            if let Some(a) = act {
                let br = Rect::from_min_size(pos2(nr.left() + 24.0 + gw, nr.top() + 4.0), vec2(60.0, nr.height() - 8.0));
                let resp = ui.interact(br, Id::new("cfg-note-btn"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                p.text(br.left_center(), Align2::LEFT_CENTER, "Deshacer", outfit_semibold(12.0), Color32::WHITE);
                p.line_segment([pos2(br.left(), br.center().y + 8.0), pos2(br.left() + 54.0, br.center().y + 8.0)], Stroke::new(1.0, rgba(255, 255, 255, if resp.hovered() { 0.9 } else { 0.4 })));
                if resp.clicked() {
                    clicked = Some(a);
                }
            }
            top = nr.bottom();
        }
        // gutter + text
        let z = self.cfg_zoom;
        let lh = (19.0 * z).round();
        let edit = Rect::from_min_max(pos2(r.left() + 1.0, top), pos2(r.right() - 1.0, r.bottom() - 1.0));
        self.zoom_zones.editor = r;
        let gutter_w = (48.0 * z).round();
        let font = FontId::monospace(12.5 * z);
        let e = self.cfg.as_mut().unwrap();
        let mut text = e.text.clone();
        let changed_lines = e.changed.clone();
        let sid = Id::new(("mgr-cfg-text", e.inst.clone(), e.path.clone()));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit));
        child.set_clip_rect(edit);
        let out = egui::ScrollArea::both()
            .id_salt(sid)
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let top_left = ui.cursor().min;
                let w = edit.width() - gutter_w - 24.0;
                // the gutter: numbers (changed ones in amber, with a band over the line)
                let galley_lines;
                let resp = {
                    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
                        let mut job = egui::text::LayoutJob::simple(buf.as_str().to_string(), font.clone(), hex(0xe6e3f7), wrap);
                        job.wrap.max_width = wrap;
                        for s in &mut job.sections {
                            s.format.line_height = Some(lh);
                        }
                        ui.fonts_mut(|f| f.layout_job(job))
                    };
                    let te = egui::TextEdit::multiline(&mut text)
                        .id(sid.with("te"))
                        .font(font.clone())
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin { left: 10, right: 14, top: 8, bottom: 8 })
                        .desired_width(w)
                        .lock_focus(true)
                        .layouter(&mut layouter);
                    let mut ui2 = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(top_left + vec2(gutter_w, 0.0), vec2(w, f32::INFINITY))));
                    let out = te.show(&mut ui2);
                    galley_lines = out.galley.rows.iter().map(|r| (r.rect().top(), r.ends_with_newline)).collect::<Vec<_>>();
                    let h = out.response.rect.height();
                    ui.allocate_exact_size(vec2(edit.width(), h.max(edit.height())), Sense::hover());
                    (out.response, out.galley_pos)
                };
                let gp = ui.painter().clone();
                let mut line = 0usize;
                let mut start_row = true;
                for (top, ends) in &galley_lines {
                    let y = resp.1.y + top;
                    if start_row {
                        let chg = changed_lines.get(line).copied().unwrap_or(false);
                        if chg {
                            gp.rect_filled(Rect::from_min_size(pos2(top_left.x + gutter_w, y), vec2(edit.width() - gutter_w, lh)), 0.0, rgba(251, 191, 36, 0.09));
                            gp.rect_filled(Rect::from_min_size(pos2(top_left.x, y), vec2(gutter_w, lh)), 0.0, rgba(251, 191, 36, 0.1));
                            gp.line_segment([pos2(top_left.x + gutter_w - 1.5, y), pos2(top_left.x + gutter_w - 1.5, y + lh)], Stroke::new(3.0, hex(0xfbbf24)));
                        }
                        gp.text(pos2(top_left.x + gutter_w - 9.0, y + lh / 2.0), Align2::RIGHT_CENTER, (line + 1).to_string(), FontId::monospace(11.0 * z), if chg { hex(0xfbbf24) } else { hex(0x5f5a85) });
                    }
                    start_row = *ends;
                    if *ends {
                        line += 1;
                    }
                }
                resp.0
            });
        p.line_segment([pos2(edit.left() + gutter_w, edit.top()), pos2(edit.left() + gutter_w, edit.bottom())], Stroke::new(1.0, rgba(255, 255, 255, 0.06)));
        let resp = out.inner;
        let save_key = resp.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::S));
        let tab_key = resp.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab));
        if tab_key {
            // Tab writes two spaces instead of leaving the editor
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), sid.with("te"))
                && let Some(range) = st.cursor.char_range()
            {
                let at = range.primary.index.min(range.secondary.index);
                let end = range.primary.index.max(range.secondary.index);
                let b0 = text.char_indices().nth(at).map_or(text.len(), |(b, _)| b);
                let b1 = text.char_indices().nth(end).map_or(text.len(), |(b, _)| b);
                text.replace_range(b0..b1, "  ");
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at + 2))));
                st.store(ui.ctx(), sid.with("te"));
            }
        }
        let e = self.cfg.as_mut().unwrap();
        if text != e.text {
            // typing again: what was discarded can no longer be brought back
            if e.undo.is_some() {
                e.undo = None;
                e.note = None;
            }
            e.text = text;
            super::refresh_changed(e);
        }
        // Ctrl + wheel: the size of the text
        if save_key {
            clicked = Some("cfgsave");
        }
        match clicked {
            Some("cfgclose") => self.close_cfg(),
            Some("cfgreload") => self.reload_cfg(),
            Some("cfgsave") => {
                self.confirm = None;
                self.save_cfg();
            }
            Some("cfgundo") => {
                self.confirm = None;
                self.discard_cfg();
            }
            Some("cfgredo") => self.undo_discard_cfg(),
            _ => {}
        }
        let _ = accent;
    }
}

impl Gestor {
    /// Search results of Modrinth or CurseForge for the chosen layer, with its filters to the right.
    fn paint_download(&mut self, ui: &mut Ui, body: Rect, inst: &crate::minecraft::Instance, dt: f32, now: Instant) {
        let _ = dt;
        if self.dl.key != self.dl_key(inst) && self.dl_key(inst) != "" && !self.dl.loading {
            self.search(false);
        } else if self.dl.key != self.dl_key(inst) {
            self.search(false);
        }
        self.ensure_categories();
        let accent = tab_color(self.tab);
        let fw = self.panel_extra();
        let main = Rect::from_min_max(body.min, pos2(body.right() - fw, body.bottom()));
        let filters = Rect::from_min_max(pos2(main.right(), body.top()), body.max);
        let p = ui.painter().clone();
        // head: the source and how many results
        let head = Rect::from_min_size(pos2(main.left() + 12.0, main.top()), vec2(main.width() - 24.0, 30.0));
        let src_r = Rect::from_min_size(head.min, vec2(0.0, 30.0));
        let mut x = src_r.left() + 2.0;
        let logos = self.logos.clone();
        let total_w: f32 = ["Modrinth", "CurseForge"].iter().map(|n| p.layout_no_wrap(n.to_string(), outfit_semibold(12.0), Color32::WHITE).size().x + 39.0).sum::<f32>() + 6.0;
        p.rect_filled(Rect::from_min_size(src_r.min, vec2(total_w, 30.0)), 9.0, rgba(255, 255, 255, 0.05));
        for (k, name) in ["Modrinth", "CurseForge"].into_iter().enumerate() {
            let g = p.layout_no_wrap(name.to_string(), outfit_semibold(12.0), Color32::WHITE);
            let br = Rect::from_min_size(pos2(x, src_r.top() + 2.0), vec2(g.size().x + 39.0, 26.0));
            x = br.right() + 2.0;
            let on = self.curseforge == (k == 1);
            let resp = ui.interact(br, Id::new(("mgr-src", k)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if on {
                p.rect_filled(br, 7.0, rgba(255, 255, 255, 0.11));
            }
            if let Some(l) = &logos {
                let lr = Rect::from_center_size(pos2(br.left() + 17.0, br.center().y), vec2(15.0, 15.0));
                let poly = rounded_rect_pts(lr, 4.0, 4.0, 4.0, 4.0);
                paint_textured_poly(&p, l[k].id(), lr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), &poly, Color32::WHITE);
            }
            p.galley(pos2(br.left() + 30.0, br.center().y - g.size().y / 2.0), g, if on || resp.hovered() { Color32::WHITE } else { hex(0xa39dc4) });
            if resp.clicked() && !on {
                self.curseforge = k == 1;
                self.save_prefs();
            }
        }
        if self.dl.total > 0 {
            p.text(pos2(head.right(), head.center().y), Align2::RIGHT_CENTER, format!("{} resultados", net::fmt_num(self.dl.total as u64)), outfit_regular(11.5), hex(0x8f8bb8));
        }
        let mut top = head.bottom() + 8.0;
        let packs = self.packs_of(&inst.path).cloned();
        if self.tab == Tab::Shaders && packs.as_ref().is_some_and(|p| p.shader_loader.is_none()) {
            let wr = Rect::from_min_size(pos2(main.left() + 12.0, top), vec2(main.width() - 24.0, 52.0));
            warn_box(&p, wr, "Esta instancia no tiene Iris, Oculus ni OptiFine: los shaders se descargan, pero no se verán hasta instalar uno.");
            top = wr.bottom() + 8.0;
        }
        let list = Rect::from_min_max(pos2(main.left() + 12.0, top), pos2(main.right() - 12.0, main.bottom() - 4.0));
        let src_name = if self.curseforge { "CurseForge" } else { "Modrinth" };
        let noun = self.tab.noun();
        if !self.dl.error.is_empty() && self.dl.hits.is_empty() {
            let c = list.center().y.min(list.top() + 160.0);
            p.text(pos2(list.center().x, c - 24.0), Align2::CENTER_CENTER, format!("No se pudo buscar en {src_name}"), outfit_semibold(15.0), hex(0xece8ff));
            p.text(pos2(list.center().x, c - 2.0), Align2::CENTER_CENTER, &self.dl.error, outfit_regular(13.0), hex(0xa49ccb));
            let w = button_width(ui, "Reintentar", true);
            if button(ui, Rect::from_center_size(pos2(list.center().x, c + 30.0), vec2(w, 32.0)), "mgr-retry", Some(ic::REFRESH), "Reintentar", false) {
                self.search(false);
            }
        } else if self.dl.loading && self.dl.hits.is_empty() {
            loading(ui, list, &format!("Buscando {noun}..."), now, self.shown_at);
        } else if self.dl.hits.is_empty() {
            let filtered = self.filter_now() != net::Filters::default();
            let t = if !self.dq.trim().is_empty() || filtered { "Prueba con otras palabras o menos filtros.".to_string() } else { format!("No hay {noun} para esta versión.") };
            empty_msg(&p, Rect::from_min_size(list.min, vec2(list.width(), 220.0)), &format!("No se encontraron {noun}"), &t);
        } else {
            self.paint_hits(ui, list, inst, accent, now);
        }
        if fw > 0.0 {
            self.paint_filters(ui, filters, inst, accent);
        }
    }

    fn paint_hits(&mut self, ui: &mut Ui, list: Rect, inst: &crate::minecraft::Instance, accent: Color32, now: Instant) {
        let ids = self.installed_ids(&inst.path);
        let names: std::collections::HashSet<String> = if self.curseforge && self.tab == Tab::Mods {
            self.mods_of(&inst.path).map(|m| m.iter().flat_map(|m| [&m.clean_slug, &m.display_name, &m.mod_id]).map(|s| net::norm_name(s)).filter(|s| !s.is_empty()).collect()).unwrap_or_default()
        } else {
            Default::default()
        };
        let hits = self.dl.hits.clone();
        let more = self.dl.hits.len() < self.dl.total;
        let key = self.dl.key.clone();
        let z = self.list_zoom;
        let mut install = None;
        let mut page = None;
        let mut load_more = false;
        let path = inst.path.clone();
        scroll(ui, list, ("dl", &key), self.scroll_reset, z, |ui| {
            for (n, h) in hits.iter().enumerate() {
                let r = ui.allocate_exact_size(vec2(ui.available_width(), 46.0 * z), Sense::hover()).0;
                let resp = ui.interact(r, Id::new(("mgr-hit", n, &h.project_id)), Sense::hover());
                let p = ui.painter().clone();
                let first = *self.dl.shown_at.entry(h.project_id.clone()).or_insert(now);
                let age = now.saturating_duration_since(first).as_secs_f32();
                // new results come in one after another
                let delay = (n % 20).min(14) as f32 * 0.026;
                let k = ((age - delay) / 0.42).clamp(0.0, 1.0);
                let k = 1.0 - (1.0 - k).powi(3);
                if k < 1.0 {
                    ui.ctx().request_repaint();
                }
                let hov = ui.ctx().animate_bool_with_time(Id::new(("mgr-hit-h", n, &h.project_id)), resp.hovered(), if resp.hovered() { 0.08 } else { 0.34 });
                if hov > 0.01 {
                    let mut mesh = egui::Mesh::default();
                    let a = alpha(accent, 0.14 * hov);
                    let b = rgba(255, 255, 255, 0.035 * hov);
                    let xm = r.left() + r.width() * 0.72;
                    for (x, c) in [(r.left(), a), (xm, b), (r.right(), b)] {
                        mesh.colored_vertex(pos2(x, r.top()), c);
                        mesh.colored_vertex(pos2(x, r.bottom()), c);
                    }
                    for i in 0..2u32 {
                        mesh.add_triangle(i * 2, i * 2 + 1, i * 2 + 2);
                        mesh.add_triangle(i * 2 + 1, i * 2 + 3, i * 2 + 2);
                    }
                    p.add(Shape::mesh(mesh));
                }
                let dy = 10.0 * (1.0 - k);
                let op = k;
                let isz = 32.0 * z;
                let scale = (1.0 + 0.1 * hov) * (0.6 + 0.4 * k);
                let ir = Rect::from_center_size(pos2(r.left() + 4.0 + isz / 2.0, r.center().y), vec2(isz, isz) * scale);
                if ui.is_rect_visible(r) && !h.icon_url.is_empty() {
                    self.want_remote(&h.icon_url);
                }
                let tex = self.remote_icons.get_readonly(&h.icon_url);
                if let Some((t, uv)) = tex {
                    let poly = rounded_rect_pts(ir, 8.0, 8.0, 8.0, 8.0);
                    paint_textured_poly(&p, t, ir, uv, &poly, Color32::from_white_alpha((op * 255.0) as u8));
                } else {
                    p.rect_filled(ir, 8.0, rgba(255, 255, 255, 0.07 * op));
                    p.text(ir.center(), Align2::CENTER_CENTER, initials(&h.title), outfit_bold(12.0 * z), alpha(hex(0xc4b5fd), op));
                }
                let ikey = format!("{path}::{}", h.project_id);
                let done = ids.contains(&h.project_id) || (!names.is_empty() && (names.contains(&net::norm_name(&h.slug)) || names.contains(&net::norm_name(&h.title))));
                let st = if done { Some((InstallState::Done, self.install_state.get(&ikey).map(|x| x.1))) } else { self.install_state.get(&ikey).map(|(s, t)| (*s, Some(*t))) };
                // the button: what happened stays in sight; what can be done shows under the pointer
                let br = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(28.0, 28.0));
                match st {
                    Some((InstallState::Done, at)) => {
                        let age = at.map_or(9.0, |t| now.saturating_duration_since(t).as_secs_f32());
                        if age < 1.1 {
                            let f = age / 1.0;
                            p.rect_filled(r, 8.0, rgba(110, 231, 183, 0.15 * (1.0 - f).max(0.0)));
                            let ring = (age / 0.7).min(1.0);
                            p.circle_stroke(br.center(), 11.0 * (0.4 + 1.3 * ring), Stroke::new(1.5, rgba(110, 231, 183, 0.8 * (1.0 - ring))));
                            ui.ctx().request_repaint();
                        }
                        let pop = if age < 0.5 { 0.3 + 0.7 * spring_out(age / 0.5) } else { 1.0 };
                        ic::draw(&p, ic::CHECK, br.center(), 15.0 * pop, hex(0x6ee7b7), 1.9);
                    }
                    Some((InstallState::Installing, _)) => {
                        let t = ui.input(|i| i.time) as f32;
                        p.circle_stroke(br.center(), 12.5, Stroke::new(1.5, alpha(accent, 0.22)));
                        let a0 = t * std::f32::consts::TAU / 0.9;
                        let pts: Vec<Pos2> = (0..=14).map(|k| {
                            let a = a0 + k as f32 / 14.0 * 1.76;
                            pos2(br.center().x + 12.5 * a.cos(), br.center().y + 12.5 * a.sin())
                        }).collect();
                        p.add(Shape::line(pts, Stroke::new(1.5, accent)));
                        dl_glyph(&p, br.center(), 15.0, accent, Some(t));
                        ui.ctx().request_repaint();
                    }
                    other => {
                        let blocked = matches!(other, Some((InstallState::Blocked, _)));
                        let error = matches!(other, Some((InstallState::Error, _)));
                        let show = hov.max(if error { 1.0 } else { 0.0 });
                        if show > 0.01 {
                            let bresp = ui.interact(br, Id::new(("mgr-get", n, &h.project_id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            let _tip = if blocked { format!("Su autor solo permite descargarlo desde {}: abrir su página", if self.curseforge { "CurseForge" } else { "Modrinth" }) } else if error { "Reintentar".into() } else { "Instalar".into() };
                            let bresp = bresp;
                            let col = if error { hex(0xf87171) } else { accent };
                            let bh = ui.ctx().animate_bool_with_time(Id::new(("mgr-get-h", n, &h.project_id)), bresp.hovered(), 0.3);
                            let sc = (0.4 + 0.6 * spring_out(show)) * (1.0 + 0.1 * bh);
                            let c = br.center();
                            if bh > 0.01 {
                                p.circle_filled(c, 14.0 * sc + 4.0 * bh, alpha(col, 0.18 * bh));
                            }
                            p.circle_filled(c, 14.0 * sc, alpha(col, (0.13 + 0.87 * bh) * show));
                            p.circle_stroke(c, 14.0 * sc, Stroke::new(1.0, alpha(col, 0.5 * show)));
                            let fg = mix(mix(col, Color32::WHITE, 0.55), hex(0x040416), bh);
                            let fg = alpha(fg, show);
                            if blocked {
                                ic::draw(&p, ic::EXTERNAL, c, 15.0, fg, 1.9);
                            } else if error {
                                ic::draw(&p, ic::REFRESH, c, 15.0, fg, 1.9);
                            } else {
                                dl_glyph(&p, c, 15.0, fg, (bh > 0.5).then(|| ui.input(|i| i.time) as f32));
                                if bh > 0.0 {
                                    ui.ctx().request_repaint();
                                }
                            }
                            if bresp.clicked() {
                                if blocked {
                                    page = Some(h.clone());
                                } else {
                                    install = Some(h.clone());
                                }
                            }
                        }
                    }
                }
                // title, author, downloads, description
                let tx = r.left() + 4.0 + isz + 9.0;
                let right = br.left() - 6.0;
                let clip = p.with_clip_rect(Rect::from_min_max(pos2(tx, r.top()), pos2(right, r.bottom())));
                let ty = r.center().y - 1.0 + dy;
                let dl = clip.layout_no_wrap(net::fmt_num(h.downloads), outfit_regular(11.0 * z), alpha(hex(0x8f8bb8), op));
                let dlw = dl.size().x;
                clip.galley(pos2(right - dlw, ty - dl.size().y), dl, hex(0x8f8bb8));
                let tg = clip.layout_no_wrap(h.title.clone(), outfit_semibold(13.0 * z), alpha(if hov > 0.5 { Color32::WHITE } else { hex(0xf4f0ff) }, op));
                let tw = tg.size().x.min(right - dlw - 8.0 - tx).max(48.0);
                clip.with_clip_rect(Rect::from_min_max(pos2(tx, r.top()), pos2(tx + tw, r.bottom()))).galley(pos2(tx, ty - tg.size().y), tg, Color32::WHITE);
                if !h.author.is_empty() {
                    let ax = tx + tw + 7.0;
                    if ax < right - dlw - 12.0 {
                        clip.with_clip_rect(Rect::from_min_max(pos2(ax, r.top()), pos2(right - dlw - 8.0, r.bottom())))
                            .text(pos2(ax, ty - 1.0), Align2::LEFT_BOTTOM, &h.author, outfit_regular(11.0 * z), alpha(hex(0x8f8bb8), op));
                    }
                }
                clip.text(pos2(tx, r.center().y + 2.0 + dy), Align2::LEFT_TOP, &h.description, outfit_regular(11.5 * z), alpha(hex(0xa39dc4), op));
            }
            if more {
                ui.add_space(12.0);
                let w = ui.available_width();
                let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                if self.dl.loading {
                    let t = ui.input(|i| i.time) as f32;
                    for k in 0..3 {
                        let ph = ((t - k as f32 * 0.15) / 0.9).rem_euclid(1.0);
                        let hop = (ph * std::f32::consts::PI).sin().max(0.0);
                        ui.painter().rect_filled(Rect::from_center_size(pos2(r.center().x + (k as f32 - 1.0) * 14.0, r.center().y - 8.0 * hop), vec2(8.0, 8.0)), 0.0, [hex(0x60a5fa), hex(0xa78bfa), hex(0xe879f9)][k]);
                    }
                    ui.ctx().request_repaint();
                } else {
                    let bw = button_width(ui, "Cargar más", false);
                    if button(ui, Rect::from_center_size(r.center(), vec2(bw, 30.0)), "mgr-more", None, "Cargar más", false) {
                        load_more = true;
                    }
                }
                ui.add_space(4.0);
            }
            ui.add_space(14.0);
        });
        if let Some(h) = install {
            self.install_project(h);
        }
        if let Some(h) = page {
            let url = if h.cf.is_some() { h.website.clone() } else { format!("https://modrinth.com/project/{}", if h.slug.is_empty() { &h.project_id } else { &h.slug }) };
            crate::comparador::open_url(&url);
        }
        if load_more {
            self.search(true);
        }
    }

    /// The filters of the chosen site (fixed ones on top, then what the user picks).
    fn paint_filters(&mut self, ui: &mut Ui, r: Rect, inst: &crate::minecraft::Instance, accent: Color32) {
        let p = ui.painter().clone();
        // the splitter between the results and the filters
        let sr = Rect::from_center_size(pos2(r.left(), r.center().y), vec2(10.0, r.height()));
        let sresp = ui.interact(sr, Id::new("mgr-splitter"), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let hot = sresp.hovered() || sresp.dragged();
        if hot {
            p.line_segment([pos2(r.left(), r.top()), pos2(r.left(), r.bottom())], Stroke::new(3.0, alpha(accent, 0.3)));
        }
        p.line_segment([pos2(r.left(), r.top()), pos2(r.left(), r.bottom())], Stroke::new(1.0, if hot { accent } else { rgba(255, 255, 255, 0.08) }));
        if sresp.drag_started() {
            let base = if self.panel_size.x > 0.0 { self.panel_size.x } else { r.left() - (r.left() - (r.right() - r.width())) };
            let _ = base;
            self.drag = Some(Drag { what: DragWhat::Splitter, start: sresp.interact_pointer_pos().unwrap_or_default(), place: self.panel_place, size: vec2(r.left() - self.panel_left_now(), 0.0), moved: false, filters_w: self.filters_w_now() });
        }
        if let Some(d) = self.drag.filter(|d| d.what == DragWhat::Splitter)
            && let Some(pp) = ui.input(|i| i.pointer.interact_pos())
        {
            self.panel_size.x = (d.size.x + (pp.x - d.start.x)).max(300.0);
        }
        self.zoom_zones.filters = r;
        let fz = self.flt_zoom;
        let f = self.filter_now();
        let cf = self.curseforge;
        let mut fixed = Vec::new();
        if !inst.mc_version.is_empty() {
            fixed.push(format!("Minecraft {}", inst.mc_version));
        }
        match self.tab {
            Tab::Mods if !inst.loader.is_empty() => fixed.push(inst.loader.clone()),
            Tab::Shaders => {
                if let Some(l) = self.packs_of(&inst.path).and_then(|p| p.shader_loader.clone()) {
                    fixed.push(l);
                }
            }
            _ => {}
        }
        let sorts: &[(&str, &str)] = if cf {
            &[("", "Recomendado"), ("2", "Popularidad"), ("6", "Descargas"), ("3", "Actualizados"), ("11", "Más nuevos"), ("4", "Nombre")]
        } else {
            &[("", "Recomendado"), ("downloads", "Descargas"), ("follows", "Seguidores"), ("newest", "Más nuevos"), ("updated", "Actualizados")]
        };
        let cats = self.categories.get(&format!("{}|{:?}", cf, self.tab)).cloned();
        let area = Rect::from_min_max(pos2(r.left() + 12.0, r.top()), pos2(r.right() - 10.0, r.bottom() - 4.0));
        let mut changed: Option<net::Filters> = None;
        let show_env = !cf && self.tab == Tab::Mods;
        let flt_key = (self.curseforge, self.tab);
        scroll(ui, area, ("flt", cf, self.tab), 0, fz, |ui| {
            let w = ui.available_width();
            let section = |ui: &mut Ui, title: &str| {
                let mut job = egui::text::LayoutJob::default();
                job.append(&title.to_uppercase(), 0.0, egui::TextFormat { font_id: outfit_bold(10.5 * fz), color: hex(0x8f8bb8), extra_letter_spacing: 0.84, ..Default::default() });
                let g = ui.fonts_mut(|fo| fo.layout_job(job));
                let (rr, _) = ui.allocate_exact_size(vec2(w, g.size().y + 4.0), Sense::hover());
                ui.painter().galley(rr.min, g, hex(0x8f8bb8));
            };
            let item = |ui: &mut Ui, id: (u8, &str), label: &str, on: bool| -> bool {
                let (rr, _) = ui.allocate_exact_size(vec2(w, 24.0 * fz), Sense::hover());
                let resp = ui.interact(rr, Id::new(("mgr-flt", id.0, id.1.to_string())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let pp = ui.painter();
                if resp.hovered() {
                    pp.rect_filled(rr, 6.0, rgba(255, 255, 255, 0.05));
                }
                let mr = Rect::from_center_size(pos2(rr.left() + 9.0, rr.center().y), vec2(10.0, 10.0) * fz);
                if on {
                    pp.rect_filled(mr, 3.0, accent);
                } else {
                    pp.rect_stroke(mr, 3.0, Stroke::new(1.5, rgba(255, 255, 255, 0.28)), StrokeKind::Inside);
                }
                pp.with_clip_rect(rr).text(pos2(mr.right() + 8.0, rr.center().y), Align2::LEFT_CENTER, label, outfit_regular(12.0 * fz), if on || resp.hovered() { Color32::WHITE } else { hex(0xb9b3d6) });
                resp.clicked()
            };
            if !fixed.is_empty() {
                section(ui, "Compatibles con");
                for x in &fixed {
                    let (rr, _) = ui.allocate_exact_size(vec2(w, 19.0 * fz), Sense::hover());
                    ui.painter().with_clip_rect(rr).text(rr.left_center(), Align2::LEFT_CENTER, x, outfit_regular(12.0 * fz), hex(0xcfc9e8));
                }
                ui.add_space(12.0);
            }
            section(ui, "Ordenar");
            for (v, label) in sorts {
                if item(ui, (0, v), label, f.sort == *v) {
                    let mut nf = f.clone();
                    nf.sort = if nf.sort == *v { String::new() } else { v.to_string() };
                    changed = Some(nf);
                }
            }
            ui.add_space(12.0);
            if show_env {
                section(ui, "Entorno");
                for (v, label) in [("client", "Cliente"), ("server", "Servidor")] {
                    let on = f.env.iter().any(|e| e == v);
                    if item(ui, (1, v), label, on) {
                        let mut nf = f.clone();
                        if on {
                            nf.env.retain(|e| e != v);
                        } else {
                            nf.env.push(v.to_string());
                        }
                        changed = Some(nf);
                    }
                }
                ui.add_space(12.0);
            }
            match &cats {
                Some(Some(sections)) => {
                    for (title, items) in sections {
                        section(ui, title);
                        for (v, label) in items {
                            let on = f.cats.iter().any(|c| c == v);
                            if item(ui, (2, v), label, on) {
                                let mut nf = f.clone();
                                if on {
                                    nf.cats.retain(|c| c != v);
                                } else {
                                    nf.cats.push(v.clone());
                                }
                                changed = Some(nf);
                            }
                        }
                        ui.add_space(12.0);
                    }
                }
                _ => {
                    section(ui, "Categorías");
                    let (rr, _) = ui.allocate_exact_size(vec2(w, 19.0 * fz), Sense::hover());
                    ui.painter().text(rr.left_center(), Align2::LEFT_CENTER, "Cargando...", outfit_regular(12.0 * fz), hex(0xcfc9e8));
                    ui.add_space(12.0);
                }
            }
            if f != net::Filters::default() {
                let (rr, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
                if button(ui, rr, "mgr-flt-clear", None, "Quitar filtros", false) {
                    changed = Some(net::Filters::default());
                }
            }
            ui.add_space(14.0);
        });
        if let Some(nf) = changed {
            self.filters.insert(flt_key, nf);
        }
    }

    fn panel_left_now(&self) -> f32 {
        self.panel_left
    }
}

fn spring_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (-6.5 * t).exp() * (11.0 * t).cos()
}

/// The download glyph in parts: the arrow falls onto its tray (waiting for the click it keeps falling).
fn dl_glyph(p: &Painter, c: Pos2, size: f32, col: Color32, falling: Option<f32>) {
    let (dy, a) = match falling {
        Some(t) => {
            let ph = (t / 1.15).rem_euclid(1.0);
            if ph < 0.22 {
                (0.0, 1.0)
            } else if ph < 0.46 {
                let k = (ph - 0.22) / 0.24;
                (13.0 * k, 1.0 - k)
            } else if ph < 0.47 {
                (-13.0, 0.0)
            } else if ph < 0.78 {
                let k = (ph - 0.47) / 0.31;
                (-13.0 * (1.0 - k), k)
            } else {
                (0.0, 1.0)
            }
        }
        None => (0.0, 1.0),
    };
    let kk = size / 24.0;
    let clip = p.with_clip_rect(Rect::from_center_size(c, vec2(size, size) * 1.1));
    ic::draw_xf(&clip, ic::DL_ARROW, c, size, alpha(col, a * col.a() as f32 / 255.0), 1.9, |q| pos2(q.x, q.y + dy));
    let _ = kk;
    ic::draw(p, ic::DL_TRAY, c, size, col, 1.9);
}

impl Gestor {
    /// The full description, over the panel and widened towards the plates (.mgr-panel .mgr-detail).
    fn paint_detail(&mut self, ui: &mut Ui, panel: Rect, now: Instant) {
        let Some(d) = self.detail.as_ref() else { return };
        let (d_opened, d_key, d_m, d_pack, d_size, d_tab) = (d.opened_at, d.key.clone(), d.m.clone(), d.pack, d.size.clone(), d.tab);
        let width = panel.width().max(680f32.min(ui.ctx().content_rect().width() * 0.54));
        let r = Rect::from_min_max(pos2(panel.right() - width, panel.top()), panel.max);
        self.hit.push(r);
        let k = (now.saturating_duration_since(d_opened).as_secs_f32() / 0.22).min(1.0);
        let e = 1.0 - (1.0 - k).powi(3);
        if k < 1.0 {
            ui.ctx().request_repaint();
        }
        let r = r.translate(vec2(14.0 * (1.0 - e), 0.0));
        let p = ui.painter().clone();
        p.rect_filled(r.translate(vec2(-12.0, 0.0)).expand(12.0), 26.0, rgba(0, 0, 0, 0.25 * e));
        p.rect_filled(r.expand(4.0), 18.0, rgba(99, 102, 241, 0.12 * e));
        crate::comparador::paint_v_gradient_corners(&p, r, 15.0, 15.0, 15.0, 15.0, rgba(10, 12, 40, 0.98 * e), rgba(5, 6, 24, 0.99 * e));
        p.rect_stroke(r, 15.0, Stroke::new(1.5, rgba(99, 102, 241, 0.38 * e)), StrokeKind::Inside);
        let info = self.detail_cache.get(&d_key).cloned();
        let sources: Vec<crate::comparador::detail::DetailSource> = info.as_ref().map(|i| [&i.modrinth, &i.curseforge].into_iter().flatten().cloned().collect()).unwrap_or_default();
        let tab = d_tab.filter(|t| sources.iter().any(|s| s.provider == *t)).or_else(|| sources.first().map(|s| s.provider));
        let src = tab.and_then(|t| sources.iter().find(|s| s.provider == t)).cloned();
        let m = d_m;
        let key = d_key;
        // head
        let head = Rect::from_min_size(r.min, vec2(r.width(), 64.0));
        let grip = ui.interact(head, Id::new("mgr-detail-head"), Sense::click_and_drag());
        self.drag_window(ui, &grip, DragWhat::MovePanel, false);
        let ir = Rect::from_min_size(pos2(head.left() + 16.0, head.center().y - 20.0), vec2(40.0, 40.0));
        let tex = src
            .as_ref()
            .and_then(|s| self.detail_icons.get(&format!("{key}:{}", s.provider)).map(egui::TextureHandle::id))
            .map(|id| (id, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0))));
        mod_icon(&p, ir, tex, &m.display_name, false, false);
        let ver = match &d_size {
            Some(s) => s.clone(),
            None => shown_version(&m.version),
        };
        let dls = src.as_ref().filter(|s| s.downloads > 0).map(|s| format!(" · {} descargas", net::fmt_num(s.downloads))).unwrap_or_default();
        let close = Rect::from_center_size(pos2(head.right() - 26.0, head.center().y), vec2(30.0, 30.0));
        let cresp = ui.interact(close, Id::new("mgr-detail-close"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if cresp.hovered() {
            p.rect_filled(close, 8.0, rgba(124, 92, 255, 0.16));
        }
        ic::draw(&p, ic::X, close.center(), 18.0, if cresp.hovered() { Color32::WHITE } else { hex(0xa39dc4) }, 1.9);
        let tclip = Rect::from_min_max(pos2(ir.right() + 12.0, head.top()), pos2(close.left() - 10.0, head.bottom()));
        let title = src.as_ref().map_or(m.display_name.clone(), |s| s.title.clone());
        p.with_clip_rect(tclip).text(pos2(tclip.left(), head.center().y - 1.0), Align2::LEFT_BOTTOM, &title, outfit_bold(17.0), Color32::WHITE);
        p.with_clip_rect(tclip).text(pos2(tclip.left(), head.center().y + 2.0), Align2::LEFT_TOP, format!("{ver} · {}{dls}", m.filename), outfit_regular(12.5), hex(0x8f8bb8));
        let mut top = head.bottom();
        let mut new_tab = None;
        if !sources.is_empty() {
            let bar = Rect::from_min_size(pos2(r.left(), top), vec2(r.width(), 44.0));
            let mut x = bar.left() + 14.0;
            for s in &sources {
                let on = Some(s.provider) == tab;
                let g = p.layout_no_wrap(s.provider.to_string(), outfit_semibold(12.5), if on { Color32::WHITE } else { hex(0xa39dc4) });
                let extra = if s.by_name { p.layout_no_wrap(" (por nombre)".into(), outfit_regular(12.0), hex(0x8f8bb8)) } else { p.layout_no_wrap(String::new(), outfit_regular(12.0), hex(0x8f8bb8)) };
                let br = Rect::from_min_size(pos2(x, bar.center().y - 14.0), vec2(g.size().x + extra.size().x + 20.0, 28.0));
                let resp = ui.interact(br, Id::new(("mgr-det-tab", s.provider)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if on {
                    p.rect_filled(br, 8.0, rgba(255, 255, 255, 0.1));
                } else if resp.hovered() {
                    p.rect_filled(br, 8.0, rgba(255, 255, 255, 0.05));
                }
                let gw = g.size().x;
                p.galley(pos2(br.left() + 10.0, br.center().y - g.size().y / 2.0), g, Color32::WHITE);
                p.galley(pos2(br.left() + 10.0 + gw, br.center().y - extra.size().y / 2.0), extra, hex(0x8f8bb8));
                if resp.clicked() {
                    new_tab = Some(s.provider);
                }
                x = br.right() + 6.0;
            }
            if let Some(s) = &src {
                let mut rx = bar.right() - 14.0;
                if let Some(url) = &s.url {
                    let lbl = format!("Abrir en {}", s.provider);
                    let w = button_width(ui, &lbl, false) - 6.0;
                    if button(ui, Rect::from_min_size(pos2(rx - w, bar.center().y - 15.0), vec2(w, 30.0)), "mgr-det-open", None, &lbl, false) {
                        crate::comparador::open_url(url);
                    }
                    rx -= w + 10.0;
                }
                for (label, url) in s.links.iter().rev() {
                    let g = p.layout_no_wrap((*label).to_string(), outfit_medium(12.5), hex(0x7dd3fc));
                    let br = Rect::from_min_size(pos2(rx - g.size().x, bar.center().y - 10.0), vec2(g.size().x, 20.0));
                    if br.left() < x + 10.0 {
                        break;
                    }
                    let resp = ui.interact(br, Id::new(("mgr-det-link", *label)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                    p.galley(br.left_top() + vec2(0.0, 10.0 - g.size().y / 2.0), g, if resp.hovered() { Color32::WHITE } else { hex(0x7dd3fc) });
                    if resp.clicked() {
                        crate::comparador::open_url(url);
                    }
                    rx = br.left() - 12.0;
                }
            }
            top = bar.bottom();
        }
        let body = Rect::from_min_max(pos2(r.left() + 20.0, top + 12.0), pos2(r.right() - 20.0, r.bottom() - 10.0));
        if info.is_none() {
            loading(ui, body, "Buscando en Modrinth y CurseForge...", now, self.shown_at);
        } else {
            let z = self.list_zoom;
            let pack = d_pack.is_some();
            scroll(ui, body, ("detail", &key, tab), 0, z, |ui| {
                ui.set_max_width(body.width());
                if let Some(s) = &src {
                    if !s.summary.is_empty() {
                        ui.label(egui::RichText::new(&s.summary).font(outfit_medium(14.0 * z)).color(hex(0xe0e7ff)));
                        ui.add_space(12.0);
                    }
                    if s.body_blocks.is_empty() {
                        ui.label(egui::RichText::new(if s.summary.is_empty() { "Sin descripción." } else { "" }).font(outfit_regular(13.0 * z)).color(hex(0xcbd5e1)));
                    }
                    for b in &s.body_blocks {
                        match b {
                            crate::comparador::detail::BodyBlock::Heading(h) => {
                                ui.add_space(8.0);
                                ui.label(egui::RichText::new(h).font(outfit_bold(15.5 * z)).color(hex(0xc4b5fd)));
                                ui.add_space(4.0);
                            }
                            crate::comparador::detail::BodyBlock::Paragraph(t) => {
                                ui.label(egui::RichText::new(t).font(outfit_regular(13.2 * z)).color(hex(0xcbd5e1)));
                                ui.add_space(6.0);
                            }
                            crate::comparador::detail::BodyBlock::Bullet(t) => {
                                ui.label(egui::RichText::new(format!("•  {t}")).font(outfit_regular(13.0 * z)).color(hex(0xcbd5e1)));
                                ui.add_space(3.0);
                            }
                        }
                    }
                } else {
                    let text = if m.description.is_empty() { "Sin descripción." } else { m.description.as_str() };
                    ui.label(egui::RichText::new(text).font(outfit_regular(14.0 * z)).color(hex(0xe2e8f0)));
                    ui.add_space(10.0);
                    let note = if pack {
                        "No aparece en Modrinth ni en CurseForge: se muestra la descripción incluida en el propio archivo."
                    } else {
                        "Este mod no aparece en Modrinth ni en CurseForge: se muestra la descripción incluida en el propio archivo."
                    };
                    ui.label(egui::RichText::new(note).font(outfit_regular(12.5 * z)).color(hex(0x8f8bb8)));
                }
                ui.add_space(16.0);
            });
        }
        if cresp.clicked() {
            self.close_detail();
        } else if let (Some(t), Some(d)) = (new_tab, self.detail.as_mut()) {
            d.tab = Some(t);
        }
    }

    /// The row menus, above everything of the panel (.mgr-pop), down from their row or up if
    /// there is no room below.
    pub(crate) fn paint_overlays(&mut self, ctx: &egui::Context, _screen: Rect, _art: Option<CollectionArt>, _now: Instant) {
        let pops = std::mem::take(&mut self.pending_pops);
        let Some(pop) = pops.into_iter().last() else { return };
        let inst = self.sel_inst().cloned();
        let Some(inst) = inst else { return };
        // the menu's rows
        let mut items: Vec<(String, &'static str, Option<&'static str>, String, Color32, bool, bool)> = Vec::new();
        let mut head: Option<(String, String)> = None;
        let mut note: Option<String> = None;
        let mut width = 220.0;
        let mut left_inset = None;
        let normal = hex(0xe6e0ff);
        match &pop.kind {
            PopKind::Mod(m) => {
                let k = m.filepath.clone();
                let upd = self.updates.get(&inst.path).and_then(|u| u.get(&m.sha1)).cloned();
                items.push(("detail".into(), "", Some(ic::INFO), "Ver descripción".into(), normal, false, true));
                items.push(("vermenu".into(), "", Some(ic::LAYERS), "Cambiar versión".into(), normal, false, true));
                if let Some(u) = upd {
                    items.push(("update".into(), "", Some(ic::REFRESH), format!("Actualizar a {}", u.version), hex(0xfcd88a), false, true));
                }
                items.push(("toggle".into(), "", Some(ic::POWER), if m.is_disabled { "Activar mod".into() } else { "Desactivar mod".into() }, normal, false, true));
                items.push(("move".into(), "", Some(ic::SEND), "Enviar a...".into(), normal, false, true));
                items.push(("copy".into(), "", Some(ic::COPY), "Copiar en...".into(), normal, false, true));
                let conf = self.confirm.as_deref() == Some(&format!("mod:{k}"));
                items.push(("del".into(), "", Some(ic::TRASH), if conf { "¿Seguro? Pulsa otra vez".into() } else { "Eliminar mod".into() }, hex(0xff8a8a), false, true));
            }
            PopKind::Pack(f) => {
                let kind = if self.tab == Tab::Shaders { net::Kind::Shaders } else { net::Kind::Packs };
                let word = if kind == net::Kind::Shaders { "shader" } else { "resource pack" };
                let p = self.packs_of(&inst.path).cloned().unwrap_or_default();
                let on = if kind == net::Kind::Shaders { p.shader_active.as_deref() == Some(&f.name) } else { p.resourcepacks_on.contains(&f.name) };
                let upd = f.sha1.as_ref().and_then(|s| self.pack_info.get(&inst.path).and_then(|i| i.updates.get(s))).cloned();
                items.push(("detail".into(), "", Some(ic::INFO), "Ver descripción".into(), normal, false, true));
                if f.sha1.is_some() {
                    items.push(("vermenu".into(), "", Some(ic::LAYERS), "Cambiar versión".into(), normal, false, true));
                }
                if let Some(u) = upd {
                    items.push(("update".into(), "", Some(ic::REFRESH), format!("Actualizar a {}", u.version), hex(0xfcd88a), false, true));
                }
                items.push(("toggle".into(), "", Some(ic::POWER), format!("{} {word}", if on { "Desactivar" } else { "Activar" }), normal, false, true));
                items.push(("move".into(), "", Some(ic::SEND), "Enviar a...".into(), normal, false, true));
                items.push(("copy".into(), "", Some(ic::COPY), "Copiar en...".into(), normal, false, true));
                let conf = self.confirm.as_deref() == Some(&format!("pack:{}", f.name));
                items.push(("del".into(), "", Some(ic::TRASH), if conf { "¿Seguro? Pulsa otra vez".into() } else { format!("Eliminar {word}") }, hex(0xff8a8a), false, true));
            }
            PopKind::Cfg(path) => {
                items.push(("open".into(), "", Some(ic::EDIT), "Editar archivo".into(), normal, false, true));
                items.push(("move".into(), "", Some(ic::SEND), "Enviar a...".into(), normal, false, true));
                items.push(("copy".into(), "", Some(ic::COPY), "Copiar en...".into(), normal, false, true));
                let conf = self.confirm.as_deref() == Some(&format!("cfg:{path}"));
                items.push(("del".into(), "", Some(ic::TRASH), if conf { "¿Seguro? Pulsa otra vez".into() } else { "Eliminar archivo".into() }, hex(0xff8a8a), false, true));
            }
            PopKind::Ver { sha, kind, .. } => {
                left_inset = Some(54.0);
                let loader = if *kind == net::Kind::Mods { format!(" · {}", inst.loader) } else { String::new() };
                head = Some(("Versiones disponibles".into(), format!("MC {}{loader}", if inst.mc_version.is_empty() { "?" } else { &inst.mc_version })));
                if sha.is_empty() {
                    note = Some("Las carpetas no tienen versiones: solo los archivos .zip.".into());
                } else {
                    match self.versions.get(sha) {
                        None => note = Some("Buscando en Modrinth...".into()),
                        Some(None) => note = Some("No está en Modrinth: no se pueden listar sus versiones.".into()),
                        Some(Some(vs)) => {
                            for (n, v) in vs.iter().enumerate() {
                                items.push((format!("ver:{n}"), if n == 0 { "Última" } else { "" }, None, v.v.clone(), normal, v.current, !v.current && v.url.is_some()));
                            }
                        }
                    }
                }
            }
            PopKind::Transfer { copy, .. } => {
                left_inset = Some(32.0);
                width = 0.0;
                let targets: Vec<crate::minecraft::Instance> = self.instances.iter().map(|(i, ..)| i.clone()).filter(|i| i.path != inst.path).collect();
                let q = self.transfer_q.trim().to_lowercase();
                let shown: Vec<&crate::minecraft::Instance> = targets.iter().filter(|d| q.is_empty() || format!("{} {} {}", d.name, d.mc_version, d.loader).to_lowercase().contains(&q)).collect();
                head = Some((if *copy { "Copiar en".into() } else { "Enviar a (cortar)".into() }, format!("{} {}", if targets.is_empty() { targets.len() } else { shown.len() }, if shown.len() == 1 { "instancia" } else { "instancias" })));
                if targets.is_empty() {
                    note = Some("No hay otras instancias disponibles.".into());
                } else if shown.is_empty() {
                    note = Some("Ninguna instancia coincide.".into());
                }
                for d in shown {
                    items.push((format!("dest:{}", d.path), "", None, d.name.clone(), normal, false, true));
                }
            }
        }
        // geometry
        let left = pop.anchor.left() + left_inset.unwrap_or(0.0);
        let w = if width == 0.0 || left_inset.is_some() { pop.anchor.right() - 6.0 - left } else { width };
        let x = if left_inset.is_some() { left } else { pop.anchor.right() - 6.0 - w };
        let transfer = matches!(pop.kind, PopKind::Transfer { .. });
        let item_h = if transfer { 40.0 } else { 34.0 };
        let content_h = head.as_ref().map_or(0.0, |_| 26.0) + if transfer && note.as_deref() != Some("No hay otras instancias disponibles.") { 36.0 } else { 0.0 } + note.as_ref().map_or(0.0, |_| 36.0) + items.len() as f32 * item_h + 12.0;
        let room_below = pop.clip.bottom() - pop.anchor.bottom() - 2.0;
        let room_above = pop.anchor.top() - pop.clip.top() - 2.0;
        let up = content_h > room_below && room_above > room_below;
        let max_h = if transfer { 280.0 } else if matches!(pop.kind, PopKind::Ver { .. }) { 260.0 } else { f32::INFINITY };
        let h = content_h.min(if up { room_above } else { room_below }.max(48.0)).min(max_h);
        let r = if up { Rect::from_min_size(pos2(x, pop.anchor.top() + 4.0 - h), vec2(w, h)) } else { Rect::from_min_size(pos2(x, pop.anchor.bottom() - 4.0), vec2(w, h)) };
        self.hit.push(r);
        let mut chosen: Option<String> = None;
        let mut tq = self.transfer_q.clone();
        egui::Area::new(Id::new("mgr-pop"))
            .order(Order::Foreground)
            .fixed_pos(r.min)
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(r.size());
                let p = ui.painter().clone();
                p.rect_filled(r.translate(vec2(0.0, 12.0)).expand(8.0), 18.0, rgba(0, 0, 0, 0.3));
                p.rect(r, 12.0, rgba(10, 8, 30, 0.98), Stroke::new(1.0, rgba(167, 139, 250, 0.35)), StrokeKind::Inside);
                let mut y = r.top() + 6.0;
                if let Some((a, b)) = &head {
                    let mut job = egui::text::LayoutJob::default();
                    job.append(&a.to_uppercase(), 0.0, egui::TextFormat { font_id: outfit_bold(10.5), color: hex(0x8f8bb8), extra_letter_spacing: 0.84, ..Default::default() });
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    p.galley(pos2(r.left() + 12.0, y + 4.0), g, hex(0x8f8bb8));
                    p.text(pos2(r.right() - 12.0, y + 4.0), Align2::RIGHT_TOP, b, outfit_regular(11.0), hex(0x8f8bb8));
                    y += 26.0;
                }
                if transfer && note.as_deref() != Some("No hay otras instancias disponibles.") {
                    let sr = Rect::from_min_size(pos2(r.left() + 8.0, y), vec2(r.width() - 16.0, 30.0));
                    let resp = search_box(ui, sr, "mgr-transfer-q", &mut tq, "Buscar instancia...", false);
                    if !resp.has_focus() && ui.memory(|m| m.focused().is_none()) {
                        resp.request_focus();
                    }
                    y += 36.0;
                }
                if let Some(n) = &note {
                    p.text(pos2(r.left() + 12.0, y + 12.0), Align2::LEFT_CENTER, n, outfit_regular(12.5), hex(0xa49ccb));
                    y += 36.0;
                }
                let list = Rect::from_min_max(pos2(r.left() + 6.0, y), pos2(r.right() - 6.0, r.bottom() - 6.0));
                scroll(ui, list, ("pop", items.len()), 0, 1.0, |ui| {
                    for (id, tag, icon, label, col, on, enabled) in &items {
                        let (ir, _) = ui.allocate_exact_size(vec2(ui.available_width(), item_h), Sense::hover());
                        if let Some(path) = id.strip_prefix("dest:") {
                            let resp = ui.interact(ir, Id::new(("mgr-dest", path.to_string())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                            let p = ui.painter();
                            if resp.hovered() {
                                p.rect_filled(ir, 9.0, rgba(124, 92, 255, 0.2));
                            }
                            let d = self.instances.iter().find(|(i, ..)| i.path == path).cloned();
                            if let Some((d, _, icon, _)) = d {
                                let icr = Rect::from_min_size(pos2(ir.left() + 10.0, ir.center().y - 13.0), vec2(26.0, 26.0));
                                if let Some(a) = _art {
                                    let poly = rounded_rect_pts(icr, 7.0, 7.0, 7.0, 7.0);
                                    paint_textured_poly(p, a.id, icr, a.uv(icon), &poly, Color32::WHITE);
                                }
                                p.rect_stroke(icr, 7.0, Stroke::new(1.0, rgba(255, 255, 255, 0.12)), StrokeKind::Outside);
                                let tc = p.with_clip_rect(Rect::from_min_max(pos2(icr.right() + 10.0, ir.top()), pos2(ir.right() - 8.0, ir.bottom())));
                                tc.text(pos2(icr.right() + 10.0, ir.center().y - 1.0), Align2::LEFT_BOTTOM, &d.name, outfit_semibold(13.0), hex(0xf4f0ff));
                                let loader = if d.loader.is_empty() { "Vanilla" } else { &d.loader };
                                tc.text(pos2(icr.right() + 10.0, ir.center().y + 1.0), Align2::LEFT_TOP, format!("{} · {loader}", if d.mc_version.is_empty() { "?" } else { &d.mc_version }), outfit_regular(11.0), hex(0x9d95c8));
                            }
                            if resp.clicked() {
                                chosen = Some(id.clone());
                            }
                            continue;
                        }
                        if pop_item(ui, ir, ("mgr-pop-item", id.clone()), *icon, label, *col, *on, *enabled) {
                            chosen = Some(id.clone());
                        }
                        let p = ui.painter();
                        if !tag.is_empty() {
                            let g = p.layout_no_wrap(tag.to_string(), outfit_bold(10.5), hex(0x6ee7b7));
                            let tr = Rect::from_min_size(pos2(ir.right() - g.size().x - 14.0 - if *on { 26.0 } else { 0.0 }, ir.center().y - 9.0), vec2(g.size().x + 14.0, 18.0));
                            p.rect_filled(tr, 6.0, rgba(110, 231, 183, 0.14));
                            p.galley(pos2(tr.left() + 7.0, tr.center().y - g.size().y / 2.0), g, hex(0x6ee7b7));
                        }
                        if *on {
                            ic::draw(p, ic::CHECK, pos2(ir.right() - 16.0, ir.center().y), 16.0, hex(0xa78bfa), 1.9);
                        }
                    }
                });
            });
        self.transfer_q = tq;
        // a click outside the menu closes it, in place
        let clicked_out = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p) && !pop.anchor.contains(p)));
        if clicked_out && chosen.is_none() {
            self.menu = None;
            self.confirm = None;
            return;
        }
        let Some(id) = chosen else { return };
        self.run_pop(&pop.kind, &id, &inst);
    }

    fn run_pop(&mut self, kind: &PopKind, id: &str, inst: &crate::minecraft::Instance) {
        match kind {
            PopKind::Mod(m) => match id {
                "detail" => self.open_detail(m.clone(), None, None),
                "vermenu" => {
                    self.menu = Some(Menu::Ver(m.filepath.clone()));
                    self.want_versions(&m.sha1, net::Kind::Mods);
                }
                "update" => {
                    if let Some(u) = self.updates.get(&inst.path).and_then(|u| u.get(&m.sha1)).cloned() {
                        self.install_version(m, u.version, u.url, u.filename);
                    }
                }
                "toggle" => self.toggle_mod(m),
                "move" | "copy" => {
                    self.transfer_q.clear();
                    self.menu = Some(Menu::Transfer { copy: id == "copy", folder: "mods", key: m.filepath.clone() });
                }
                "del" => self.delete_mod(m),
                _ => {}
            },
            PopKind::Pack(f) => {
                let k = if self.tab == Tab::Shaders { net::Kind::Shaders } else { net::Kind::Packs };
                match id {
                    "detail" => self.open_pack_detail(k, f),
                    "vermenu" => {
                        self.menu = Some(Menu::PackVer(f.name.clone()));
                        if let Some(s) = &f.sha1 {
                            self.want_versions(s, k);
                        }
                    }
                    "update" => {
                        if let Some(u) = f.sha1.as_ref().and_then(|s| self.pack_info.get(&inst.path).and_then(|i| i.updates.get(s))).cloned() {
                            self.install_pack_version(k, f, u.version, u.url, u.filename);
                        }
                    }
                    "toggle" => {
                        let p = self.packs_of(&inst.path).cloned().unwrap_or_default();
                        let on = if k == net::Kind::Shaders { p.shader_active.as_deref() == Some(&f.name) } else { p.resourcepacks_on.contains(&f.name) };
                        self.menu = None;
                        self.toggle_pack(k, &f.name, on);
                    }
                    "move" | "copy" => {
                        self.transfer_q.clear();
                        self.menu = Some(Menu::Transfer { copy: id == "copy", folder: k.folder(), key: f.name.clone() });
                    }
                    "del" => self.delete_pack(k, &f.name),
                    _ => {}
                }
            }
            PopKind::Cfg(path) => match id {
                "open" => self.open_cfg(path),
                "move" | "copy" => {
                    self.transfer_q.clear();
                    self.menu = Some(Menu::Transfer { copy: id == "copy", folder: "config", key: path.clone() });
                }
                "del" => self.delete_cfg(path),
                _ => {}
            },
            PopKind::Ver { key, sha, kind } => {
                let Some(n) = id.strip_prefix("ver:").and_then(|n| n.parse::<usize>().ok()) else { return };
                let Some(Some(vs)) = self.versions.get(sha).cloned() else { return };
                let Some(v) = vs.get(n).cloned() else { return };
                let (Some(url), Some(filename)) = (v.url, v.filename) else { return };
                if *kind == net::Kind::Mods {
                    if let Some(m) = self.mods_of(&inst.path).and_then(|ms| ms.iter().find(|m| m.filepath == *key)).cloned() {
                        self.install_version(&m, v.v, url, filename);
                    }
                } else if let Some(f) = self.packs_of(&inst.path).and_then(|p| p.shaders.iter().chain(&p.resourcepacks).find(|f| f.name == *key)).cloned() {
                    self.install_pack_version(*kind, &f, v.v, url, filename);
                }
            }
            PopKind::Transfer { copy, folder, key } => {
                if let Some(dest) = id.strip_prefix("dest:") {
                    self.transfer(*copy, folder, key, dest);
                }
            }
        }
    }
}

/// Where Ctrl + wheel changes the size of what (rects of the last frame, in points).
#[derive(Clone, Copy)]
pub struct ZoomZones {
    pub panel: Rect,
    pub plates: Rect,
    pub filters: Rect,
    pub editor: Rect,
}

impl Default for ZoomZones {
    fn default() -> Self {
        Self { panel: Rect::NOTHING, plates: Rect::NOTHING, filters: Rect::NOTHING, editor: Rect::NOTHING }
    }
}

impl Gestor {
    /// Ctrl + wheel, as in WebView2: over the config editor the size of its text, over the filters
    // theirs, over the rest of the content panel the list's, over the plates their labels'. It is
    /// remembered. True when the wheel was used here.
    pub fn zoom_wheel(&mut self, at: Pos2, steps: f32) -> bool {
        if !self.active || steps == 0.0 {
            return false;
        }
        let z = self.zoom_zones;
        let dir = steps.signum() * 0.1;
        let step = |v: f32, lo: f32, hi: f32| ((v + dir).clamp(lo, hi) * 10.0).round() / 10.0;
        let msg = if z.editor.is_positive() && z.editor.contains(at) {
            self.cfg_zoom = step(self.cfg_zoom, 0.7, 2.0);
            format!("Tamaño del texto: {} %", (self.cfg_zoom * 100.0).round())
        } else if z.filters.is_positive() && z.filters.contains(at) {
            self.flt_zoom = step(self.flt_zoom, 0.75, 1.8);
            format!("Tamaño de filtros: {} %", (self.flt_zoom * 100.0).round())
        } else if z.panel.contains(at) {
            self.list_zoom = step(self.list_zoom, 0.8, 1.6);
            format!("Tamaño de la lista: {} %", (self.list_zoom * 100.0).round())
        } else if z.plates.contains(at) {
            self.plate_zoom = step(self.plate_zoom, 0.75, 1.6);
            format!("Tamaño del texto: {} %", (self.plate_zoom * 100.0).round())
        } else {
            return false;
        };
        self.save_prefs();
        self.toast(msg);
        true
    }
}

/// A carousel card's cover darkened by its wash (transparent above 24 %, 45 % at 55 %, 94 % at the
/// bottom) as a single mesh: rows follow the rounded outline half a pixel inside, and a one pixel
/// ring fades to nothing outside it, so the edge is smooth and has no lighter rim.
fn paint_card_cover(p: &Painter, r: Rect, radius: f32, cover: Option<(egui::TextureId, Rect)>, op: f32) {
    let feather = 1.0 / p.ctx().pixels_per_point().max(0.5);
    let s = r.shrink(feather * 0.5);
    let rad = (radius - feather * 0.5).clamp(0.01, s.width().min(s.height()) * 0.5);
    let wash = |y: f32| {
        let t = (y - r.top()) / r.height();
        let stops = [(0.24, 0.0), (0.55, 0.45), (1.0, 0.94)];
        let mut a = 0.0;
        for w in stops.windows(2) {
            let ((t0, a0), (t1, a1)) = (w[0], w[1]);
            if t >= t0 {
                a = a0 + (a1 - a0) * ((t - t0) / (t1 - t0)).min(1.0);
            }
        }
        a
    };
    // premultiplied: the texture times (1 - wash), or the flat colour mixed towards the wash
    let color = |y: f32| {
        let w = wash(y);
        let alpha = (op * 255.0).round() as u8;
        if cover.is_some() {
            let v = ((1.0 - w) * op * 255.0).round() as u8;
            Color32::from_rgba_premultiplied(v, v, v, alpha)
        } else {
            let mix = |a: f32, b: f32| ((a + (b - a) * w) * op).round() as u8;
            Color32::from_rgba_premultiplied(mix(20.0, 4.0), mix(18.0, 4.0), mix(48.0, 22.0), alpha)
        }
    };
    let uv_of = |q: Pos2| {
        cover.map_or(egui::epaint::WHITE_UV, |(_, uv)| {
            pos2(
                uv.left() + uv.width() * ((q.x - r.left()) / r.width()).clamp(0.0, 1.0),
                uv.top() + uv.height() * ((q.y - r.top()) / r.height()).clamp(0.0, 1.0),
            )
        })
    };
    let mut ys = vec![r.top() + r.height() * 0.24, r.top() + r.height() * 0.55];
    for k in 0..=16 {
        let a = std::f32::consts::FRAC_PI_2 * k as f32 / 16.0;
        ys.push(s.top() + rad - rad * a.sin());
        ys.push(s.bottom() - rad + rad * a.sin());
    }
    ys.retain(|y| (s.top()..=s.bottom()).contains(y));
    ys.sort_by(f32::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    let inset = |y: f32| {
        let dy = (s.top() + rad - y).max(y - (s.bottom() - rad)).max(0.0);
        rad - (rad * rad - dy * dy).max(0.0).sqrt()
    };
    let mut mesh = cover.map_or_else(egui::Mesh::default, |(id, _)| egui::Mesh::with_texture(id));
    let vert = |mesh: &mut egui::Mesh, q: Pos2, color: Color32| {
        mesh.vertices.push(egui::epaint::Vertex { pos: q, uv: uv_of(q), color });
    };
    let mut left = Vec::with_capacity(ys.len());
    let mut right = Vec::with_capacity(ys.len());
    for (k, &y) in ys.iter().enumerate() {
        let i = inset(y);
        let c = color(y);
        left.push((pos2(s.left() + i, y), c));
        right.push((pos2(s.right() - i, y), c));
        vert(&mut mesh, pos2(s.left() + i, y), c);
        vert(&mut mesh, pos2(s.right() - i, y), c);
        if k > 0 {
            let b = (k as u32 - 1) * 2;
            mesh.add_triangle(b, b + 1, b + 2);
            mesh.add_triangle(b + 1, b + 3, b + 2);
        }
    }
    let ring: Vec<(Pos2, Color32)> = left.into_iter().chain(right.into_iter().rev()).collect();
    let lo = s.min + vec2(rad, rad);
    let hi = s.max - vec2(rad, rad);
    let base = mesh.vertices.len() as u32;
    for &(q, c) in &ring {
        let centre = pos2(q.x.clamp(lo.x, hi.x), q.y.clamp(lo.y, hi.y));
        let n = (q - centre).normalized();
        vert(&mut mesh, q, c);
        vert(&mut mesh, q + n * feather, Color32::TRANSPARENT);
    }
    let n = ring.len() as u32;
    for i in 0..n {
        let (a, b) = (base + i * 2, base + ((i + 1) % n) * 2);
        mesh.add_triangle(a, a + 1, b);
        mesh.add_triangle(a + 1, b + 1, b);
    }
    p.add(Shape::mesh(mesh));
}
